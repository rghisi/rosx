#![cfg_attr(not(test), no_std)]

#[cfg(test)]
extern crate std as core;

pub const COPY_CHUNK_BYTES: usize = 4096;

pub fn copy<R, W>(read: &mut R, write: &mut W) -> bool
where
    R: FnMut(&mut [u8]) -> Result<usize, ()>,
    W: FnMut(&[u8]),
{
    let mut chunk = [0u8; COPY_CHUNK_BYTES];
    loop {
        match read(&mut chunk) {
            Ok(0) => return true,
            Ok(count) => write(&chunk[..count]),
            Err(()) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eof_ends_the_copy_without_writing() {
        let mut written: Vec<u8> = Vec::new();
        let done = copy(
            &mut |_buf: &mut [u8]| -> Result<usize, ()> { Ok(0) },
            &mut |bytes: &[u8]| written.extend_from_slice(bytes),
        );
        assert!(done);
        assert!(written.is_empty());
    }

    #[test]
    fn every_chunk_reaches_the_sink_in_order() {
        let chunks: Vec<Vec<u8>> = vec![b"hello ".to_vec(), b"world".to_vec(), b"!".to_vec()];
        let mut next = 0;
        let mut written: Vec<u8> = Vec::new();
        let done = copy(
            &mut |buf: &mut [u8]| -> Result<usize, ()> {
                if next >= chunks.len() {
                    return Ok(0);
                }
                let chunk = &chunks[next];
                let count = chunk.len().min(buf.len());
                buf[..count].copy_from_slice(&chunk[..count]);
                if count == chunk.len() {
                    next += 1;
                }
                Ok(count)
            },
            &mut |bytes: &[u8]| written.extend_from_slice(bytes),
        );
        assert!(done);
        assert_eq!(written, b"hello world!");
    }

    #[test]
    fn a_read_error_stops_the_copy_and_reports_failure() {
        let mut written: Vec<u8> = Vec::new();
        let mut calls = 0;
        let done = copy(
            &mut |_buf: &mut [u8]| -> Result<usize, ()> {
                calls += 1;
                if calls == 1 {
                    _buf[0] = b'a';
                    Ok(1)
                } else {
                    Err(())
                }
            },
            &mut |bytes: &[u8]| written.extend_from_slice(bytes),
        );
        assert!(!done);
        assert_eq!(written, b"a");
    }
}
