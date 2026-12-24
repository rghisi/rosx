use crate::handle::UserDataHandle;
use crate::ipc::IpcError;
use crate::syscall::Syscall;
use alloc::vec::Vec;
use core::marker::PhantomData;

const READ_CHUNK_BYTES: usize = 4096;

pub struct DataObject<'a> {
    object: UserDataHandle,
    _attached_to: PhantomData<&'a ()>,
}

impl<'a> DataObject<'a> {
    pub(crate) fn new(object: UserDataHandle) -> Self {
        Self {
            object,
            _attached_to: PhantomData,
        }
    }

    pub fn token(&self) -> u32 {
        self.object.value() as u32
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
