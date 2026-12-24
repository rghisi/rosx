use crate::error::ConnectClassError;
use crate::error::DataError;
use crate::error::IpcBindingError;
use crate::error::IpcConnectionError;
use crate::error::IpcReceiveError;
use crate::error::IpcRegistryError;
use crate::error::IpcSendError;
use crate::handle::{UserBindingHandle, UserConnectionHandle, UserDataHandle};
use crate::syscall::Syscall;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::{Display, Formatter, Write};
use system::ipc::{MESSAGE_PAYLOAD_BYTES, Message as Envelope};
use system::ipc_registry::{decode_class, decode_list_header, decode_service_entry};

mod connection;
mod data;
mod transport;

pub use connection::{Connection, Retry};
pub use data::read_data;
pub use transport::KernelTransport;

pub type Frame = [u8; MESSAGE_PAYLOAD_BYTES];

pub struct Message {
    envelope: Envelope,
}

impl Message {
    pub(crate) fn new(envelope: Envelope) -> Self {
        Self { envelope }
    }

    pub fn data(&self) -> &Frame {
        self.envelope.data()
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IpcError {
    ServiceNotFound,
    Refused,
    AlreadyBound,
    InvalidName,
    Disconnected,
    Congested,
    Data(DataError),
}

impl Display for IpcError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IpcError::ServiceNotFound => write!(f, "Service not found"),
            IpcError::Refused => write!(f, "Operation refused"),
            IpcError::AlreadyBound => write!(f, "Service already bound"),
            IpcError::InvalidName => write!(f, "Invalid service name"),
            IpcError::Disconnected => write!(f, "Connection lost"),
            IpcError::Congested => write!(f, "Connection congested"),
            IpcError::Data(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for IpcError {}

impl From<IpcConnectionError> for IpcError {
    fn from(error: IpcConnectionError) -> Self {
        match error {
            IpcConnectionError::ServerNotFound => Self::ServiceNotFound,
            IpcConnectionError::ConnectionCannotBeEstablished => Self::Congested,
        }
    }
}

impl From<IpcSendError> for IpcError {
    fn from(error: IpcSendError) -> Self {
        match error {
            IpcSendError::ConnectionNotFound => Self::Disconnected,
            IpcSendError::ConnectionCongested => Self::Congested,
        }
    }
}

impl From<IpcReceiveError> for IpcError {
    fn from(_error: IpcReceiveError) -> Self {
        Self::Disconnected
    }
}

impl From<IpcRegistryError> for IpcError {
    fn from(_error: IpcRegistryError) -> Self {
        Self::Refused
    }
}

impl From<DataError> for IpcError {
    fn from(error: DataError) -> Self {
        Self::Data(error)
    }
}

pub struct ReceivedMessage {
    message: Envelope,
}

impl ReceivedMessage {
    pub(crate) fn new(message: Envelope) -> Self {
        Self { message }
    }

    pub(crate) fn into_envelope(self) -> Envelope {
        self.message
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
    let _object = UserDataHandle::from_token(token as usize);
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpcService {
    pub path: String,
    pub owner: u32,
    pub state: u8,
    pub links: Vec<String>,
    pub links_overflow: bool,
}

pub fn ipc_list_classes() -> Result<Vec<String>, IpcRegistryError> {
    list_classes(|buffer| Syscall::ipc_list_classes(buffer))
}

pub(crate) fn list_classes(
    mut list: impl FnMut(&mut [u8]) -> Result<usize, IpcRegistryError>,
) -> Result<Vec<String>, IpcRegistryError> {
    let mut blob: Vec<u8> = Vec::new();
    loop {
        let needed = list(&mut blob)?;
        if needed <= blob.len() {
            break;
        }
        blob = vec![0u8; needed];
    }
    let count = decode_list_header(&blob).ok_or(IpcRegistryError::Malformed)?;
    let mut classes = Vec::with_capacity(count);
    for index in 0..count {
        classes.push(String::from(
            decode_class(&blob, index).ok_or(IpcRegistryError::Malformed)?,
        ));
    }
    Ok(classes)
}

pub fn ipc_list_services(class: &str) -> Result<Vec<IpcService>, IpcRegistryError> {
    list_services(class, |class, buffer| Syscall::ipc_list_services(class, buffer))
}

pub(crate) fn list_services(
    class: &str,
    mut list: impl FnMut(&str, &mut [u8]) -> Result<usize, IpcRegistryError>,
) -> Result<Vec<IpcService>, IpcRegistryError> {
    let mut blob: Vec<u8> = Vec::new();
    loop {
        let needed = list(class, &mut blob)?;
        if needed <= blob.len() {
            break;
        }
        blob = vec![0u8; needed];
    }
    let count = decode_list_header(&blob).ok_or(IpcRegistryError::Malformed)?;
    let mut services = Vec::with_capacity(count);
    for index in 0..count {
        let entry = decode_service_entry(&blob, index).ok_or(IpcRegistryError::Malformed)?;
        services.push(IpcService {
            path: String::from(entry.path),
            owner: entry.owner,
            state: entry.state,
            links: entry
                .links
                .iter()
                .take(entry.link_count as usize)
                .map(|link| String::from(*link))
                .collect(),
            links_overflow: entry.links_overflow,
        });
    }
    Ok(services)
}

pub fn connect_class<L, C>(
    class: &str,
    mut list: L,
    mut connect: C,
) -> Result<UserConnectionHandle, ConnectClassError>
where
    L: FnMut(&str) -> Result<Vec<IpcService>, IpcRegistryError>,
    C: FnMut(&str) -> Result<UserConnectionHandle, IpcConnectionError>,
{
    let services = list(class).map_err(ConnectClassError::List)?;
    for service in &services {
        match connect(&service.path) {
            Ok(handle) => return Ok(handle),
            Err(IpcConnectionError::ServerNotFound) => continue,
            Err(error) => return Err(ConnectClassError::Connect(error)),
        }
    }
    Err(ConnectClassError::Connect(IpcConnectionError::ServerNotFound))
}

pub fn ipc_connect_class(class: &str) -> Result<UserConnectionHandle, ConnectClassError> {
    connect_class(class, |class| ipc_list_services(class), |path| Syscall::ipc_connect(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use system::ipc::DATA_TOKEN_BYTES;
    use system::ipc_registry::{
        IPC_LIST_HEADER_BYTES, IPC_SERVICE_STATE_BOUND, IpcServiceRecord, class_list_bytes_for,
        encode_class_list, encode_service_list, service_list_bytes_for,
    };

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
    fn the_class_listing_retries_until_the_buffer_fits() {
        let classes = ["alpha", "beta"];
        let needed = class_list_bytes_for(classes.len());
        let mut calls = 0;
        let listed = list_classes(|buffer| {
            calls += 1;
            if buffer.len() < needed {
                return Ok(needed);
            }
            encode_class_list(&classes, buffer).expect("the resized buffer fits");
            Ok(needed)
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(listed, ["alpha", "beta"]);
    }

    #[test]
    fn the_service_listing_retries_until_the_buffer_fits() {
        let services = [IpcServiceRecord {
            path: "ethernet/ne2k0",
            owner: 7,
            state: IPC_SERVICE_STATE_BOUND,
            links: &["ip/ip0"],
        }];
        let needed = service_list_bytes_for(1);
        let mut calls = 0;
        let listed = list_services("ethernet", |class, buffer| {
            assert_eq!(class, "ethernet");
            calls += 1;
            if buffer.len() < needed {
                return Ok(needed);
            }
            encode_service_list(&services, buffer).expect("the resized buffer fits");
            Ok(needed)
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, "ethernet/ne2k0");
        assert_eq!(listed[0].owner, 7);
        assert_eq!(listed[0].state, IPC_SERVICE_STATE_BOUND);
        assert_eq!(listed[0].links, ["ip/ip0"]);
        assert!(!listed[0].links_overflow);
    }

    #[test]
    fn a_listing_the_kernel_refuses_answers_the_error() {
        assert_eq!(
            list_classes(|_| Err(IpcRegistryError::Refused)),
            Err(IpcRegistryError::Refused)
        );
        assert_eq!(
            list_services("ethernet", |_, _| Err(IpcRegistryError::Refused)),
            Err(IpcRegistryError::Refused)
        );
    }

    #[test]
    fn a_blob_that_does_not_decode_is_malformed() {
        assert_eq!(
            list_classes(|buffer| {
                buffer.fill(0);
                Ok(IPC_LIST_HEADER_BYTES)
            }),
            Err(IpcRegistryError::Malformed)
        );
    }

    fn service(path: &str) -> IpcService {
        IpcService {
            path: String::from(path),
            owner: 7,
            state: IPC_SERVICE_STATE_BOUND,
            links: Vec::new(),
            links_overflow: false,
        }
    }

    #[test]
    fn connect_class_retries_the_next_service_when_one_vanished() {
        let listed = vec![service("ethernet/ne2k0"), service("ethernet/ne2k1")];
        let mut attempts: Vec<String> = Vec::new();
        let handle = connect_class(
            "ethernet",
            |_| Ok(listed.clone()),
            |path| {
                attempts.push(path.to_string());
                if path == "ethernet/ne2k0" {
                    Err(IpcConnectionError::ServerNotFound)
                } else {
                    Ok(UserConnectionHandle::from_token(9).unwrap())
                }
            },
        )
        .unwrap();
        assert_eq!(handle, UserConnectionHandle::from_token(9).unwrap());
        assert_eq!(attempts, ["ethernet/ne2k0", "ethernet/ne2k1"]);
    }

    #[test]
    fn connect_class_on_an_empty_class_answers_server_not_found() {
        assert_eq!(
            connect_class(
                "empty",
                |_| Ok(Vec::new()),
                |_| Err(IpcConnectionError::ConnectionCannotBeEstablished),
            ),
            Err(ConnectClassError::Connect(IpcConnectionError::ServerNotFound))
        );
    }

    #[test]
    fn connect_class_propagates_a_list_error_without_connecting() {
        let mut connects = 0;
        assert_eq!(
            connect_class(
                "ethernet",
                |_| Err(IpcRegistryError::Malformed),
                |_| {
                    connects += 1;
                    Ok(UserConnectionHandle::from_token(9).unwrap())
                },
            ),
            Err(ConnectClassError::List(IpcRegistryError::Malformed))
        );
        assert_eq!(connects, 0);
    }

    #[test]
    fn connect_class_propagates_a_non_vanished_connect_error() {
        assert_eq!(
            connect_class(
                "ethernet",
                |_| Ok(vec![service("ethernet/ne2k0")]),
                |_| Err(IpcConnectionError::ConnectionCannotBeEstablished),
            ),
            Err(ConnectClassError::Connect(
                IpcConnectionError::ConnectionCannotBeEstablished
            ))
        );
    }

    #[test]
    fn each_existing_error_maps_into_the_new_api_error() {
        assert_eq!(
            IpcError::from(IpcConnectionError::ServerNotFound),
            IpcError::ServiceNotFound
        );
        assert_eq!(
            IpcError::from(IpcConnectionError::ConnectionCannotBeEstablished),
            IpcError::Congested
        );
        assert_eq!(
            IpcError::from(IpcSendError::ConnectionNotFound),
            IpcError::Disconnected
        );
        assert_eq!(
            IpcError::from(IpcSendError::ConnectionCongested),
            IpcError::Congested
        );
        assert_eq!(
            IpcError::from(IpcReceiveError::ConnectionNotFound),
            IpcError::Disconnected
        );
        assert_eq!(
            IpcError::from(IpcReceiveError::NoMessagesAvailable),
            IpcError::Disconnected
        );
        assert_eq!(
            IpcError::from(IpcReceiveError::MailboxNotAvailable),
            IpcError::Disconnected
        );
        assert_eq!(
            IpcError::from(IpcReceiveError::Cancelled),
            IpcError::Disconnected
        );
        assert_eq!(IpcError::from(IpcRegistryError::Refused), IpcError::Refused);
        assert_eq!(
            IpcError::from(IpcRegistryError::Malformed),
            IpcError::Refused
        );
        assert_eq!(
            IpcError::from(DataError::NotFound),
            IpcError::Data(DataError::NotFound)
        );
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
