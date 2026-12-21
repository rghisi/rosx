use crate::error::DataError;
use crate::error::IpcBindingError;
use crate::error::IpcReceiveError;
use crate::error::IpcSendError;
use crate::handle::{UserBindingHandle, UserConnectionHandle, UserDataHandle};
use crate::syscall::Syscall;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{Display, Formatter, Write};
use system::ipc::{MESSAGE_PAYLOAD_BYTES, Message};

pub struct ReceivedMessage {
    message: Message,
}

impl ReceivedMessage {
    pub(crate) fn new(message: Message) -> Self {
        Self { message }
    }

    pub fn connection(&self) -> Option<UserConnectionHandle> {
        UserConnectionHandle::from_token(self.message.conn() as usize)
    }

    pub fn data(&self) -> &[u8; MESSAGE_PAYLOAD_BYTES] {
        self.message.data()
    }
}

pub fn ipc_send_value(connection: UserConnectionHandle, value: usize) -> Result<(), IpcSendError> {
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[..core::mem::size_of::<usize>()].copy_from_slice(&value.to_ne_bytes());
    Syscall::ipc_send(connection, &data)
}

pub enum ReceiveValueError {
    Receive(IpcReceiveError),
    NoHandle,
}

impl Display for ReceiveValueError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            ReceiveValueError::Receive(e) => write!(f, "Receive failed: {}", e),
            ReceiveValueError::NoHandle => write!(f, "No handle returned"),
        }
    }
}

impl From<IpcReceiveError> for ReceiveValueError {
    fn from(e: IpcReceiveError) -> Self {
        Self::Receive(e)
    }
}

pub fn ipc_receive_value(connection: UserConnectionHandle) -> Result<usize, ReceiveValueError> {
    let Some(fh) = Syscall::ipc_receive_message(connection) else {
        return Err(ReceiveValueError::NoHandle);
    };
    let envelope = Syscall::wait_for_message(fh)?;
    let mut bytes = [0u8; core::mem::size_of::<usize>()];
    bytes.copy_from_slice(&envelope.data()[..core::mem::size_of::<usize>()]);
    Ok(usize::from_ne_bytes(bytes))
}

const RECEIVE_CHUNK_BYTES: usize = 4096;

pub(crate) use system::ipc::{decode_data_token, encode_data_token};

pub enum SendDataError {
    Data(DataError),
    Send(IpcSendError),
}

impl Display for SendDataError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            SendDataError::Data(e) => write!(f, "Data write failed: {}", e),
            SendDataError::Send(e) => write!(f, "Data signal send failed: {}", e),
        }
    }
}

impl From<DataError> for SendDataError {
    fn from(e: DataError) -> Self {
        Self::Data(e)
    }
}

impl From<IpcSendError> for SendDataError {
    fn from(e: IpcSendError) -> Self {
        Self::Send(e)
    }
}

pub fn send_data(
    connection: UserConnectionHandle,
    payload: &[u8],
) -> Result<UserDataHandle, SendDataError> {
    let handle = Syscall::ipc_data_write(connection, payload)?;
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    encode_data_token(&mut data, handle.value() as u32);
    Syscall::ipc_send(connection, &data).map_err(SendDataError::Send)?;
    Ok(handle)
}

pub fn receive_data(message: &ReceivedMessage) -> Result<Vec<u8>, DataError> {
    let token = decode_data_token(message.data());
    let mut payload = Vec::new();
    loop {
        let mut chunk = [0u8; RECEIVE_CHUNK_BYTES];
        let copied = Syscall::ipc_data_read(token as usize, &mut chunk)?;
        if copied == 0 {
            return Ok(payload);
        }
        payload.extend_from_slice(&chunk[..copied]);
    }
}

pub const INSTANCE_NUMBER_CAP: usize = 16;

pub fn bind_instance<F>(
    class: &str,
    stem: &str,
    mut bind: F,
) -> Result<UserBindingHandle, IpcBindingError>
where
    F: FnMut(&str) -> Result<UserBindingHandle, IpcBindingError>,
{
    let mut name = String::with_capacity(class.len() + stem.len() + 3);
    name.push_str(class);
    name.push('/');
    name.push_str(stem);
    for index in 0..INSTANCE_NUMBER_CAP {
        let base = name.len();
        let _ = write!(name, "{index}");
        match bind(&name) {
            Ok(binding) => return Ok(binding),
            Err(IpcBindingError::AlreadyBound) => name.truncate(base),
            Err(error) => return Err(error),
        }
    }
    Err(IpcBindingError::AlreadyBound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use system::ipc::DATA_TOKEN_BYTES;

    struct FakeBinder {
        taken: RefCell<Vec<String>>,
        attempts: RefCell<Vec<String>>,
        forced_error: Option<IpcBindingError>,
    }

    impl FakeBinder {
        fn new() -> Self {
            Self {
                taken: RefCell::new(Vec::new()),
                attempts: RefCell::new(Vec::new()),
                forced_error: None,
            }
        }

        fn bind(&self, name: &str) -> Result<UserBindingHandle, IpcBindingError> {
            self.attempts.borrow_mut().push(name.to_string());
            if let Some(error) = self.forced_error {
                return Err(error);
            }
            if self.taken.borrow().iter().any(|entry| entry == name) {
                return Err(IpcBindingError::AlreadyBound);
            }
            self.taken.borrow_mut().push(name.to_string());
            Ok(UserBindingHandle::from_token(self.taken.borrow().len()).unwrap())
        }

        fn taken_names(&self) -> Vec<String> {
            self.taken.borrow().clone()
        }

        fn attempt_names(&self) -> Vec<String> {
            self.attempts.borrow().clone()
        }
    }

    #[test]
    fn two_binders_get_distinct_instances() {
        let binder = FakeBinder::new();
        let first = bind_instance("made-up", "svc", |name| binder.bind(name)).unwrap();
        let second = bind_instance("made-up", "svc", |name| binder.bind(name)).unwrap();
        assert_ne!(first, second);
        assert_eq!(binder.taken_names(), ["made-up/svc0", "made-up/svc1"]);
    }

    #[test]
    fn a_freed_instance_number_is_reused_by_the_next_binder() {
        let binder = FakeBinder::new();
        bind_instance("made-up", "svc", |name| binder.bind(name)).unwrap();
        binder.taken.borrow_mut().retain(|entry| entry != "made-up/svc0");
        bind_instance("made-up", "svc", |name| binder.bind(name)).unwrap();
        assert_eq!(binder.attempt_names(), ["made-up/svc0", "made-up/svc0"]);
        assert_eq!(binder.taken_names(), ["made-up/svc0"]);
    }

    #[test]
    fn the_cap_stops_the_loop_and_answers_the_last_already_bound() {
        let mut binder = FakeBinder::new();
        binder.forced_error = Some(IpcBindingError::AlreadyBound);
        assert_eq!(
            bind_instance("made-up", "svc", |name| binder.bind(name)),
            Err(IpcBindingError::AlreadyBound)
        );
        assert_eq!(binder.attempt_names().len(), INSTANCE_NUMBER_CAP);
    }

    #[test]
    fn a_non_already_bound_error_returns_at_once() {
        let mut binder = FakeBinder::new();
        binder.forced_error = Some(IpcBindingError::InvalidName);
        assert_eq!(
            bind_instance("made-up", "svc", |name| binder.bind(name)),
            Err(IpcBindingError::InvalidName)
        );
        assert_eq!(binder.attempt_names().len(), 1);
    }

    #[test]
    fn a_made_up_class_name_works_because_the_policy_knows_no_classes() {
        let binder = FakeBinder::new();
        assert!(
            bind_instance("zzz-nonexistent-class", "svc", |name| binder.bind(name)).is_ok()
        );
        assert_eq!(binder.taken_names(), ["zzz-nonexistent-class/svc0"]);
    }

    #[test]
    fn data_token_codec_roundtrips_at_payload_offset_zero() {
        let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
        encode_data_token(&mut data, 0x00AB_CDEF);
        assert_eq!(decode_data_token(&data), 0x00AB_CDEF);
    }

    #[test]
    fn data_token_occupies_only_the_first_four_payload_bytes() {
        let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
        encode_data_token(&mut data, 0x00AB_CDEF);
        assert_eq!(&data[..DATA_TOKEN_BYTES], &0x00AB_CDEFu32.to_ne_bytes());
        assert!(data[DATA_TOKEN_BYTES..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn zero_token_encodes_and_decodes_to_zero() {
        let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
        encode_data_token(&mut data, 0);
        assert_eq!(decode_data_token(&data), 0);
    }
}
