use crate::error::DataError;
use crate::handle::UserDataHandle;
use crate::ipc::IpcError;
use crate::syscall::Syscall;
use alloc::vec::Vec;
use core::marker::PhantomData;

const READ_CHUNK_BYTES: usize = 4096;

pub struct DataObject<'a> {
    token: u32,
    _attached_to: PhantomData<&'a ()>,
}

impl<'a> DataObject<'a> {
    pub(crate) fn new(token: u32) -> Self {
        Self {
            token,
            _attached_to: PhantomData,
        }
    }

    pub fn token(&self) -> u32 {
        self.token
    }
}

impl Drop for DataObject<'_> {
    fn drop(&mut self) {
        if let Some(mut object) = UserDataHandle::from_token(self.token as usize) {
            let _ = object.release();
        }
    }
}

enum Destination<'a> {
    Vec(&'a mut Vec<u8>),
    Slice(&'a mut [u8]),
}

impl Destination<'_> {
    fn is_full(&self, filled: usize) -> bool {
        match self {
            Self::Vec(_) => false,
            Self::Slice(destination) => filled >= destination.len(),
        }
    }

    fn needs_probe(&self, filled: usize, chunk_remaining: usize) -> bool {
        match self {
            Self::Vec(_) => chunk_remaining == 0,
            Self::Slice(destination) => filled >= destination.len(),
        }
    }

    fn restart_chunk(&self, filled: usize, chunk_remaining: usize) -> usize {
        match self {
            Self::Vec(_) => chunk_remaining,
            Self::Slice(destination)
                if chunk_remaining == 0 && filled < destination.len() =>
            {
                READ_CHUNK_BYTES
            }
            _ => chunk_remaining,
        }
    }

    fn request(&self, filled: usize, chunk_remaining: usize) -> usize {
        match self {
            Self::Vec(_) => chunk_remaining,
            Self::Slice(destination) => {
                chunk_remaining.min(destination.len().saturating_sub(filled))
            }
        }
    }

    fn read_chunk(
        &mut self,
        filled: usize,
        requested: usize,
        read: &mut dyn FnMut(&mut [u8]) -> Result<usize, IpcError>,
    ) -> Result<usize, IpcError> {
        match self {
            Self::Vec(payload) => {
                let start = payload.len();
                payload.resize(start + requested, 0);
                match read(&mut payload[start..]) {
                    Ok(copied) if copied <= requested => {
                        payload.truncate(start + copied);
                        Ok(copied)
                    }
                    Ok(_) => Err(IpcError::Data(DataError::TooLarge)),
                    Err(error) => {
                        payload.truncate(start);
                        Err(error)
                    }
                }
            }
            Self::Slice(destination) => {
                let end = filled + requested;
                let copied = read(&mut destination[filled..end])?;
                if copied > requested {
                    Err(IpcError::Data(DataError::TooLarge))
                } else {
                    Ok(copied)
                }
            }
        }
    }

    fn push(&mut self, filled: usize, byte: u8) -> Result<(), IpcError> {
        match self {
            Self::Vec(payload) => {
                payload.push(byte);
                Ok(())
            }
            Self::Slice(destination) => {
                let Some(slot) = destination.get_mut(filled) else {
                    return Err(IpcError::Data(DataError::TooLarge));
                };
                *slot = byte;
                Ok(())
            }
        }
    }
}

fn read_probe(
    destination: &mut Destination<'_>,
    filled: usize,
    read: &mut dyn FnMut(&mut [u8]) -> Result<usize, IpcError>,
) -> Result<bool, IpcError> {
    let mut byte = [0u8; 1];
    let copied = read(&mut byte)?;
    if copied == 0 {
        return Ok(false);
    }
    if copied != 1 {
        return Err(IpcError::Data(DataError::TooLarge));
    }
    destination.push(filled, byte[0])?;
    Ok(true)
}

fn read_into(
    destination: &mut Destination<'_>,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, IpcError>,
) -> Result<usize, IpcError> {
    let mut filled = 0;
    let mut chunk_remaining = READ_CHUNK_BYTES;
    loop {
        if destination.needs_probe(filled, chunk_remaining) {
            if !read_probe(destination, filled, &mut read)? {
                return Ok(filled);
            }
            filled += 1;
            chunk_remaining = READ_CHUNK_BYTES - 1;
            continue;
        }
        chunk_remaining = destination.restart_chunk(filled, chunk_remaining);
        let requested = destination.request(filled, chunk_remaining);
        let copied = destination.read_chunk(filled, requested, &mut read)?;
        if copied == 0 || copied < requested {
            return Ok(filled + copied);
        }
        filled += copied;
        chunk_remaining -= copied;
    }
}

fn read_vec_into(
    destination: &mut Destination<'_>,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, IpcError>,
) -> Result<usize, IpcError> {
    let mut filled = 0;
    let mut chunk_remaining = READ_CHUNK_BYTES;
    loop {
        if chunk_remaining == 0 || destination.is_full(filled) {
            if !read_probe(destination, filled, &mut read)? {
                return Ok(filled);
            }
            filled += 1;
            chunk_remaining = READ_CHUNK_BYTES - 1;
            continue;
        }
        let requested = destination.request(filled, chunk_remaining);
        let copied = destination.read_chunk(filled, requested, &mut read)?;
        if copied == 0 || copied < requested {
            return Ok(filled + copied);
        }
        filled += copied;
        chunk_remaining -= copied;
    }
}

pub fn read_data(token: u32) -> Result<Vec<u8>, IpcError> {
    let _object = UserDataHandle::from_token(token as usize);
    let mut payload = Vec::new();
    {
        let mut destination = Destination::Vec(&mut payload);
        read_vec_into(&mut destination, |buffer| {
            Syscall::ipc_data_read(token as usize, buffer).map_err(IpcError::Data)
        })?;
    }
    Ok(payload)
}

pub fn read_data_into(token: u32, destination: &mut [u8]) -> Result<usize, IpcError> {
    let _object = UserDataHandle::from_token(token as usize);
    let mut destination = Destination::Slice(destination);
    read_into(&mut destination, |buffer| {
        Syscall::ipc_data_read(token as usize, buffer).map_err(IpcError::Data)
    })
}

#[cfg(test)]
mod tests {
    use super::{read_into, read_vec_into, Destination, READ_CHUNK_BYTES};
    use crate::error::DataError;
    use crate::ipc::IpcError;
    use alloc::vec;
    use alloc::vec::Vec;

    struct ScriptedReader {
        bytes: Vec<u8>,
        position: usize,
        requests: Vec<usize>,
        fail_at: Option<usize>,
    }

    impl ScriptedReader {
        fn new(bytes: &[u8]) -> Self {
            Self {
                bytes: bytes.to_vec(),
                position: 0,
                requests: Vec::new(),
                fail_at: None,
            }
        }

        fn failing(bytes: &[u8], fail_at: usize) -> Self {
            let mut reader = Self::new(bytes);
            reader.fail_at = Some(fail_at);
            reader
        }

        fn read(&mut self, destination: &mut [u8]) -> Result<usize, IpcError> {
            let call = self.requests.len();
            self.requests.push(destination.len());
            if self.fail_at == Some(call) {
                return Err(IpcError::Data(DataError::NotFound));
            }
            let remaining = self.bytes.len().saturating_sub(self.position);
            let copied = destination.len().min(remaining);
            destination[..copied]
                .copy_from_slice(&self.bytes[self.position..self.position + copied]);
            self.position += copied;
            Ok(copied)
        }
    }

    fn read_vec_from(reader: &mut ScriptedReader) -> Result<Vec<u8>, IpcError> {
        let mut payload = Vec::new();
        {
            let mut destination = Destination::Vec(&mut payload);
            read_vec_into(&mut destination, |buffer| reader.read(buffer))?;
        }
        Ok(payload)
    }

    fn read_slice_from(
        reader: &mut ScriptedReader,
        destination: &mut [u8],
    ) -> Result<usize, IpcError> {
        let mut destination = Destination::Slice(destination);
        read_into(&mut destination, |buffer| reader.read(buffer))
    }

    #[test]
    fn an_empty_object_needs_one_read() {
        let mut reader = ScriptedReader::new(&[]);
        assert_eq!(read_vec_from(&mut reader), Ok(Vec::new()));
        assert_eq!(reader.requests, [READ_CHUNK_BYTES]);
    }

    #[test]
    fn a_short_object_needs_one_read() {
        let bytes = [1, 2, 3];
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(read_vec_from(&mut reader), Ok(bytes.to_vec()));
        assert_eq!(reader.requests, [READ_CHUNK_BYTES]);
    }

    #[test]
    fn an_exact_multiple_ends_on_the_one_byte_probe() {
        let bytes = vec![0x5A; 2 * READ_CHUNK_BYTES];
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(read_vec_from(&mut reader), Ok(bytes));
        assert_eq!(
            reader.requests,
            [READ_CHUNK_BYTES, 1, READ_CHUNK_BYTES - 1, 1]
        );
    }

    #[test]
    fn a_slice_with_free_space_does_not_probe_between_chunks() {
        let bytes = vec![0x5A; 16 * READ_CHUNK_BYTES];
        let mut destination = vec![0u8; 32 * READ_CHUNK_BYTES];
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(read_slice_from(&mut reader, &mut destination), Ok(bytes.len()));
        assert_eq!(&destination[..bytes.len()], bytes.as_slice());
        assert_eq!(reader.requests, vec![READ_CHUNK_BYTES; 17]);
    }

    #[test]
    fn a_vec_many_chunks_retains_the_probe_cost() {
        let bytes = vec![0x5A; 16 * READ_CHUNK_BYTES];
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(read_vec_from(&mut reader), Ok(bytes));
        let mut expected = vec![READ_CHUNK_BYTES];
        for _ in 1..16 {
            expected.extend([1, READ_CHUNK_BYTES - 1]);
        }
        expected.push(1);
        assert_eq!(reader.requests, expected);
    }

    #[test]
    fn a_longer_object_keeps_the_probe_byte() {
        let bytes: Vec<u8> = (0..READ_CHUNK_BYTES + 17).map(|index| index as u8).collect();
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(read_vec_from(&mut reader), Ok(bytes));
        assert_eq!(reader.requests, [READ_CHUNK_BYTES, 1, READ_CHUNK_BYTES - 1]);
    }

    #[test]
    fn a_destination_exactly_filled_is_checked_for_more_data() {
        let bytes = vec![0x3C; READ_CHUNK_BYTES];
        let mut destination = vec![0u8; READ_CHUNK_BYTES];
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(
            read_slice_from(&mut reader, &mut destination),
            Ok(READ_CHUNK_BYTES)
        );
        assert_eq!(destination, bytes);
        assert_eq!(reader.requests, [READ_CHUNK_BYTES, 1]);
    }

    #[test]
    fn a_destination_too_small_is_a_data_error() {
        let bytes = vec![0x3C; READ_CHUNK_BYTES + 1];
        let mut destination = vec![0u8; READ_CHUNK_BYTES];
        let mut reader = ScriptedReader::new(&bytes);
        assert_eq!(
            read_slice_from(&mut reader, &mut destination),
            Err(IpcError::Data(DataError::TooLarge))
        );
        assert_eq!(reader.requests, [READ_CHUNK_BYTES, 1]);
    }

    #[test]
    fn a_first_read_error_is_returned() {
        let mut reader = ScriptedReader::failing(&[1, 2, 3], 0);
        assert_eq!(
            read_vec_from(&mut reader),
            Err(IpcError::Data(DataError::NotFound))
        );
        assert_eq!(reader.requests, [READ_CHUNK_BYTES]);
    }

    #[test]
    fn a_later_read_error_is_returned() {
        let bytes = vec![0x11; 2 * READ_CHUNK_BYTES];
        let mut reader = ScriptedReader::failing(&bytes, 2);
        assert_eq!(
            read_vec_from(&mut reader),
            Err(IpcError::Data(DataError::NotFound))
        );
        assert_eq!(reader.requests, [READ_CHUNK_BYTES, 1, READ_CHUNK_BYTES - 1]);
    }

    #[test]
    fn no_request_exceeds_the_read_chunk() {
        let bytes = vec![0x77; 3 * READ_CHUNK_BYTES + 17];
        let mut reader = ScriptedReader::new(&bytes);
        assert!(read_vec_from(&mut reader).is_ok());
        assert!(reader.requests.iter().all(|request| *request <= READ_CHUNK_BYTES));
    }
}
