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

pub fn read_data(token: u32) -> Result<Vec<u8>, IpcError> {
    let _object = UserDataHandle::from_token(token as usize);
    let mut payload = Vec::new();
    loop {
        let mut chunk = [0u8; READ_CHUNK_BYTES];
        let copied = Syscall::ipc_data_read(token as usize, &mut chunk).map_err(IpcError::Data)?;
        if copied == 0 {
            return Ok(payload);
        }
        payload.extend_from_slice(&chunk[..copied]);
    }
}
