use crate::error::CancelError;
use crate::error::DataError;
use crate::handle::UserBindingHandle;
use crate::handle::UserConnectionHandle;
use crate::handle::UserDataHandle;
use crate::handle::UserFutureHandle;
use crate::ipc::{Frame, IpcError, Message, list_services};
use crate::syscall::Syscall;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

const RECEIVE_TAG: u32 = 1;
const TIMER_TAG: u32 = 2;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum WaitOutcome {
    Message,
    Timeout,
}

pub trait Transport {
    fn new() -> Self;
    fn connect(&mut self, path: &str) -> Result<(), IpcError>;
    fn list_services(&mut self, class: &str) -> Result<Vec<String>, IpcError>;
    fn send(&mut self, frame: &Frame) -> Result<(), IpcError>;
    fn receive(&mut self) -> Result<Message, IpcError>;
    fn receive_future(&mut self) -> Result<UserFutureHandle, IpcError>;
    fn wait_receive(
        &mut self,
        future: UserFutureHandle,
        limit: Duration,
    ) -> Result<WaitOutcome, IpcError>;
    fn cancel(&mut self, future: UserFutureHandle) -> Result<(), CancelError>;
    fn attach(&mut self, payload: &[u8]) -> Result<u32, IpcError>;
    fn disconnect(&mut self);
    fn sleep(&mut self, ms: u64);
    fn bind(&mut self, name: &str) -> Result<usize, IpcError>;
    fn accept(&mut self, binding: usize) -> Option<UserFutureHandle>;
    fn wait(&mut self, future: UserFutureHandle) -> Result<Message, IpcError>;
    fn send_to(
        &mut self,
        connection: usize,
        frame: &Frame,
    ) -> Result<(), IpcError>;
    fn attach_to(
        &mut self,
        connection: usize,
        payload: &[u8],
    ) -> Result<u32, IpcError>;
    fn release(&mut self, token: u32) -> Result<(), IpcError>;
}

fn reap_timer(timer: UserFutureHandle) {
    if let Err(CancelError::AlreadyCompleted) = Syscall::future_cancel(timer) {
        Syscall::wait_future(timer);
    }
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

    fn receive_future(&mut self) -> Result<UserFutureHandle, IpcError> {
        let connection = self.connection.ok_or(IpcError::Disconnected)?;
        Syscall::ipc_receive_message(connection).ok_or(IpcError::Disconnected)
    }

    fn wait_receive(
        &mut self,
        future: UserFutureHandle,
        limit: Duration,
    ) -> Result<WaitOutcome, IpcError> {
        let set = Syscall::waitset_create().map_err(|_| IpcError::Congested)?;
        let Some(timer) = Syscall::timer_start(limit.as_millis() as u64) else {
            Syscall::waitset_drop(set);
            return Err(IpcError::Congested);
        };
        let outcome = if Syscall::waitset_attach(set, future, RECEIVE_TAG).is_err()
            || Syscall::waitset_attach(set, timer, TIMER_TAG).is_err()
        {
            Err(IpcError::Congested)
        } else {
            match Syscall::waitset_wait(set) {
                Ok((_, RECEIVE_TAG)) => Ok(WaitOutcome::Message),
                Ok((_, TIMER_TAG)) => Ok(WaitOutcome::Timeout),
                Ok(_) | Err(_) => Err(IpcError::Congested),
            }
        };
        Syscall::waitset_drop(set);
        reap_timer(timer);
        outcome
    }

    fn cancel(&mut self, future: UserFutureHandle) -> Result<(), CancelError> {
        Syscall::future_cancel(future)
    }

    fn attach(&mut self, payload: &[u8]) -> Result<u32, IpcError> {
        let connection = self.connection.ok_or(IpcError::Disconnected)?;
        self.attach_to(connection.value(), payload)
    }

    fn disconnect(&mut self) {
        if let Some(connection) = self.connection.take() {
            Syscall::ipc_disconnect(connection);
        }
    }

    fn sleep(&mut self, ms: u64) {
        Syscall::sleep(ms);
    }

    fn bind(&mut self, name: &str) -> Result<usize, IpcError> {
        Ok(Syscall::ipc_bind(name)?.value())
    }

    fn accept(&mut self, binding: usize) -> Option<UserFutureHandle> {
        let binding = UserBindingHandle::from_token(binding)?;
        Syscall::ipc_accept_message(binding)
    }

    fn wait(&mut self, future: UserFutureHandle) -> Result<Message, IpcError> {
        let received = Syscall::wait_for_message(future)?;
        Ok(Message::new(received.into_envelope()))
    }

    fn send_to(
        &mut self,
        connection: usize,
        frame: &Frame,
    ) -> Result<(), IpcError> {
        let connection = UserConnectionHandle::from_token(connection).ok_or(IpcError::Disconnected)?;
        Syscall::ipc_send(connection, frame)?;
        Ok(())
    }

    fn attach_to(
        &mut self,
        connection: usize,
        payload: &[u8],
    ) -> Result<u32, IpcError> {
        let connection = UserConnectionHandle::from_token(connection).ok_or(IpcError::Disconnected)?;
        let object = Syscall::ipc_data_write(connection, payload).map_err(IpcError::Data)?;
        let token = object.value() as u32;
        core::mem::forget(object);
        Ok(token)
    }

    fn release(&mut self, token: u32) -> Result<(), IpcError> {
        let mut object =
            UserDataHandle::from_token(token as usize).ok_or(IpcError::Data(DataError::NotFound))?;
        object.release().map_err(IpcError::Data)
    }
}
