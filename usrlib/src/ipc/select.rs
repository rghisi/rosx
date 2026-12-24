use crate::handle::UserFutureHandle;
use crate::ipc::IpcError;
use crate::syscall::Syscall;

pub mod sealed {
    use crate::handle::UserFutureHandle;
    use crate::ipc::IpcError;

    pub trait Sealed {
        fn parked_receive(&self) -> Result<UserFutureHandle, IpcError>;
    }
}

pub trait Waitable: sealed::Sealed {}

pub struct Selector {
    set: UserFutureHandle,
}

impl Selector {
    pub fn new() -> Result<Self, IpcError> {
        let set = Syscall::waitset_create().map_err(|_| IpcError::Congested)?;
        Ok(Self { set })
    }

    pub fn add_receive(&mut self, source: &impl Waitable, tag: u32) -> Result<(), IpcError> {
        let future = source.parked_receive()?;
        self.attach(future, tag)
    }

    pub fn add_future(&mut self, future: UserFutureHandle, tag: u32) -> Result<(), IpcError> {
        self.attach(future, tag)
    }

    pub fn wait(&mut self) -> Result<u32, IpcError> {
        let (_, tag) = Syscall::waitset_wait(self.set).map_err(|_| IpcError::Congested)?;
        Ok(tag)
    }

    fn attach(&mut self, future: UserFutureHandle, tag: u32) -> Result<(), IpcError> {
        Syscall::waitset_attach(self.set, future, tag).map_err(|_| IpcError::Congested)
    }
}

impl Drop for Selector {
    fn drop(&mut self) {
        Syscall::waitset_drop(self.set);
    }
}
