use crate::handle::UserConnectionHandle;
use crate::handle::UserDataHandle;
use crate::ipc::{Frame, IpcError, Message, list_services};
use crate::syscall::Syscall;
use alloc::string::String;
use alloc::vec::Vec;

pub trait Transport {
    fn new() -> Self;
    fn connect(&mut self, path: &str) -> Result<(), IpcError>;
    fn list_services(&mut self, class: &str) -> Result<Vec<String>, IpcError>;
    fn send(&mut self, frame: &Frame) -> Result<(), IpcError>;
    fn receive(&mut self) -> Result<Message, IpcError>;
    fn attach(&mut self, payload: &[u8]) -> Result<UserDataHandle, IpcError>;
    fn disconnect(&mut self);
    fn sleep(&mut self, ms: u64);
}

pub struct KernelTransport {
    connection: Option<UserConnectionHandle>,
}

impl Transport for KernelTransport {
    fn new() -> Self {
        Self { connection: None }
    }

    fn connect(&mut self, path: &str) -> Result<(), IpcError> {
        if self.connection.is_some() {
            return Err(IpcError::Refused);
        }
        self.connection = Some(Syscall::ipc_connect(path)?);
        Ok(())
    }

    fn list_services(&mut self, class: &str) -> Result<Vec<String>, IpcError> {
        let services =
            list_services(class, |class, buffer| Syscall::ipc_list_services(class, buffer))
                .map_err(IpcError::from)?;
        Ok(services.into_iter().map(|service| service.path).collect())
    }

    fn send(&mut self, frame: &Frame) -> Result<(), IpcError> {
        let connection = self.connection.ok_or(IpcError::Disconnected)?;
        Syscall::ipc_send(connection, frame)?;
        Ok(())
    }

    fn receive(&mut self) -> Result<Message, IpcError> {
        let connection = self.connection.ok_or(IpcError::Disconnected)?;
        let future = Syscall::ipc_receive_message(connection).ok_or(IpcError::Disconnected)?;
        let received = Syscall::wait_for_message(future)?;
        Ok(Message::new(received.into_envelope()))
    }

    fn attach(&mut self, payload: &[u8]) -> Result<UserDataHandle, IpcError> {
        let connection = self.connection.ok_or(IpcError::Disconnected)?;
        Syscall::ipc_data_write(connection, payload).map_err(IpcError::Data)
    }

    fn disconnect(&mut self) {
        if let Some(connection) = self.connection.take() {
            Syscall::ipc_disconnect(connection);
        }
    }

    fn sleep(&mut self, ms: u64) {
        Syscall::sleep(ms);
    }
}
