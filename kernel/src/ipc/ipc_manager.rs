use alloc::collections::{BTreeMap};
use alloc::string::String;
use alloc::boxed::Box;
use alloc::vec::Vec;
use crate::collections::arena::{ARENA_MAX_SLOTS, GenerationalArena};
use crate::future::FutureOwner;
use crate::handle::{FutureHandle, IpcBindingHandle, IpcConnectionHandle, IpcDataHandle};
use crate::ipc::data_manager::IpcDataManager;
use crate::ipc::errors::{DataError, DeliverError, IpcBindingError, IpcConnectionError, IpcReceiveError, IpcSendError};
use crate::ipc::message_future::IpcMessageFuture;
use system::ipc::Message;
use crate::ipc::mailbox_manager::{MailboxManager, MailboxHandle, MailboxPorts};
use crate::ports::driven::ForRegisteringFutures;
use crate::task::GroupId;
use crate::task::TaskHandle;
use crate::task_manager::TaskManager;

pub(crate) const MAX_SERVICE_NAME_BYTES: usize = 32;

fn valid_service_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_SERVICE_NAME_BYTES {
        return false;
    }
    let mut parts = name.split('/');
    let (Some(class), Some(instance)) = (parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() || class.is_empty() || instance.is_empty() {
        return false;
    }
    class
        .bytes()
        .chain(instance.bytes())
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

struct IpcServerBinding {
    pub mailbox_handle: MailboxHandle,
    owner: Option<GroupId>,
}

impl IpcServerBinding {

    pub(crate) fn new(mailbox_handle: MailboxHandle, owner: Option<GroupId>) -> IpcServerBinding {
        IpcServerBinding {
            mailbox_handle,
            owner,
        }
    }
}

struct IpcConnection {
    server_mailbox: MailboxHandle,
    client_mailbox: MailboxHandle,
    client_task: TaskHandle,
}

pub(crate) struct IpcServiceRow {
    pub path: String,
    pub owner: Option<GroupId>,
    pub links: Vec<String>,
}

pub(crate) struct IpcManager {
    bindings: GenerationalArena<IpcServerBinding>,
    mailbox_manager: MailboxManager,
    connections: GenerationalArena<IpcConnection>,
    by_client: BTreeMap<TaskHandle, Vec<IpcConnectionHandle>>,
    registry: BTreeMap<String, IpcBindingHandle>,
    registrar: &'static dyn ForRegisteringFutures,
    data_manager: IpcDataManager,
}

impl IpcManager {

    pub(crate) fn new(ports: MailboxPorts) -> IpcManager {
        IpcManager {
            bindings: GenerationalArena::new(ARENA_MAX_SLOTS),
            mailbox_manager: MailboxManager::new_with_ports(ports),
            connections: GenerationalArena::new(ARENA_MAX_SLOTS),
            by_client: BTreeMap::new(),
            registry: BTreeMap::new(),
            registrar: ports.registrar(),
            data_manager: IpcDataManager::new(),
        }
    }

    pub(crate) fn bind_service(
        &mut self,
        service: &str,
        owner: Option<GroupId>,
    ) -> Result<IpcBindingHandle, IpcBindingError> {
        if !valid_service_name(service) {
            return Err(IpcBindingError::InvalidName);
        }
        if self.registry.contains_key(service) {
           return Err(IpcBindingError::AlreadyBound);
        }

        let mailbox_handle = self.mailbox_manager.create();
        let binding = IpcServerBinding::new(mailbox_handle, owner);
        let binding_handle = IpcBindingHandle::from(self.bindings.add(binding).unwrap());
        self.registry.insert(String::from(service), binding_handle);

        Ok(binding_handle)
    }

    pub(crate) fn unbind_group(&mut self, group: GroupId) {
        let doomed: Vec<(String, IpcBindingHandle)> = self
            .registry
            .iter()
            .filter(|(_, handle)| {
                self.bindings
                    .borrow((**handle).into())
                    .is_ok_and(|binding| binding.owner == Some(group))
            })
            .map(|(name, handle)| (name.clone(), *handle))
            .collect();
        for (name, handle) in doomed {
            let mailbox = self
                .bindings
                .remove(handle.into())
                .ok()
                .map(|binding| binding.mailbox_handle);
            if let Some(mailbox) = mailbox {
                self.mailbox_manager.remove(mailbox);
            }
            self.registry.remove(&name);
        }
    }

    pub(crate) fn list_classes(&self) -> Vec<&str> {
        let mut classes: Vec<&str> = Vec::new();
        for name in self.registry.keys() {
            let class = name.split('/').next().unwrap_or(name);
            if classes.last().map_or(true, |last| *last != class) {
                classes.push(class);
            }
        }
        classes
    }

    pub(crate) fn list_services(&self, task_manager: &TaskManager, class: &str) -> Vec<IpcServiceRow> {
        let class_bytes = class.as_bytes();
        let mut rows: Vec<IpcServiceRow> = Vec::new();
        for (name, handle) in self.registry.iter() {
            let name_bytes = name.as_bytes();
            if !name_bytes.starts_with(class_bytes) || name_bytes.get(class.len()) != Some(&b'/') {
                continue;
            }
            let Ok(binding) = self.bindings.borrow((*handle).into()) else {
                continue;
            };
            let owner = binding.owner;
            let mut links: Vec<String> = Vec::new();
            if let Some(owner_group) = owner {
                for (client, connections) in self.by_client.iter() {
                    if task_manager.get_group(*client) != Some(owner_group) {
                        continue;
                    }
                    for connection in connections {
                        if let Some(path) = self.link_target_path(*connection) {
                            links.push(path);
                        }
                    }
                }
            }
            rows.push(IpcServiceRow {
                path: name.clone(),
                owner,
                links,
            });
        }
        rows
    }

    fn link_target_path(&self, connection: IpcConnectionHandle) -> Option<String> {
        let record = self.connections.borrow(connection.into()).ok()?;
        let server_mailbox = record.server_mailbox;
        for (name, handle) in self.registry.iter() {
            let Ok(binding) = self.bindings.borrow((*handle).into()) else {
                continue;
            };
            if binding.mailbox_handle == server_mailbox {
                return Some(name.clone());
            }
        }
        None
    }

    pub(crate) fn connect(&mut self, service: &str, caller: TaskHandle) -> Result<IpcConnectionHandle, IpcConnectionError> {
        if let Some(binding_handler) = self.registry.get(service).copied() {
            if let Ok(server_binding) = self.bindings.borrow(binding_handler.into()) {
                let client_mailbox_handle = self.mailbox_manager.create();
                let server_mailbox_handle = server_binding.mailbox_handle;
                let connection = IpcConnection {
                    server_mailbox: server_mailbox_handle,
                    client_mailbox: client_mailbox_handle,
                    client_task: caller
                };
                if let Ok(connection_handle) = self.connections.add(connection) {
                    let connection_handle = IpcConnectionHandle::from(connection_handle);
                    self.by_client.entry(caller).or_default().push(connection_handle);
                    Ok(connection_handle)
                } else {
                    Err(IpcConnectionError::ConnectionCannotBeEstablished)
                }
            } else {
                Err(IpcConnectionError::ServerNotFound)
            }
        } else {
            Err(IpcConnectionError::ServerNotFound)
        }
    }

    pub(crate) fn disconnect(&mut self, connection_handle: IpcConnectionHandle) {
        let (client_mailbox, client_task) = match self.connections.borrow(connection_handle.into()) {
            Ok(connection) => (connection.client_mailbox, connection.client_task),
            Err(_) => return,
        };
        if let Some(handles) = self.by_client.get_mut(&client_task) {
            handles.retain(|live| *live != connection_handle);
            if handles.is_empty() {
                self.by_client.remove(&client_task);
            }
        }
        self.mailbox_manager.remove(client_mailbox);
        let _ = self.connections.remove(connection_handle.into());
        self.data_manager.gc_connection(connection_handle);
    }

    pub(crate) fn close_connections_of(&mut self, task: TaskHandle) {
        let owned = self.by_client.remove(&task).unwrap_or_default();
        for connection in owned {
            self.disconnect(connection);
        }
        self.data_manager.gc_task(task);
    }

    pub(crate) fn discard_parked_futures(&mut self, handles: &[FutureHandle]) {
        self.mailbox_manager.discard_futures(handles);
    }

    pub(crate) fn send_message(&mut self, caller: TaskHandle, envelope: &Message) -> Result<(), IpcSendError> {
        let connection = match IpcConnectionHandle::from_packed(envelope.conn() as usize) {
            Some(connection) => connection,
            None => return Err(IpcSendError::ConnectionNotFound),
        };
        let destination = match self.connections.borrow(connection.into()) {
            Ok(conn) => {
                if caller == conn.client_task {
                    conn.server_mailbox
                } else {
                    conn.client_mailbox
                }
            }
            Err(_) => return Err(IpcSendError::ConnectionNotFound),
        };
        self.mailbox_manager.push_back(destination, *envelope)
    }

    pub(crate) fn accept_message_async(
        &mut self,
        server_binding_handle: IpcBindingHandle,
        owner: FutureOwner,
        caller: TaskHandle,
    ) -> Option<FutureHandle> {
        if let Ok(server_binding) = self.bindings.borrow(server_binding_handle.into()) {
            let server_mailbox_handle = server_binding.mailbox_handle;
            self.mailbox_manager.pop_front_async(server_mailbox_handle, owner, caller)
        } else {
            self.registrar.register(
                Box::new(IpcMessageFuture::with_error(caller, IpcReceiveError::ConnectionNotFound)),
                owner,
            )
        }
    }

    pub(crate) fn receive_message_async(
        &mut self,
        connection_handle: IpcConnectionHandle,
        owner: FutureOwner,
        caller: TaskHandle,
    ) -> Option<FutureHandle> {
        if let Ok(connection) = self.connections.borrow(connection_handle.into()) {
            self.mailbox_manager.pop_front_async(connection.client_mailbox, owner, caller)
        } else {
            self.registrar.register(
                Box::new(IpcMessageFuture::with_error(caller, IpcReceiveError::ConnectionNotFound)),
                owner,
            )
        }
    }

    pub(crate) fn deliver_to_service(
        &mut self,
        service: &str,
        message: Message,
    ) -> Result<(), DeliverError> {
        let Some(binding_handle) = self.registry.get(service).copied() else {
            return Err(DeliverError::ServiceNotFound);
        };
        let Ok(server_binding) = self.bindings.borrow(binding_handle.into()) else {
            return Err(DeliverError::ServiceNotFound);
        };
        let server_mailbox = server_binding.mailbox_handle;
        match self.mailbox_manager.push_back(server_mailbox, message) {
            Ok(()) => Ok(()),
            Err(IpcSendError::ConnectionCongested) => Err(DeliverError::Congested),
            Err(IpcSendError::ConnectionNotFound) => Err(DeliverError::ServiceNotFound),
        }
    }
}

#[allow(dead_code)]
impl IpcManager {

    pub(crate) fn write_data(
        &mut self,
        caller: TaskHandle,
        connection: IpcConnectionHandle,
        payload: &[u8],
    ) -> Result<IpcDataHandle, DataError> {
        self.connections
            .borrow(connection.into())
            .map_err(|_| DataError::ConnectionNotFound)?;
        self.data_manager.write(caller, connection, payload)
    }

    pub(crate) fn read_data(
        &mut self,
        caller: TaskHandle,
        token: IpcDataHandle,
        dst: &mut [u8],
    ) -> Result<usize, DataError> {
        let (connection, writer) = self.data_manager.locate(caller, token)?;
        if !self.readable_by(caller, connection, writer) {
            return Err(DataError::NotReadable);
        }
        Ok(self.data_manager.copy_out(token, dst))
    }

    pub(crate) fn release_data(
        &mut self,
        caller: TaskHandle,
        token: IpcDataHandle,
    ) -> Result<(), DataError> {
        let (connection, writer) = self.data_manager.object_endpoints(token)?;
        if caller != writer && !self.readable_by(caller, connection, writer) {
            return Err(DataError::NotFound);
        }
        self.data_manager.release(token)
    }

    fn readable_by(
        &self,
        caller: TaskHandle,
        connection: IpcConnectionHandle,
        writer: TaskHandle,
    ) -> bool {
        caller != writer
            && self
                .connections
                .borrow(connection.into())
                .map(|conn| caller == conn.client_task || writer == conn.client_task)
                .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::arena::PAGE_SLOTS;
    use crate::future::Future;
    use crate::ipc::fake_futures::{
        FAKE_DELIVERED, FAKE_LIVE, FAKE_REGISTERED, fake_ports, registered_future,
        reset_fakes, take_abandoned, take_delivered, take_registered,
    };
    use crate::kernel_services::init as init_services;
    use crate::kernel_services::services;
    use crate::kernel_services::{FutureRegistryReceiver, FutureRegistryRegistrar};
    use crate::ports::driven::{ForRegisteringFutures, ForSettlingReceives};
    use alloc::vec;
    use system::ipc::MESSAGE_PAYLOAD_BYTES;

    const CLIENT_TASK: TaskHandle = TaskHandle::new(1, 1);
    const SERVER_TASK: TaskHandle = TaskHandle::new(2, 1);
    const INTRUDER: TaskHandle = TaskHandle::new(3, 1);

    fn manager() -> IpcManager {
        reset_fakes();
        IpcManager::new(fake_ports())
    }

    fn real_ports() -> MailboxPorts {
        init_services();
        let registrar: &'static dyn ForRegisteringFutures = Box::leak(Box::new(FutureRegistryRegistrar {
            future_registry: services().future_registry,
        })) as &'static dyn ForRegisteringFutures;
        let receives: &'static dyn ForSettlingReceives = Box::leak(Box::new(FutureRegistryReceiver {
            future_registry: services().future_registry,
        })) as &'static dyn ForSettlingReceives;
        MailboxPorts::new(registrar, receives)
    }

    fn bind_and_connect(manager: &mut IpcManager, service: &str) -> (IpcBindingHandle, IpcConnectionHandle) {
        let binding = manager.bind_service(service, None).unwrap();
        let connection = manager.connect(service, CLIENT_TASK).unwrap();
        (binding, connection)
    }

    fn delivered_message(fh: FutureHandle) -> Message {
        if let Some((_, message)) = FAKE_DELIVERED.borrow().iter().find(|(handle, _)| *handle == fh) {
            return *message;
        }
        let registered = FAKE_REGISTERED.borrow();
        let future = registered
            .iter()
            .find(|(handle, _)| *handle == fh)
            .expect("no recorded future for this handle")
            .1
            .as_any()
            .downcast_ref::<IpcMessageFuture>()
            .unwrap();
        future.result().unwrap()
    }

    fn real_delivered_message(fh: FutureHandle) -> Message {
        let registry = services().future_registry.borrow_mut();
        let future_box = registry.borrow_mut(fh).unwrap();
        let ipc_future = future_box.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
        ipc_future.result().unwrap()
    }

    #[test]
    fn client_send_accept_delivers_envelope() {
        let mut manager = manager();
        let (binding, connection) = bind_and_connect(&mut manager, "msg/e2e");

        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = core::array::from_fn(|i| (i * 7 + 3) as u8);
        assert_eq!(manager.send_message(CLIENT_TASK, &Message::new(connection.pack() as u32, &pattern)), Ok(()));

        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        let delivered = delivered_message(fh);
        assert_eq!(delivered.conn(), connection.pack() as u32);
        assert_eq!(delivered.data(), &pattern);
    }

    #[test]
    fn server_reply_reaches_client_mailbox() {
        let mut manager = manager();
        let (binding, connection) = bind_and_connect(&mut manager, "msg/reply");

        let request_pattern = [0x11u8; MESSAGE_PAYLOAD_BYTES];
        assert_eq!(manager.send_message(CLIENT_TASK, &Message::new(connection.pack() as u32, &request_pattern)), Ok(()));
        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        let delivered = delivered_message(fh);
        assert_eq!(delivered.conn(), connection.pack() as u32);

        let reply_pattern = [0x22u8; MESSAGE_PAYLOAD_BYTES];
        assert_eq!(manager.send_message(SERVER_TASK, &Message::new(delivered.conn(), &reply_pattern)), Ok(()));

        let fh = manager.receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK).unwrap();
        let reply = delivered_message(fh);
        assert_eq!(reply.conn(), connection.pack() as u32);
        assert_eq!(reply.data(), &reply_pattern);
    }

    #[test]
    fn send_on_stale_connection_rejected() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "msg/stale");
        manager.disconnect(connection);

        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Err(IpcSendError::ConnectionNotFound)
        );
    }

    #[test]
    fn send_on_recycled_connection_slot_rejected() {
        let mut manager = manager();
        let (_binding, c1) = bind_and_connect(&mut manager, "msg/aba");
        manager.disconnect(c1);

        for _ in 1..PAGE_SLOTS {
            let filler = manager.connect("msg/aba", CLIENT_TASK).unwrap();
            manager.disconnect(filler);
        }

        let c2 = manager.connect("msg/aba", CLIENT_TASK).unwrap();
        assert_eq!(c2.index(), c1.index());
        assert_eq!(c2.generation(), c1.generation() + 1);

        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(c1.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Err(IpcSendError::ConnectionNotFound)
        );
        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(c2.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Ok(())
        );
    }

    #[test]
    fn send_congested_at_32_and_recovers_after_receive() {
        let mut manager = manager();
        let (binding, connection) = bind_and_connect(&mut manager, "msg/flood");

        let envelope = Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES]);
        for _ in 0..32 {
            assert_eq!(manager.send_message(CLIENT_TASK, &envelope), Ok(()));
        }
        assert_eq!(manager.send_message(CLIENT_TASK, &envelope), Err(IpcSendError::ConnectionCongested));

        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        let consumed = delivered_message(fh);
        assert_eq!(consumed.conn(), connection.pack() as u32);
        assert_eq!(consumed.data(), &[0u8; MESSAGE_PAYLOAD_BYTES]);

        assert_eq!(manager.send_message(CLIENT_TASK, &envelope), Ok(()));
    }

    #[test]
    fn accept_before_connect_delivers_message() {
        let mut manager = manager();
        let binding = manager.bind_service("msg/early", None).unwrap();

        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        {
            let registered = take_registered();
            let parked = registered_future(&registered, fh)
                .expect("the parked accept registered a future");
            assert!(!parked.is_completed());
        }

        let connection = manager.connect("msg/early", CLIENT_TASK).unwrap();
        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = core::array::from_fn(|i| (255 - i as u8) as u8);
        assert_eq!(manager.send_message(CLIENT_TASK, &Message::new(connection.pack() as u32, &pattern)), Ok(()));

        let delivered = delivered_message(fh);
        assert_eq!(delivered.conn(), connection.pack() as u32);
        assert_eq!(delivered.data(), &pattern);
    }

    #[test]
    fn receive_on_dead_connection_yields_error_future() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "msg/deadrecv");
        manager.disconnect(connection);

        let fh = manager.receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK).unwrap();
        let registered = take_registered();
        let future = registered_future(&registered, fh)
            .expect("the failed receive registered an error future");
        assert!(future.is_completed());
        assert!(matches!(
            future.result(),
            Err(IpcReceiveError::ConnectionNotFound)
        ));
    }

    #[test]
    fn accept_on_unknown_binding_yields_error_future() {
        let mut manager = manager();

        let fh = manager.accept_message_async(IpcBindingHandle::new(99, 1), FutureOwner::Kernel, SERVER_TASK).unwrap();
        let registered = take_registered();
        let future = registered_future(&registered, fh)
            .expect("the failed accept registered an error future");
        assert!(future.is_completed());
        assert!(matches!(
            future.result(),
            Err(IpcReceiveError::ConnectionNotFound)
        ));
    }

    #[test]
    fn send_on_error_bit_conn_word_rejected() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "msg/garbage");
        let malformed_conn = (system::error::ERROR_BIT | connection.pack()) as u32;
        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(malformed_conn, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Err(IpcSendError::ConnectionNotFound)
        );
    }

    #[test]
    fn bind_connect_succeeds_then_taken_and_absent_names_are_refused() {
        let mut manager = manager();
        let binding = manager.bind_service("pin/basic", None).expect("the first bind of a free name");
        let connection = manager.connect("pin/basic", CLIENT_TASK).expect("connect to the bound name");

        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Ok(())
        );
        let delivered = delivered_message(
            manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap()
        );
        assert_eq!(delivered.conn(), connection.pack() as u32);

        assert_eq!(manager.bind_service("pin/basic", None), Err(IpcBindingError::AlreadyBound));
        assert_eq!(manager.connect("pin/absent", CLIENT_TASK), Err(IpcConnectionError::ServerNotFound));
    }

    #[test]
    fn names_without_class_instance_syntax_are_refused() {
        let mut manager = manager();
        for name in [
            "NO-SLASH",
            "two/slashes/here",
            "/leading",
            "trailing/",
            "empty//segment",
            "",
            "has space/class",
            "sym!bol/instance",
        ] {
            assert_eq!(
                manager.bind_service(name, None),
                Err(IpcBindingError::InvalidName),
                "the kernel refuses {name:?}: not class/instance syntax"
            );
        }
        assert!(
            manager.bind_service("class/abcdefghijklmnopqrstuvwxyz", None).is_ok(),
            "a 32-byte name binds"
        );
        assert_eq!(
            manager.bind_service("class/abcdefghijklmnopqrstuvwxyzZ", None),
            Err(IpcBindingError::InvalidName),
            "a 33-byte name is refused"
        );
        assert!(
            manager.bind_service("My-Class_1/a-b_2", None).is_ok(),
            "the allowed charset binds: alphanumerics, dash and underscore"
        );
    }

    #[test]
    fn unbind_group_releases_only_the_groups_names() {
        let mut manager = manager();
        let group_a = GroupId::allocate();
        let group_b = GroupId::allocate();
        manager.bind_service("unbind/a", Some(group_a)).unwrap();
        manager.bind_service("unbind/b", Some(group_b)).unwrap();
        manager.bind_service("unbind/kernel", None).unwrap();

        manager.unbind_group(group_a);

        assert!(
            manager.bind_service("unbind/a", None).is_ok(),
            "the released name rebinds: a restarted daemon takes it back"
        );
        assert_eq!(
            manager.bind_service("unbind/b", None),
            Err(IpcBindingError::AlreadyBound),
            "the other group's name stays bound"
        );
        assert_eq!(
            manager.bind_service("unbind/kernel", None),
            Err(IpcBindingError::AlreadyBound),
            "the kernel-hosted name stays bound"
        );
    }

    #[test]
    fn unbind_group_removes_the_mailbox_and_keeps_the_clients_connection() {
        let mut manager = manager();
        let group = GroupId::allocate();
        let binding = manager.bind_service("unbind/mailbox", Some(group)).unwrap();
        let connection = manager.connect("unbind/mailbox", CLIENT_TASK).unwrap();
        let parked_accept = manager
            .accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK)
            .unwrap();
        assert!(FAKE_LIVE.borrow().contains(&parked_accept));

        manager.unbind_group(group);

        assert_eq!(
            take_abandoned(),
            vec![parked_accept],
            "the accept parked on the dead server's mailbox is abandoned"
        );
        assert_eq!(
            manager.send_message(
                CLIENT_TASK,
                &Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])
            ),
            Err(IpcSendError::ConnectionNotFound),
            "a send on the connection answers the error path instead of writing into the removed mailbox"
        );
        let parked_receive = manager
            .receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK)
            .unwrap();
        let registered = take_registered();
        let future = registered_future(&registered, parked_receive)
            .expect("the client's own mailbox stays parkable after the server's unbind");
        assert!(
            !future.is_completed(),
            "the client connection survives the server's unbind"
        );
        let error_accept = manager
            .accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK)
            .unwrap();
        let registered = take_registered();
        let error_future = registered_future(&registered, error_accept)
            .expect("the accept on the removed binding registered an error future");
        assert!(matches!(
            error_future.result(),
            Err(IpcReceiveError::ConnectionNotFound)
        ));
    }

    #[test]
    fn a_parked_client_receive_stays_parked_when_its_server_group_dies() {
        let mut manager = manager();
        let group = GroupId::allocate();
        manager.bind_service("unbind/parked", Some(group)).unwrap();
        let connection = manager.connect("unbind/parked", CLIENT_TASK).unwrap();

        let parked_receive = manager
            .receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK)
            .unwrap();
        assert!(FAKE_LIVE.borrow().contains(&parked_receive));

        manager.unbind_group(group);

        assert!(
            take_abandoned().is_empty(),
            "the client's receive sits on the client's own mailbox, which the unbind does not touch"
        );
        assert!(
            FAKE_LIVE.borrow().contains(&parked_receive),
            "the parked receive survives the server's death"
        );
        let registered = take_registered();
        let future = registered_future(&registered, parked_receive)
            .expect("the parked receive stays registered");
        assert!(
            !future.is_completed(),
            "it stays parked: no reply can arrive once the server's mailbox is gone"
        );
        assert_eq!(
            manager.send_message(
                CLIENT_TASK,
                &Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])
            ),
            Err(IpcSendError::ConnectionNotFound),
            "the connection's sends fail against the removed server mailbox"
        );
    }

    #[test]
    fn unbind_group_scans_a_thousand_entry_registry() {
        let mut manager = manager();
        let doomed = GroupId::allocate();
        let survivor = GroupId::allocate();
        for index in 0..1000 {
            let name = alloc::format!("scan/svc{index}");
            manager.bind_service(&name, Some(doomed)).unwrap();
        }
        manager.bind_service("scan/keeper", Some(survivor)).unwrap();

        manager.unbind_group(doomed);

        assert_eq!(
            manager.registry.len(),
            1,
            "only the survivor's registry entry remains after the scan"
        );
        assert!(
            manager.bind_service("scan/svc0", None).is_ok(),
            "a released name in the thousand-entry registry rebinds"
        );
        assert_eq!(
            manager.bind_service("scan/keeper", None),
            Err(IpcBindingError::AlreadyBound),
            "the survivor's name stays bound"
        );
    }

    #[test]
    fn list_classes_derives_the_sorted_distinct_first_segments() {
        let mut manager = manager();
        manager.bind_service("beta/two", None).unwrap();
        manager.bind_service("alpha/one", None).unwrap();
        manager.bind_service("alpha/three", None).unwrap();

        assert_eq!(manager.list_classes(), ["alpha", "beta"]);
    }

    #[test]
    fn a_class_vanishes_with_its_last_service() {
        init_services();
        let mut manager = manager();
        let group = GroupId::allocate();
        manager.bind_service("gone/one", Some(group)).unwrap();
        manager.bind_service("gone/two", Some(group)).unwrap();
        manager.bind_service("kept/one", None).unwrap();

        manager.unbind_group(group);

        assert_eq!(manager.list_classes(), ["kept"]);
        let task_manager = services().task_manager.borrow();
        assert!(manager.list_services(&task_manager, "gone").is_empty());
    }

    #[test]
    fn links_resolve_through_the_clients_group() {
        init_services();
        let mut manager = manager();
        let task = crate::task::Task::new("linker", 0x1000, 0);
        let task_handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        let task_group = services().task_manager.borrow().get_group(task_handle).unwrap();

        let target_group = GroupId::allocate();
        manager.bind_service("tgt/target", Some(target_group)).unwrap();
        manager.bind_service("src/mine", Some(task_group)).unwrap();
        manager.connect("tgt/target", task_handle).unwrap();

        let task_manager = services().task_manager.borrow();
        let rows = manager.list_services(&task_manager, "src");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, "src/mine");
        assert_eq!(rows[0].owner, Some(task_group));
        assert_eq!(rows[0].links, ["tgt/target"]);
    }

    #[test]
    fn a_link_to_a_vanished_path_is_skipped() {
        init_services();
        let mut manager = manager();
        let task = crate::task::Task::new("linker", 0x1000, 0);
        let task_handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        let task_group = services().task_manager.borrow().get_group(task_handle).unwrap();

        let target_group = GroupId::allocate();
        manager.bind_service("tgt/target", Some(target_group)).unwrap();
        manager.bind_service("src/mine", Some(task_group)).unwrap();
        manager.connect("tgt/target", task_handle).unwrap();

        manager.unbind_group(target_group);

        let task_manager = services().task_manager.borrow();
        let rows = manager.list_services(&task_manager, "src");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].links, Vec::<String>::new());
    }

    #[test]
    fn kernel_hosted_rows_carry_no_links() {
        init_services();
        let mut manager = manager();
        let task = crate::task::Task::new("caller", 0x1000, 0);
        let task_handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        manager.bind_service("krn/svc", None).unwrap();
        manager.bind_service("tgt/other", None).unwrap();
        manager.connect("tgt/other", task_handle).unwrap();

        let task_manager = services().task_manager.borrow();
        let rows = manager.list_services(&task_manager, "krn");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].owner, None);
        assert!(rows[0].links.is_empty());
    }

    #[test]
    fn deliver_to_service_wakes_parked_accept() {
        let mut manager = IpcManager::new(real_ports());
        crate::scheduler::wire_scheduler_for_tests();
        let binding = manager.bind_service("evt/wake", None).unwrap();

        let task = crate::task::Task::new("waiter", 0x1000, 0);
        let task_handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services()
            .task_manager
            .borrow_mut()
            .set_state(task_handle, crate::task::TaskState::Blocked);

        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        services()
            .future_registry
            .borrow_mut()
            .register_waiter(fh, task_handle);

        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = [0x2A; MESSAGE_PAYLOAD_BYTES];
        assert_eq!(
            manager.deliver_to_service("evt/wake", Message::new(system::ipc::KERNEL_EVENT_CONN, &pattern)),
            Ok(())
        );

        assert_eq!(
            services().task_manager.borrow().get_state(task_handle),
            crate::task::TaskState::Ready
        );
        let delivered = real_delivered_message(fh);
        assert_eq!(delivered.conn(), system::ipc::KERNEL_EVENT_CONN);
        assert_eq!(delivered.data(), &pattern);
    }

    #[test]
    fn accept_and_receive_park_in_one_waiters_structure_and_discard_prunes_either() {
        let mut manager = manager();
        take_delivered();
        let (binding, connection) = bind_and_connect(&mut manager, "park/same");

        let accept = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        let receive = manager.receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK).unwrap();

        let request = Message::new(connection.pack() as u32, &[0x61; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.send_message(CLIENT_TASK, &request), Ok(()));
        let delivered = take_delivered();
        assert_eq!(delivered, alloc::vec![(accept, request)]);

        let reply = Message::new(connection.pack() as u32, &[0x72; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.send_message(SERVER_TASK, &reply), Ok(()));
        let delivered = take_delivered();
        assert_eq!(delivered, alloc::vec![(receive, reply)]);

        let parked_again = manager.receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK).unwrap();
        manager.mailbox_manager.discard_futures(&[parked_again]);

        let later = Message::new(connection.pack() as u32, &[0x62; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.send_message(SERVER_TASK, &later), Ok(()));
        assert!(take_delivered().is_empty());
    }

    #[test]
    fn deliver_to_unbound_service_is_service_not_found() {
        let mut manager = manager();
        assert_eq!(
            manager.deliver_to_service("evt/absent", Message::new(system::ipc::KERNEL_EVENT_CONN, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Err(DeliverError::ServiceNotFound)
        );
    }

    #[test]
    fn deliver_before_park_queues_message() {
        let mut manager = manager();
        let binding = manager.bind_service("evt/early", None).unwrap();
        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = [0x1C; MESSAGE_PAYLOAD_BYTES];
        assert_eq!(
            manager.deliver_to_service("evt/early", Message::new(system::ipc::KERNEL_EVENT_CONN, &pattern)),
            Ok(())
        );

        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        let delivered = delivered_message(fh);
        assert_eq!(delivered.conn(), system::ipc::KERNEL_EVENT_CONN);
        assert_eq!(delivered.data(), &pattern);
    }

    #[test]
    fn deliver_congested_at_32_and_recovers_after_accept() {
        let mut manager = manager();
        let binding = manager.bind_service("evt/flood", None).unwrap();
        let envelope = Message::new(system::ipc::KERNEL_EVENT_CONN, &[0x36; MESSAGE_PAYLOAD_BYTES]);
        for _ in 0..32 {
            assert_eq!(manager.deliver_to_service("evt/flood", envelope), Ok(()));
        }
        assert_eq!(
            manager.deliver_to_service("evt/flood", envelope),
            Err(DeliverError::Congested)
        );

        let fh = manager.accept_message_async(binding, FutureOwner::Kernel, SERVER_TASK).unwrap();
        assert_eq!(delivered_message(fh).conn(), system::ipc::KERNEL_EVENT_CONN);
        assert_eq!(manager.deliver_to_service("evt/flood", envelope), Ok(()));
    }

    #[test]
    fn send_message_never_carries_the_kernel_event_conn() {
        let mut manager = manager();
        let (_binding, _connection) = bind_and_connect(&mut manager, "evt/forge");
        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(system::ipc::KERNEL_EVENT_CONN, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Err(IpcSendError::ConnectionNotFound)
        );
    }

    #[test]
    fn disconnect_drops_queued_envelopes() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "msg/drain");

        assert_eq!(
            manager.send_message(SERVER_TASK, &Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Ok(())
        );
        manager.disconnect(connection);

        let fh = manager.receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK).unwrap();
        let registered = take_registered();
        let future = registered_future(&registered, fh)
            .expect("the receive after disconnect registered an error future");
        assert!(future.is_completed());
        assert!(matches!(
            future.result(),
            Err(IpcReceiveError::ConnectionNotFound)
        ));
    }

    #[test]
    fn close_connections_of_closes_only_the_dying_clients_connections() {
        let mut manager = manager();
        let (_binding, mine) = bind_and_connect(&mut manager, "close/pair");
        let theirs = manager.connect("close/pair", INTRUDER).unwrap();

        manager.close_connections_of(CLIENT_TASK);

        assert_eq!(
            manager.send_message(CLIENT_TASK, &Message::new(mine.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Err(IpcSendError::ConnectionNotFound)
        );
        assert_eq!(
            manager.send_message(INTRUDER, &Message::new(theirs.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Ok(())
        );
    }

    #[test]
    fn close_connections_of_abandons_parked_receives() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "close/park");
        let parked = manager.receive_message_async(connection, FutureOwner::Kernel, CLIENT_TASK).unwrap();
        assert!(FAKE_LIVE.borrow().contains(&parked));

        manager.close_connections_of(CLIENT_TASK);

        assert_eq!(take_abandoned(), vec![parked]);
    }

    #[test]
    fn close_connections_of_refunds_the_written_budget() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "close/budget");
        let chunk = vec![3u8; 64 * 1024];
        for _ in 0..4 {
            manager.write_data(CLIENT_TASK, connection, &chunk).unwrap();
        }

        manager.close_connections_of(CLIENT_TASK);

        let reconnected = manager.connect("close/budget", CLIENT_TASK).unwrap();
        for _ in 0..4 {
            assert!(manager.write_data(CLIENT_TASK, reconnected, &chunk).is_ok());
        }
    }

    #[test]
    fn close_connections_of_reclaims_a_dead_writers_objects_on_foreign_connections() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "close/writer");
        let token = manager.write_data(SERVER_TASK, connection, b"parked push").unwrap();

        manager.close_connections_of(SERVER_TASK);

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(CLIENT_TASK, token, &mut dst), Err(DataError::NotFound));
        assert_eq!(
            manager.send_message(INTRUDER, &Message::new(connection.pack() as u32, &[0u8; MESSAGE_PAYLOAD_BYTES])),
            Ok(())
        );
    }

    #[test]
    fn disconnect_gc_frees_objects_and_refunds_budget() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/gc");
        let chunk = vec![3u8; 64 * 1024];
        let first = manager.write_data(CLIENT_TASK, connection, &chunk).unwrap();
        let second = manager.write_data(CLIENT_TASK, connection, &chunk).unwrap();
        manager.disconnect(connection);

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(SERVER_TASK, first, &mut dst), Err(DataError::NotFound));
        assert_eq!(manager.read_data(SERVER_TASK, second, &mut dst), Err(DataError::NotFound));

        let reconnected = manager.connect("data/gc", CLIENT_TASK).unwrap();
        for _ in 0..4 {
            assert!(manager.write_data(CLIENT_TASK, reconnected, &chunk).is_ok());
        }
    }

    #[test]
    fn write_on_dead_connection_is_connection_not_found() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/dead");
        manager.disconnect(connection);
        assert_eq!(
            manager.write_data(CLIENT_TASK, connection, b"payload"),
            Err(DataError::ConnectionNotFound)
        );
    }

    #[test]
    fn read_membership_rejects_non_client_intruder() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/member");
        let token = manager.write_data(SERVER_TASK, connection, b"server written").unwrap();

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(INTRUDER, token, &mut dst), Err(DataError::NotReadable));

        let copied = manager.read_data(CLIENT_TASK, token, &mut dst).unwrap();
        assert_eq!(&dst[..copied], b"server written");
    }

    #[test]
    fn a_task_cannot_read_the_object_it_wrote() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/own");
        let token = manager.write_data(CLIENT_TASK, connection, b"mine").unwrap();

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(CLIENT_TASK, token, &mut dst), Err(DataError::NotReadable));
    }

    #[test]
    fn release_by_the_writer_refunds_the_written_budget() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/refund");
        let chunk = vec![3u8; 64 * 1024];
        let mut tokens = Vec::new();
        for _ in 0..4 {
            tokens.push(manager.write_data(CLIENT_TASK, connection, &chunk).unwrap());
        }
        assert_eq!(
            manager.write_data(CLIENT_TASK, connection, &chunk),
            Err(DataError::BudgetExceeded)
        );

        assert_eq!(manager.release_data(CLIENT_TASK, tokens[0]), Ok(()));

        assert!(manager.write_data(CLIENT_TASK, connection, &chunk).is_ok());
    }

    #[test]
    fn a_client_releases_a_server_object_it_read() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/reader-release");
        let token = manager.write_data(SERVER_TASK, connection, b"server reply").unwrap();

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(CLIENT_TASK, token, &mut dst), Ok(12));
        assert_eq!(manager.release_data(CLIENT_TASK, token), Ok(()));
        assert_eq!(manager.read_data(CLIENT_TASK, token, &mut dst), Err(DataError::NotFound));
    }

    #[test]
    fn a_server_releases_a_client_object_it_read() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/server-release");
        let token = manager.write_data(CLIENT_TASK, connection, b"client request").unwrap();

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(SERVER_TASK, token, &mut dst), Ok(14));
        assert_eq!(manager.release_data(SERVER_TASK, token), Ok(()));
        assert_eq!(manager.read_data(SERVER_TASK, token, &mut dst), Err(DataError::NotFound));
    }

    #[test]
    fn a_third_task_cannot_release_a_server_object() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/intruder-release");
        let token = manager.write_data(SERVER_TASK, connection, b"server reply").unwrap();

        assert_eq!(manager.release_data(INTRUDER, token), Err(DataError::NotFound));

        let mut dst = [0u8; 16];
        assert_eq!(manager.read_data(CLIENT_TASK, token, &mut dst), Ok(12));
    }

    #[test]
    fn client_written_object_readable_by_server_task() {
        let mut manager = manager();
        let (_binding, connection) = bind_and_connect(&mut manager, "data/pair");
        let token = manager.write_data(CLIENT_TASK, connection, b"client written").unwrap();

        let mut dst = [0u8; 16];
        let copied = manager.read_data(SERVER_TASK, token, &mut dst).unwrap();
        assert_eq!(&dst[..copied], b"client written");
    }

    #[test]
    fn a_pipeline_worth_of_connections_stays_well_under_the_arena_cap() {
        let mut manager = manager();
        manager.bind_service("pipe/limits", None).unwrap();
        let mut opened = Vec::new();
        for _ in 0..7 {
            opened.push(manager.connect("pipe/limits", CLIENT_TASK).unwrap());
        }
        assert_eq!(opened.len(), 7);
        for _ in 0..(2 * 16 + 1) {
            assert!(manager.connect("pipe/limits", CLIENT_TASK).is_ok());
        }
        assert!(ARENA_MAX_SLOTS >= 40);
    }

    #[test]
    fn a_null_pointer_bind_never_reaches_the_real_manager() {
        use crate::syscall::hosts::KernelIpcHost;
        use crate::syscall::ipc::{Request, handle};
        use crate::syscall::user_memory::UserAddr;
        use crate::syscall::user_memory::tests::FakeUserMemory;
        use system::error::ErrorCode;

        init_services();
        let fake = FakeUserMemory::new();
        let value = handle(&KernelIpcHost, &fake, Request::Bind { name_ptr: UserAddr(0), name_len: 3 });
        assert_eq!(value, ErrorCode::UserPointerInvalid.to_reg());
        {
            let manager = services().ipc_manager.borrow();
            assert!(!manager.registry.contains_key(""), "no pointer-less Bind registers a service");
        }
        assert!(services().ipc_manager.borrow_mut().bind_service("zero/cell-after", None).is_ok(), "the real manager stays usable");
    }
}
