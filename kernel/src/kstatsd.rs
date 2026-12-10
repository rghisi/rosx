use crate::future::FutureOwner;
use crate::handle::{FutureHandle, IpcBindingHandle, IpcConnectionHandle, IpcDataHandle};
use crate::ipc::errors::{DataError, IpcBindingError, IpcSendError};
use crate::ipc::message_future::IpcMessageFuture;
use crate::irq_guard::IrqCell;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::platform::platform::Platform;
use crate::memory::memory_manager::MemoryStats;
use crate::ports::driven::ForGroupMemory;
use crate::task::{GroupId, TaskHandle, TaskState};
use crate::task_manager::ProcessSnapshot;
use alloc::vec;
use alloc::vec::Vec;
use system::ipc::{MESSAGE_PAYLOAD_BYTES, Message, encode_data_token};
use system::kstats::{
    KSTATSD_SERVICE_NAME, KstatsRequest, MemorySnapshot, ProcessRecord, decode_request,
    encode_memory_snapshot, encode_process_table, process_table_bytes_for,
    PROCESS_STATE_BLOCKED, PROCESS_STATE_CREATED, PROCESS_STATE_READY, PROCESS_STATE_RUNNING,
};

static PROCESS_TABLE_SECTION: IrqCell = IrqCell::new("kstatsd_process_table");

pub(crate) trait KstatsHost {
    fn current_task(&self) -> TaskHandle;
    fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError>;
    fn accept(&self, binding: IpcBindingHandle, task: TaskHandle) -> Option<FutureHandle>;
    fn await_request(&self, accepted: FutureHandle) -> Option<Message>;
    fn pause(&self);
    fn memory_stats(&self) -> MemoryStats;
    fn uptime_ms(&self) -> u64;
    fn process_rows(&self) -> Vec<ProcessSnapshot>;
    fn group_bytes(&self, group: GroupId) -> usize;
    fn write_table(
        &self,
        writer: TaskHandle,
        connection: IpcConnectionHandle,
        blob: &[u8],
    ) -> Result<IpcDataHandle, DataError>;
    fn send(&self, writer: TaskHandle, message: &Message) -> Result<(), IpcSendError>;
}

pub(crate) struct KernelKstatsHost<P: Platform> {
    marker: core::marker::PhantomData<P>,
}

impl<P: Platform> KstatsHost for KernelKstatsHost<P> {
    fn current_task(&self) -> TaskHandle {
        kernel::<P>().execution_state.current_task()
    }

    fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError> {
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service(KSTATSD_SERVICE_NAME)
    }

    fn accept(&self, binding: IpcBindingHandle, task: TaskHandle) -> Option<FutureHandle> {
        services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, FutureOwner::Kernel, task)
    }

    fn await_request(&self, accepted: FutureHandle) -> Option<Message> {
        kernel::<P>()
            .wait::<IpcMessageFuture>(accepted)?
            .result()
            .ok()
    }

    fn pause(&self) {
        kernel::<P>().task_yield();
    }

    fn memory_stats(&self) -> MemoryStats {
        services().memory_manager.stats()
    }

    fn uptime_ms(&self) -> u64 {
        kernel::<P>().get_system_time()
    }

    fn process_rows(&self) -> Vec<ProcessSnapshot> {
        services().task_manager.borrow().snapshot_processes()
    }

    fn group_bytes(&self, group: GroupId) -> usize {
        services().memory_manager.group_bytes(group)
    }

    fn write_table(
        &self,
        writer: TaskHandle,
        connection: IpcConnectionHandle,
        blob: &[u8],
    ) -> Result<IpcDataHandle, DataError> {
        services()
            .ipc_manager
            .borrow_mut()
            .write_data(writer, connection, blob)
    }

    fn send(&self, writer: TaskHandle, message: &Message) -> Result<(), IpcSendError> {
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(writer, message)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Served {
    Replied,
    NoMessage,
    Ignored,
}

fn wire_state(state: TaskState) -> u8 {
    match state {
        TaskState::Running => PROCESS_STATE_RUNNING,
        TaskState::Ready => PROCESS_STATE_READY,
        TaskState::Blocked => PROCESS_STATE_BLOCKED,
        _ => PROCESS_STATE_CREATED,
    }
}

pub fn main<P: Platform>() {
    let host = KernelKstatsHost::<P> {
        marker: core::marker::PhantomData,
    };
    let Ok(binding) = host.bind() else {
        return;
    };
    loop {
        if serve_one(&host, binding) == Served::NoMessage {
            host.pause();
        }
    }
}

fn serve_one<H: KstatsHost>(host: &H, binding: IpcBindingHandle) -> Served {
    let self_task = host.current_task();
    let Some(accepted) = host.accept(binding, self_task) else {
        return Served::NoMessage;
    };
    let Some(request) = host.await_request(accepted) else {
        return Served::Ignored;
    };
    if let Some(KstatsRequest::ProcessTable) = decode_request(request.data()) {
        return reply_process_table(host, request.conn(), self_task);
    }
    let stats = host.memory_stats();
    let uptime_ms = host.uptime_ms();
    let Some(payload) = reply_payload(request.data(), stats, uptime_ms) else {
        return Served::Ignored;
    };
    let _ = host.send(self_task, &Message::new(request.conn(), &payload));
    Served::Replied
}

fn reply_process_table<H: KstatsHost>(host: &H, conn: u32, writer: TaskHandle) -> Served {
    let Some(connection) = IpcConnectionHandle::from_packed(conn as usize) else {
        return Served::Ignored;
    };
    let (rows, mem_bytes) = {
        let _section = PROCESS_TABLE_SECTION.acquire();
        let rows = host.process_rows();
        let mem_bytes: Vec<usize> = rows
            .iter()
            .map(|row| host.group_bytes(GroupId::from_value(row.group)))
            .collect();
        (rows, mem_bytes)
    };
    let records: Vec<ProcessRecord> = rows
        .iter()
        .zip(mem_bytes.iter())
        .map(|(row, bytes)| ProcessRecord {
            pid: row.group as u32,
            state: wire_state(row.state),
            thread_count: row.thread_count,
            mem_bytes: *bytes as u64,
            name: &row.name[..row.name_len],
        })
        .collect();
    let mut blob = vec![0u8; process_table_bytes_for(records.len())];
    let Some(encoded_len) = encode_process_table(&records, &mut blob) else {
        return Served::Ignored;
    };
    blob.truncate(encoded_len);
    let Ok(token) = host.write_table(writer, connection, &blob) else {
        return Served::Ignored;
    };
    let mut payload = [0u8; MESSAGE_PAYLOAD_BYTES];
    encode_data_token(&mut payload, token.pack() as u32);
    let _ = host.send(writer, &Message::new(conn, &payload));
    Served::Replied
}

fn reply_payload(
    request_data: &[u8; MESSAGE_PAYLOAD_BYTES],
    stats: MemoryStats,
    uptime_ms: u64,
) -> Option<[u8; MESSAGE_PAYLOAD_BYTES]> {
    match decode_request(request_data)? {
        KstatsRequest::MemorySnapshot => Some(encode_memory_snapshot(&snapshot(stats, uptime_ms))),
        KstatsRequest::ProcessTable => None,
    }
}

fn snapshot(stats: MemoryStats, uptime_ms: u64) -> MemorySnapshot {
    MemorySnapshot {
        total_bytes: stats.total_bytes as u64,
        free_bytes: stats.free_bytes as u64,
        largest_free_block: stats.largest_free_block as u64,
        free_block_count: stats.free_block_count as u64,
        uptime_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handle::{IpcConnectionHandle, IpcDataHandle};
    use crate::kernel_cell::KernelCell;
    use crate::kernel_services::init as init_services;
    use crate::task::{TASK_NAME_BYTES, TaskHandle};
    use system::error::ERROR_BIT;
    use system::ipc::decode_data_token;
    use system::kstats::{
        MAX_PROCESS_ENTRIES, MAX_PROCESS_TABLE_BYTES, PROCESS_STATE_BLOCKED, PROCESS_STATE_CREATED,
        PROCESS_STATE_RUNNING, PROCESS_TABLE_HEADER_BYTES, SNAPSHOT_SCHEMA_VERSION,
        decode_memory_snapshot, decode_process_entry, decode_process_table_count,
        encode_memory_request, encode_process_table_request, process_table_bytes_for,
    };

    fn stats_fixture() -> MemoryStats {
        MemoryStats {
            total_bytes: 1024 * 1024,
            free_bytes: 512 * 1024,
            largest_free_block: 256 * 1024,
            free_block_count: 3,
        }
    }

    fn expected_snapshot() -> MemorySnapshot {
        MemorySnapshot {
            total_bytes: 1024 * 1024,
            free_bytes: 512 * 1024,
            largest_free_block: 256 * 1024,
            free_block_count: 3,
            uptime_ms: 1234,
        }
    }

    #[test]
    fn snapshot_request_is_answered_with_the_encoded_snapshot() {
        let reply = reply_payload(&encode_memory_request(), stats_fixture(), 1234).unwrap();
        assert_eq!(decode_memory_snapshot(&reply), Some(expected_snapshot()));
    }

    #[test]
    fn unknown_op_gets_no_reply() {
        let mut request = encode_memory_request();
        request[0] = 99;
        assert!(reply_payload(&request, stats_fixture(), 1234).is_none());
    }

    #[test]
    fn snapshot_request_roundtrips_through_the_ipc_manager() {
        init_services();
        let client = TaskHandle::new(1, 1);
        let server = TaskHandle::new(2, 1);

        let binding = services()
            .ipc_manager
            .borrow_mut()
            .bind_service(KSTATSD_SERVICE_NAME)
            .unwrap();
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect(KSTATSD_SERVICE_NAME, client)
            .unwrap();
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(client, &Message::new(connection.pack() as u32, &encode_memory_request()))
            .unwrap();

        let accepted = services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, FutureOwner::Kernel, server).unwrap();
        let future = services()
            .future_registry
            .borrow_mut()
            .consume(accepted)
            .unwrap();
        let received = future.into_any().downcast::<IpcMessageFuture>().ok().unwrap();
        let request = received.result().unwrap();
        assert_eq!(request.conn(), connection.pack() as u32);

        let payload = reply_payload(request.data(), stats_fixture(), 1234).unwrap();
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(server, &Message::new(request.conn(), &payload))
            .unwrap();

        let pending_reply = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, client).unwrap();
        let future = services()
            .future_registry
            .borrow_mut()
            .consume(pending_reply)
            .unwrap();
        let received = future.into_any().downcast::<IpcMessageFuture>().ok().unwrap();
        let reply = received.result().unwrap();
        assert_eq!(reply.data()[0], SNAPSHOT_SCHEMA_VERSION);
        assert_eq!(decode_memory_snapshot(reply.data()), Some(expected_snapshot()));
    }

    #[test]
    fn reply_to_disconnected_client_is_dropped_without_panic() {
        init_services();
        let client = TaskHandle::new(3, 1);
        let server = TaskHandle::new(4, 1);
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("KSTATSD-DISCONNECT-TEST")
            .unwrap();
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("KSTATSD-DISCONNECT-TEST", client)
            .unwrap();
        services().ipc_manager.borrow_mut().disconnect(connection);
        let stale = IpcConnectionHandle::from_packed(connection.pack()).unwrap();
        let result = services()
            .ipc_manager
            .borrow_mut()
            .send_message(server, &Message::new(stale.pack() as u32, &encode_memory_request()));
        assert!(result.is_err());
    }

    fn production_reply_process_table(conn: u32, writer: TaskHandle) {
        reply_process_table(
            &KernelKstatsHost::<crate::kernel::tests::TestPlatform> {
                marker: core::marker::PhantomData,
            },
            conn,
            writer,
        );
    }

    #[test]
    fn process_table_reply_encodes_rows_and_carries_a_data_token() {
        init_services();
        let client = TaskHandle::new(11, 1);
        let writer = TaskHandle::new(12, 1);
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("KSTATSD-PROCTABLE")
            .unwrap();
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("KSTATSD-PROCTABLE", client)
            .unwrap();
        let first = services()
            .task_manager
            .borrow_mut()
            .add_task(crate::task::Task::new("proc-a", 0x1000, 0))
            .unwrap();
        let second = services()
            .task_manager
            .borrow_mut()
            .add_task(crate::task::Task::new("proc-b", 0x2000, 0))
            .unwrap();
        let first_group = services().task_manager.borrow().get_group(first).unwrap();
        let second_group = services().task_manager.borrow().get_group(second).unwrap();

        production_reply_process_table(connection.pack() as u32, writer);

        let pending = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, client)
            .unwrap();
        let future = services()
            .future_registry
            .borrow_mut()
            .consume(pending)
            .unwrap();
        let received = future
            .into_any()
            .downcast::<IpcMessageFuture>()
            .ok()
            .unwrap();
        let reply = received.result().unwrap();
        assert_eq!(reply.conn(), connection.pack() as u32);

        let token = IpcDataHandle::from_packed(decode_data_token(reply.data()) as usize).unwrap();
        let mut blob = vec![0u8; MAX_PROCESS_TABLE_BYTES];
        let copied = services()
            .ipc_manager
            .borrow_mut()
            .read_data(client, token, &mut blob)
            .unwrap();
        blob.truncate(copied);
        assert_eq!(copied, process_table_bytes_for(decode_process_table_count(&blob).unwrap()));

        let count = decode_process_table_count(&blob).unwrap();
        let row_of = |wanted: &[u8]| {
            (0..count)
                .map(|index| decode_process_entry(&blob, index).unwrap())
                .find(|row| row.name == wanted)
        };
        let row_a = row_of(b"proc-a").expect("the first task has a row");
        assert_eq!(row_a.pid, first_group.value() as u32);
        assert_eq!(row_a.state, PROCESS_STATE_CREATED);
        assert_eq!(row_a.thread_count, 1);
        assert_eq!(
            row_a.mem_bytes,
            services().memory_manager.group_bytes(first_group) as u64
        );
        let row_b = row_of(b"proc-b").expect("the second task has a row");
        assert_eq!(row_b.pid, second_group.value() as u32);
        assert_eq!(row_b.state, PROCESS_STATE_CREATED);
        assert_eq!(row_b.thread_count, 1);
        assert_eq!(
            row_b.mem_bytes,
            services().memory_manager.group_bytes(second_group) as u64
        );
    }

    struct FakeKstatsHost;

    static FAKE_ACCEPT: KernelCell<Option<FutureHandle>> = KernelCell::new(None);
    static FAKE_REQUEST: KernelCell<Option<Message>> = KernelCell::new(None);
    static FAKE_ROWS: KernelCell<Vec<ProcessSnapshot>> = KernelCell::new(Vec::new());
    static FAKE_WRITE_OK: KernelCell<bool> = KernelCell::new(true);
    static FAKE_EVENTS: KernelCell<Vec<&'static str>> = KernelCell::new(Vec::new());
    static FAKE_SENDS: KernelCell<Vec<Message>> = KernelCell::new(Vec::new());
    static FAKE_WRITES: KernelCell<Vec<Vec<u8>>> = KernelCell::new(Vec::new());
    static FAKE_GROUPS: KernelCell<Vec<usize>> = KernelCell::new(Vec::new());
    static FAKE_HELD: KernelCell<Vec<bool>> = KernelCell::new(Vec::new());

    const BINDING: IpcBindingHandle = IpcBindingHandle::new(1, 0);
    const CONNECTION: IpcConnectionHandle = IpcConnectionHandle::new(4, 1);
    const TABLE_TOKEN: IpcDataHandle = IpcDataHandle::new(9, 1);

    impl KstatsHost for FakeKstatsHost {
        fn current_task(&self) -> TaskHandle {
            FAKE_EVENTS.borrow_mut().push("current-task");
            TaskHandle::new(20, 1)
        }

        fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError> {
            Ok(BINDING)
        }

        fn accept(&self, _binding: IpcBindingHandle, _task: TaskHandle) -> Option<FutureHandle> {
            FAKE_EVENTS.borrow_mut().push("accept");
            *FAKE_ACCEPT.borrow()
        }

        fn await_request(&self, _accepted: FutureHandle) -> Option<Message> {
            FAKE_EVENTS.borrow_mut().push("await-request");
            *FAKE_REQUEST.borrow()
        }

        fn pause(&self) {
            FAKE_EVENTS.borrow_mut().push("pause");
        }

        fn memory_stats(&self) -> MemoryStats {
            FAKE_EVENTS.borrow_mut().push("memory-stats");
            stats_fixture()
        }

        fn uptime_ms(&self) -> u64 {
            FAKE_EVENTS.borrow_mut().push("uptime");
            1234
        }

        fn process_rows(&self) -> Vec<ProcessSnapshot> {
            FAKE_EVENTS.borrow_mut().push("rows");
            FAKE_HELD.borrow_mut().push(PROCESS_TABLE_SECTION.is_held());
            FAKE_ROWS
                .borrow()
                .iter()
                .map(|row| ProcessSnapshot {
                    group: row.group,
                    state: row.state,
                    thread_count: row.thread_count,
                    name: row.name,
                    name_len: row.name_len,
                })
                .collect()
        }

        fn group_bytes(&self, group: GroupId) -> usize {
            FAKE_EVENTS.borrow_mut().push("group-bytes");
            FAKE_HELD.borrow_mut().push(PROCESS_TABLE_SECTION.is_held());
            FAKE_GROUPS.borrow_mut().push(group.value());
            group.value() * 1000
        }

        fn write_table(
            &self,
            _writer: TaskHandle,
            _connection: IpcConnectionHandle,
            blob: &[u8],
        ) -> Result<IpcDataHandle, DataError> {
            FAKE_EVENTS.borrow_mut().push("write-table");
            FAKE_HELD.borrow_mut().push(PROCESS_TABLE_SECTION.is_held());
            FAKE_WRITES.borrow_mut().push(blob.to_vec());
            if *FAKE_WRITE_OK.borrow() {
                Ok(TABLE_TOKEN)
            } else {
                Err(DataError::ConnectionNotFound)
            }
        }

        fn send(&self, _writer: TaskHandle, message: &Message) -> Result<(), IpcSendError> {
            FAKE_EVENTS.borrow_mut().push("send");
            FAKE_HELD.borrow_mut().push(PROCESS_TABLE_SECTION.is_held());
            FAKE_SENDS.borrow_mut().push(*message);
            Ok(())
        }
    }

    fn fake_turn(request: Option<Message>) {
        *FAKE_ACCEPT.borrow_mut() = Some(FutureHandle::new(7, 0));
        *FAKE_REQUEST.borrow_mut() = request;
        *FAKE_ROWS.borrow_mut() = Vec::new();
        *FAKE_WRITE_OK.borrow_mut() = true;
        FAKE_EVENTS.borrow_mut().clear();
        FAKE_SENDS.borrow_mut().clear();
        FAKE_WRITES.borrow_mut().clear();
        FAKE_GROUPS.borrow_mut().clear();
        FAKE_HELD.borrow_mut().clear();
    }

    fn fake_row(group: usize, state: TaskState, name: &[u8]) -> ProcessSnapshot {
        let mut buffer = [0u8; TASK_NAME_BYTES];
        buffer[..name.len()].copy_from_slice(name);
        ProcessSnapshot {
            group,
            state,
            thread_count: 1,
            name: buffer,
            name_len: name.len(),
        }
    }

    #[test]
    fn snapshot_turn_answers_once_with_the_encoded_snapshot_and_the_requests_conn() {
        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_memory_request(),
        )));
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Replied);
        let sends = FAKE_SENDS.borrow();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].conn(), CONNECTION.pack() as u32);
        assert_eq!(
            decode_memory_snapshot(sends[0].data()),
            Some(expected_snapshot())
        );
        assert_eq!(
            *FAKE_EVENTS.borrow(),
            vec![
                "current-task",
                "accept",
                "await-request",
                "memory-stats",
                "uptime",
                "send"
            ]
        );
    }

    #[test]
    fn unknown_op_turn_sends_nothing() {
        let mut request = encode_memory_request();
        request[0] = 99;
        fake_turn(Some(Message::new(CONNECTION.pack() as u32, &request)));
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Ignored);
        assert!(FAKE_SENDS.borrow().is_empty());
    }

    #[test]
    fn accept_none_turn_is_no_message_without_send() {
        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_memory_request(),
        )));
        *FAKE_ACCEPT.borrow_mut() = None;
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::NoMessage);
        assert!(FAKE_SENDS.borrow().is_empty());
        assert_eq!(
            *FAKE_EVENTS.borrow(),
            vec!["current-task", "accept"]
        );
    }

    #[test]
    fn dropped_request_turn_is_ignored() {
        fake_turn(None);
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Ignored);
        assert!(FAKE_SENDS.borrow().is_empty());
    }

    #[test]
    fn process_table_turn_reads_rows_then_group_bytes_then_writes_then_sends_the_token() {
        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_process_table_request(),
        )));
        *FAKE_ROWS.borrow_mut() = vec![
            fake_row(4, TaskState::Running, b"alpha"),
            fake_row(5, TaskState::Blocked, b"beta"),
        ];
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Replied);
        assert_eq!(*FAKE_GROUPS.borrow(), vec![4, 5]);
        assert_eq!(
            *FAKE_HELD.borrow(),
            vec![true, true, true, false, false],
            "rows and both group_bytes read under the section; write and send after it"
        );
        assert_eq!(
            *FAKE_EVENTS.borrow(),
            vec![
                "current-task",
                "accept",
                "await-request",
                "rows",
                "group-bytes",
                "group-bytes",
                "write-table",
                "send"
            ]
        );
        let mut expected_blob = vec![0u8; process_table_bytes_for(2)];
        encode_process_table(
            &[
                ProcessRecord {
                    pid: 4,
                    state: PROCESS_STATE_RUNNING,
                    thread_count: 1,
                    mem_bytes: 4000,
                    name: b"alpha",
                },
                ProcessRecord {
                    pid: 5,
                    state: PROCESS_STATE_BLOCKED,
                    thread_count: 1,
                    mem_bytes: 5000,
                    name: b"beta",
                },
            ],
            &mut expected_blob,
        )
        .unwrap();
        let writes = FAKE_WRITES.borrow();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0], expected_blob);
        let mut expected_payload = [0u8; MESSAGE_PAYLOAD_BYTES];
        encode_data_token(&mut expected_payload, TABLE_TOKEN.pack() as u32);
        let sends = FAKE_SENDS.borrow();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0].conn(), CONNECTION.pack() as u32);
        assert_eq!(sends[0].data(), &expected_payload);
    }

    #[test]
    fn failed_write_table_sends_nothing() {
        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_process_table_request(),
        )));
        *FAKE_ROWS.borrow_mut() = vec![fake_row(4, TaskState::Ready, b"alpha")];
        *FAKE_WRITE_OK.borrow_mut() = false;
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Ignored);
        assert_eq!(FAKE_WRITES.borrow().len(), 1);
        assert!(FAKE_SENDS.borrow().is_empty());
    }

    #[test]
    fn malformed_connection_word_walks_no_section_and_sends_nothing() {
        let malformed = (ERROR_BIT | 4) as u32;
        fake_turn(Some(Message::new(
            malformed,
            &encode_process_table_request(),
        )));
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Ignored);
        assert!(!FAKE_EVENTS.borrow().contains(&"rows"));
        assert!(FAKE_WRITES.borrow().is_empty());
        assert!(FAKE_SENDS.borrow().is_empty());
    }

    #[test]
    fn empty_process_table_is_encoded_and_sent() {
        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_process_table_request(),
        )));
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Replied);
        let writes = FAKE_WRITES.borrow();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].len(), PROCESS_TABLE_HEADER_BYTES);
        assert_eq!(decode_process_table_count(&writes[0]), Some(0));
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
    }

    #[test]
    fn oversized_process_table_is_ignored_without_write_or_send() {
        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_process_table_request(),
        )));
        *FAKE_ROWS.borrow_mut() = (0..=MAX_PROCESS_ENTRIES)
            .map(|index| fake_row(index + 1, TaskState::Ready, b"row"))
            .collect();
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Ignored);
        assert!(FAKE_WRITES.borrow().is_empty());
        assert!(FAKE_SENDS.borrow().is_empty());

        fake_turn(Some(Message::new(
            CONNECTION.pack() as u32,
            &encode_process_table_request(),
        )));
        *FAKE_ROWS.borrow_mut() = (0..MAX_PROCESS_ENTRIES)
            .map(|index| fake_row(index + 1, TaskState::Ready, b"row"))
            .collect();
        assert_eq!(serve_one(&FakeKstatsHost, BINDING), Served::Replied);
        let writes = FAKE_WRITES.borrow();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].len(), process_table_bytes_for(MAX_PROCESS_ENTRIES));
    }
}
