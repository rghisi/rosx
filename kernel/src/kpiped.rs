use crate::future::FutureOwner;
use crate::handle::{FutureHandle, IpcBindingHandle, IpcConnectionHandle, IpcDataHandle};
use crate::ipc::errors::{DataError, IpcBindingError, IpcSendError};
use crate::ipc::message_future::IpcMessageFuture;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::task::TaskHandle;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::min;
use system::ipc::{MESSAGE_PAYLOAD_BYTES, Message};
use system::pipe::{
    END_READER, END_WRITER, ERROR_BROKEN_PIPE, ERROR_BUSY, ERROR_MALFORMED, ERROR_NO_SUCH_PIPE,
    ERROR_TABLE_FULL, KPIPED_SERVICE_NAME, MAX_DATA_INLINE, MAX_PIPES, PipeId, PipeReply,
    PipeRequest, RING_BYTES, decode_request, encode_reply,
};

pub(crate) trait KpipedHost {
    fn current_task(&self) -> TaskHandle;
    fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError>;
    fn accept(&self, binding: IpcBindingHandle, task: TaskHandle) -> Option<FutureHandle>;
    fn await_request(&self, accepted: FutureHandle) -> Option<Message>;
    fn pause(&self);
    fn send(&self, writer: TaskHandle, message: &Message) -> Result<(), IpcSendError>;
    fn read_bulk(&self, reader: TaskHandle, token: IpcDataHandle, dst: &mut [u8])
        -> Result<usize, DataError>;
    fn write_bulk(
        &self,
        writer: TaskHandle,
        connection: IpcConnectionHandle,
        blob: &[u8],
    ) -> Result<IpcDataHandle, DataError>;
    fn release_bulk(&self, writer: TaskHandle, token: IpcDataHandle) -> Result<(), DataError>;
}

pub(crate) struct KernelKpipedHost;

impl KpipedHost for KernelKpipedHost {
    fn current_task(&self) -> TaskHandle {
        kernel().execution_state.current_task()
    }

    fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError> {
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service(KPIPED_SERVICE_NAME, None)
    }

    fn accept(&self, binding: IpcBindingHandle, task: TaskHandle) -> Option<FutureHandle> {
        services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, FutureOwner::Kernel, task)
    }

    fn await_request(&self, accepted: FutureHandle) -> Option<Message> {
        kernel()
            .wait::<IpcMessageFuture>(accepted)?
            .result()
            .ok()
    }

    fn pause(&self) {
        kernel().task_yield();
    }

    fn send(&self, writer: TaskHandle, message: &Message) -> Result<(), IpcSendError> {
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(writer, message)
    }

    fn read_bulk(
        &self,
        reader: TaskHandle,
        token: IpcDataHandle,
        dst: &mut [u8],
    ) -> Result<usize, DataError> {
        services()
            .ipc_manager
            .borrow_mut()
            .read_data(reader, token, dst)
    }

    fn write_bulk(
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

    fn release_bulk(&self, writer: TaskHandle, token: IpcDataHandle) -> Result<(), DataError> {
        services()
            .ipc_manager
            .borrow_mut()
            .release_data(writer, token)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Served {
    Replied,
    NoMessage,
    Ignored,
}

#[derive(Debug)]
pub(crate) enum Outgoing {
    Reply {
        conn: u32,
        payload: [u8; MESSAGE_PAYLOAD_BYTES],
    },
    BulkReply {
        conn: u32,
        bytes: Vec<u8>,
    },
}

impl Outgoing {
    fn conn(&self) -> u32 {
        match self {
            Outgoing::Reply { conn, .. } | Outgoing::BulkReply { conn, .. } => *conn,
        }
    }
}

#[derive(Debug)]
struct Ring {
    buf: Vec<u8>,
    head: usize,
    fill: usize,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Ring {
            buf: vec![0u8; capacity],
            head: 0,
            fill: 0,
        }
    }

    fn room(&self) -> usize {
        self.buf.len() - self.fill
    }

    fn push(&mut self, bytes: &[u8]) -> usize {
        let capacity = self.buf.len();
        let count = min(bytes.len(), self.room());
        let start = (self.head + self.fill) % capacity;
        let first = min(count, capacity - start);
        self.buf[start..start + first].copy_from_slice(&bytes[..first]);
        if count > first {
            self.buf[..count - first].copy_from_slice(&bytes[first..count]);
        }
        self.fill += count;
        count
    }

    fn take(&mut self, max: usize) -> Vec<u8> {
        let capacity = self.buf.len();
        let count = min(max, self.fill);
        let mut out = vec![0u8; count];
        let first = min(count, capacity - self.head);
        out[..first].copy_from_slice(&self.buf[self.head..self.head + first]);
        if count > first {
            out[first..count].copy_from_slice(&self.buf[..count - first]);
        }
        self.head = (self.head + count) % capacity;
        self.fill -= count;
        out
    }
}

#[derive(Debug)]
struct ParkedRead {
    conn: u32,
    max: u16,
}

#[derive(Debug)]
struct ParkedWrite {
    conn: u32,
    bytes: Vec<u8>,
}

#[derive(Debug)]
struct Slot {
    occupied: bool,
    generation: u16,
    ring: Option<Ring>,
    reader_conn: Option<u32>,
    writer_conn: Option<u32>,
    reader_open: bool,
    writer_open: bool,
    parked_read: Option<ParkedRead>,
    parked_write: Option<ParkedWrite>,
}

impl Slot {
    fn empty() -> Self {
        Slot {
            occupied: false,
            generation: 0,
            ring: None,
            reader_conn: None,
            writer_conn: None,
            reader_open: false,
            writer_open: false,
            parked_read: None,
            parked_write: None,
        }
    }

    fn fill(&self) -> usize {
        self.ring.as_ref().map_or(0, |ring| ring.fill)
    }

    fn room(&self) -> usize {
        self.ring.as_ref().map_or(0, |ring| ring.room())
    }

    fn push(&mut self, bytes: &[u8]) -> usize {
        self.ring.as_mut().map_or(0, |ring| ring.push(bytes))
    }

    fn take(&mut self, max: usize) -> Vec<u8> {
        self.ring.as_mut().map_or_else(Vec::new, |ring| ring.take(max))
    }
}

#[derive(Debug)]
pub(crate) struct PipeTable {
    slots: Vec<Slot>,
}

impl PipeTable {
    pub(crate) fn new() -> Self {
        PipeTable {
            slots: (0..MAX_PIPES).map(|_| Slot::empty()).collect(),
        }
    }

    pub(crate) fn apply(
        &mut self,
        conn: u32,
        request: PipeRequest<'_>,
        bulk: &[u8],
    ) -> Vec<Outgoing> {
        match request {
            PipeRequest::Create => self.create(conn),
            PipeRequest::Write { id, bytes } => self.write(conn, id, bytes),
            PipeRequest::WriteBulk { id, .. } => self.write(conn, id, bulk),
            PipeRequest::Read { id, max } => self.read(conn, id, max),
            PipeRequest::Close { id, end } => self.close(id, end),
        }
    }

    pub(crate) fn peer_died(&mut self, conn: u32) -> Vec<Outgoing> {
        let victims: Vec<(usize, bool, bool)> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| {
                slot.occupied
                    && (slot.reader_conn == Some(conn) || slot.writer_conn == Some(conn))
            })
            .map(|(index, slot)| {
                (
                    index,
                    slot.reader_conn == Some(conn),
                    slot.writer_conn == Some(conn),
                )
            })
            .collect();
        let mut outgoings = Vec::new();
        for (index, was_reader, was_writer) in victims {
            let slot = &mut self.slots[index];
            if was_reader {
                slot.reader_open = false;
                if let Some(parked) = slot.parked_write.take() {
                    outgoings.push(error_outgoing(parked.conn, ERROR_BROKEN_PIPE));
                }
            }
            if was_writer {
                slot.writer_open = false;
                if let Some(parked) = slot.parked_read.take() {
                    outgoings.extend(wake_parked_read(slot, parked));
                }
            }
            maybe_free(slot);
        }
        outgoings
    }

    fn create(&mut self, conn: u32) -> Vec<Outgoing> {
        let Some(index) = self.slots.iter().position(|slot| !slot.occupied) else {
            return vec![error_outgoing(conn, ERROR_TABLE_FULL)];
        };
        let slot = &mut self.slots[index];
        slot.occupied = true;
        slot.generation = next_generation(slot.generation);
        slot.ring = Some(Ring::new(RING_BYTES));
        slot.reader_conn = None;
        slot.writer_conn = None;
        slot.reader_open = true;
        slot.writer_open = true;
        slot.parked_read = None;
        slot.parked_write = None;
        let id = pipe_id(index as u8, slot.generation);
        vec![reply_outgoing(conn, &PipeReply::Created { id })]
    }

    fn write(&mut self, conn: u32, id: PipeId, bytes: &[u8]) -> Vec<Outgoing> {
        let Some(index) = self.lookup(id) else {
            return vec![error_outgoing(conn, ERROR_NO_SUCH_PIPE)];
        };
        let slot = &mut self.slots[index];
        if slot.parked_write.is_some() {
            return vec![error_outgoing(conn, ERROR_BUSY)];
        }
        slot.writer_conn = Some(conn);
        if !slot.reader_open {
            return vec![error_outgoing(conn, ERROR_BROKEN_PIPE)];
        }
        if slot.room() == 0 {
            slot.parked_write = Some(ParkedWrite {
                conn,
                bytes: bytes.to_vec(),
            });
            return Vec::new();
        }
        let count = slot.push(bytes);
        let mut outgoings = vec![wrote_outgoing(conn, count as u16)];
        if count > 0 {
            if let Some(parked) = slot.parked_read.take() {
                outgoings.push(data_outgoing(parked.conn, slot.take(parked.max as usize)));
            }
        }
        outgoings
    }

    fn read(&mut self, conn: u32, id: PipeId, max: u16) -> Vec<Outgoing> {
        let Some(index) = self.lookup(id) else {
            return vec![error_outgoing(conn, ERROR_NO_SUCH_PIPE)];
        };
        let slot = &mut self.slots[index];
        if slot.fill() == 0 && slot.writer_open && slot.parked_read.is_some() {
            return vec![error_outgoing(conn, ERROR_BUSY)];
        }
        slot.reader_conn = Some(conn);
        if slot.fill() > 0 {
            let bytes = slot.take(max as usize);
            let mut outgoings = vec![data_outgoing(conn, bytes)];
            if slot.room() > 0 {
                if let Some(parked) = slot.parked_write.take() {
                    let count = slot.push(&parked.bytes);
                    outgoings.push(wrote_outgoing(parked.conn, count as u16));
                }
            }
            return outgoings;
        }
        if slot.writer_open {
            slot.parked_read = Some(ParkedRead { conn, max });
            return Vec::new();
        }
        vec![reply_outgoing(conn, &PipeReply::Eof)]
    }

    fn close(&mut self, id: PipeId, end: u8) -> Vec<Outgoing> {
        let Some(index) = self.lookup(id) else {
            return Vec::new();
        };
        let mut outgoings = Vec::new();
        let slot = &mut self.slots[index];
        match end {
            END_WRITER => {
                if slot.writer_open {
                    slot.writer_open = false;
                    if let Some(parked) = slot.parked_read.take() {
                        outgoings.extend(wake_parked_read(slot, parked));
                    }
                }
            }
            END_READER => {
                if slot.reader_open {
                    slot.reader_open = false;
                    if let Some(parked) = slot.parked_write.take() {
                        outgoings.push(error_outgoing(parked.conn, ERROR_BROKEN_PIPE));
                    }
                }
            }
            _ => {}
        }
        maybe_free(slot);
        outgoings
    }

    fn lookup(&self, id: PipeId) -> Option<usize> {
        if !id.is_valid() {
            return None;
        }
        let slot = self.slots.get(id.slot() as usize)?;
        if slot.occupied && slot.generation == id.generation() {
            Some(id.slot() as usize)
        } else {
            None
        }
    }
}

fn maybe_free(slot: &mut Slot) {
    if !slot.reader_open && !slot.writer_open {
        let generation = slot.generation;
        *slot = Slot::empty();
        slot.generation = generation;
    }
}

fn wake_parked_read(slot: &mut Slot, parked: ParkedRead) -> Vec<Outgoing> {
    if slot.fill() > 0 {
        vec![data_outgoing(parked.conn, slot.take(parked.max as usize))]
    } else {
        vec![reply_outgoing(parked.conn, &PipeReply::Eof)]
    }
}

fn next_generation(generation: u16) -> u16 {
    match generation {
        0 | 0xFFFF => 1,
        value => value + 1,
    }
}

fn pipe_id(slot: u8, generation: u16) -> PipeId {
    PipeId::from_raw(slot as u32 | (generation as u32) << 8)
}

fn data_outgoing(conn: u32, bytes: Vec<u8>) -> Outgoing {
    if bytes.len() <= MAX_DATA_INLINE {
        Outgoing::Reply {
            conn,
            payload: reply_payload(&PipeReply::Data { bytes: &bytes }),
        }
    } else {
        Outgoing::BulkReply { conn, bytes }
    }
}

fn wrote_outgoing(conn: u32, count: u16) -> Outgoing {
    Outgoing::Reply {
        conn,
        payload: reply_payload(&PipeReply::Wrote { count }),
    }
}

fn error_outgoing(conn: u32, code: u8) -> Outgoing {
    Outgoing::Reply {
        conn,
        payload: reply_payload(&PipeReply::Error { code }),
    }
}

fn reply_outgoing(conn: u32, reply: &PipeReply<'_>) -> Outgoing {
    Outgoing::Reply {
        conn,
        payload: reply_payload(reply),
    }
}

fn reply_payload(reply: &PipeReply<'_>) -> [u8; MESSAGE_PAYLOAD_BYTES] {
    match encode_reply(reply) {
        Some(payload) => payload,
        None => [0u8; MESSAGE_PAYLOAD_BYTES],
    }
}

pub fn main() {
    let host = KernelKpipedHost;
    let Ok(binding) = host.bind() else {
        return;
    };
    let mut table = PipeTable::new();
    let mut bulks: BTreeMap<u32, IpcDataHandle> = BTreeMap::new();
    let mut scratch = vec![0u8; RING_BYTES];
    loop {
        if serve_one(&host, binding, &mut table, &mut bulks, &mut scratch) == Served::NoMessage {
            host.pause();
        }
    }
}

fn serve_one<H: KpipedHost>(
    host: &H,
    binding: IpcBindingHandle,
    table: &mut PipeTable,
    bulks: &mut BTreeMap<u32, IpcDataHandle>,
    scratch: &mut [u8],
) -> Served {
    let self_task = host.current_task();
    let Some(accepted) = host.accept(binding, self_task) else {
        return Served::NoMessage;
    };
    let Some(message) = host.await_request(accepted) else {
        return Served::Ignored;
    };
    let conn = message.conn();
    let Some(request) = decode_request(message.data()) else {
        return reply_all(host, bulks, self_task, table, vec![error_outgoing(conn, ERROR_MALFORMED)]);
    };
    let copied = match request {
        PipeRequest::WriteBulk { token, .. } => {
            let Some(handle) = IpcDataHandle::from_packed(token as usize) else {
                return reply_all(host, bulks, self_task, table, vec![error_outgoing(conn, ERROR_MALFORMED)]);
            };
            let Ok(copied) = host.read_bulk(self_task, handle, scratch) else {
                return reply_all(host, bulks, self_task, table, vec![error_outgoing(conn, ERROR_MALFORMED)]);
            };
            copied
        }
        _ => 0,
    };
    let outgoings = table.apply(conn, request, &scratch[..copied]);
    if outgoings.is_empty() {
        return Served::Ignored;
    }
    reply_all(host, bulks, self_task, table, outgoings)
}

fn reply_all<H: KpipedHost>(
    host: &H,
    bulks: &mut BTreeMap<u32, IpcDataHandle>,
    task: TaskHandle,
    table: &mut PipeTable,
    outgoings: Vec<Outgoing>,
) -> Served {
    let mut dead: Vec<u32> = Vec::new();
    for outgoing in outgoings {
        let target = outgoing.conn();
        if !deliver(host, bulks, task, outgoing) {
            dead.push(target);
        }
    }
    for target in dead {
        for outgoing in table.peer_died(target) {
            let _ = deliver(host, bulks, task, outgoing);
        }
    }
    Served::Replied
}

fn deliver<H: KpipedHost>(
    host: &H,
    bulks: &mut BTreeMap<u32, IpcDataHandle>,
    task: TaskHandle,
    outgoing: Outgoing,
) -> bool {
    match outgoing {
        Outgoing::Reply { conn, payload } => send_reply(host, task, conn, &payload),
        Outgoing::BulkReply { conn, bytes } => {
            if let Some(token) = bulks.remove(&conn) {
                let _ = host.release_bulk(task, token);
            }
            let Some(connection) = IpcConnectionHandle::from_packed(conn as usize) else {
                return false;
            };
            let token = match host.write_bulk(task, connection, &bytes) {
                Ok(token) => token,
                Err(DataError::ConnectionNotFound) => return false,
                Err(_) => {
                    return send_reply(
                        host,
                        task,
                        conn,
                        &reply_payload(&PipeReply::Error {
                            code: ERROR_BUSY,
                        }),
                    );
                }
            };
            let payload = reply_payload(&PipeReply::DataBulk {
                token: token.pack() as u32,
            });
            bulks.insert(conn, token);
            send_reply(host, task, conn, &payload)
        }
    }
}

fn send_reply<H: KpipedHost>(host: &H, task: TaskHandle, conn: u32, payload: &[u8; MESSAGE_PAYLOAD_BYTES]) -> bool {
    match host.send(task, &Message::new(conn, payload)) {
        Ok(()) | Err(IpcSendError::ConnectionCongested) => true,
        Err(IpcSendError::ConnectionNotFound) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handle::{IpcConnectionHandle, IpcDataHandle};
    use crate::kernel_cell::KernelCell;
    use crate::kernel_services::init as init_services;
    use system::pipe::{
        REPLY_DATA, decode_reply, encode_close_request, encode_create_request,
        encode_read_request, encode_write_bulk_request, encode_write_request,
    };

    const WRITER_HANDLE: IpcConnectionHandle = IpcConnectionHandle::new(4, 1);
    const READER_HANDLE: IpcConnectionHandle = IpcConnectionHandle::new(5, 1);
    const WRITER_HANDLE_LATER: IpcConnectionHandle = IpcConnectionHandle::new(6, 1);
    const READER_HANDLE_LATER: IpcConnectionHandle = IpcConnectionHandle::new(7, 1);
    const BINDING: IpcBindingHandle = IpcBindingHandle::new(1, 0);

    fn writer_conn() -> u32 {
        WRITER_HANDLE.pack() as u32
    }

    fn reader_conn() -> u32 {
        READER_HANDLE.pack() as u32
    }

    fn writer_conn_later() -> u32 {
        WRITER_HANDLE_LATER.pack() as u32
    }

    fn reader_conn_later() -> u32 {
        READER_HANDLE_LATER.pack() as u32
    }

    fn create(table: &mut PipeTable, conn: u32) -> PipeId {
        let outgoings = table.apply(conn, PipeRequest::Create, &[]);
        match outgoings.as_slice() {
            [Outgoing::Reply { payload, .. }] => match decode_reply(payload) {
                Some(PipeReply::Created { id }) => id,
                other => panic!("expected Created, got {other:?}"),
            },
            other => panic!("expected one outgoing, got {other:?}"),
        }
    }

    fn reply_of(outgoings: &[Outgoing]) -> Option<PipeReply<'_>> {
        match outgoings {
            [Outgoing::Reply { payload, .. }] => decode_reply(payload),
            _ => None,
        }
    }

    fn bytes_of(outgoings: &[Outgoing]) -> Option<&[u8]> {
        match outgoings {
            [Outgoing::BulkReply { bytes, .. }] => Some(bytes),
            _ => None,
        }
    }

    #[test]
    fn the_ring_wraps_and_keeps_write_order() {
        let mut ring = Ring::new(16);
        assert_eq!(ring.push(&[1, 2, 3, 4, 5]), 5);
        let first = ring.take(3);
        assert_eq!(first, vec![1, 2, 3]);
        assert_eq!(ring.push(&[6, 7, 8, 9, 10, 11, 12]), 7);
        let rest = ring.take(16);
        assert_eq!(rest, vec![4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(ring.fill, 0);
        assert_eq!(ring.room(), 16);
    }

    #[test]
    fn create_answers_created_with_a_fresh_valid_id() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        assert!(id.is_valid());
        assert_eq!(id.slot(), 0);
        assert_eq!(id.generation(), 1);
    }

    #[test]
    fn create_on_a_full_table_answers_table_full() {
        let mut table = PipeTable::new();
        for _ in 0..MAX_PIPES {
            create(&mut table, writer_conn());
        }
        let outgoings = table.apply(writer_conn(), PipeRequest::Create, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_TABLE_FULL
            })
        );
    }

    #[test]
    fn write_into_an_empty_ring_answers_wrote_with_the_count() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"hello",
            },
            &[],
        );
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Wrote { count: 5 })
        );
    }

    #[test]
    fn write_beyond_the_room_answers_wrote_with_the_fitting_count() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let filler = vec![b'f'; RING_BYTES - 10];
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::WriteBulk {
                id,
                token: 0,
            },
            &filler,
        );
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Wrote { count: (RING_BYTES - 10) as u16 }));
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"tail",
            },
            &[],
        );
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Wrote { count: 4 }));
    }

    #[test]
    fn write_into_a_full_ring_parks_and_a_later_read_wakes_it() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let filler = vec![b'f'; RING_BYTES];
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::WriteBulk { id, token: 0 },
            &filler,
        );
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Wrote { count: RING_BYTES as u16 })
        );
        let outgoings = table.apply(writer_conn(), PipeRequest::Write { id, bytes: b"x" }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(writer_conn(), PipeRequest::Write { id, bytes: b"y" }, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error { code: ERROR_BUSY })
        );
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 20 }, &[]);
        assert_eq!(outgoings.len(), 2);
        assert_eq!(
            reply_of(&outgoings[..1]),
            Some(PipeReply::Data { bytes: &vec![b'f'; 20] })
        );
        assert_eq!(outgoings[1].conn(), writer_conn());
        assert_eq!(reply_of(&outgoings[1..]), Some(PipeReply::Wrote { count: 1 }));
    }

    #[test]
    fn a_parked_write_wakes_with_what_fits_and_the_writer_loops_the_remainder() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let filler = vec![b'f'; RING_BYTES];
        let _ = table.apply(writer_conn(), PipeRequest::WriteBulk { id, token: 0 }, &filler);
        let parked = vec![b'p'; 30];
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::WriteBulk { id, token: 0 },
            &parked,
        );
        assert!(outgoings.is_empty());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 10 }, &[]);
        assert_eq!(outgoings.len(), 2);
        assert_eq!(
            reply_of(&outgoings[..1]),
            Some(PipeReply::Data { bytes: &vec![b'f'; 10] })
        );
        assert_eq!(outgoings[1].conn(), writer_conn());
        assert_eq!(reply_of(&outgoings[1..]), Some(PipeReply::Wrote { count: 10 }));
        let remainder = vec![b'p'; 20];
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::WriteBulk { id, token: 0 },
            &remainder,
        );
        assert!(outgoings.is_empty());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 20 }, &[]);
        assert_eq!(outgoings.len(), 2);
        assert_eq!(outgoings[1].conn(), writer_conn());
        assert_eq!(reply_of(&outgoings[1..]), Some(PipeReply::Wrote { count: 20 }));
    }

    #[test]
    fn read_answers_data_inline_up_to_the_limit() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let bytes = vec![b'a'; MAX_DATA_INLINE];
        let _ = table.apply(
            writer_conn(),
            PipeRequest::WriteBulk { id, token: 0 },
            &bytes,
        );
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 100 }, &[]);
        match outgoings.as_slice() {
            [Outgoing::Reply { payload, .. }] => {
                assert_eq!(payload[0], REPLY_DATA);
                assert_eq!(decode_reply(payload), Some(PipeReply::Data { bytes: &bytes }));
            }
            other => panic!("expected one inline reply, got {other:?}"),
        }
    }

    #[test]
    fn read_beyond_the_inline_limit_answers_a_bulk_reply() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let bytes = vec![b'b'; MAX_DATA_INLINE + 1];
        let _ = table.apply(
            writer_conn(),
            PipeRequest::WriteBulk { id, token: 0 },
            &bytes,
        );
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 100 }, &[]);
        assert_eq!(bytes_of(&outgoings), Some(bytes.as_slice()));
        assert_eq!(outgoings[0].conn(), reader_conn());
    }

    #[test]
    fn read_on_an_empty_ring_with_an_open_writer_parks_without_reply() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error { code: ERROR_BUSY })
        );
    }

    #[test]
    fn a_parked_read_is_woken_by_a_write_with_the_data() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"wake",
            },
            &[],
        );
        assert_eq!(outgoings.len(), 2);
        assert_eq!(outgoings[0].conn(), writer_conn());
        assert_eq!(reply_of(&outgoings[..1]), Some(PipeReply::Wrote { count: 4 }));
        assert_eq!(outgoings[1].conn(), reader_conn());
        assert_eq!(
            reply_of(&outgoings[1..]),
            Some(PipeReply::Data { bytes: b"wake" })
        );
    }

    #[test]
    fn read_after_writer_close_without_data_answers_eof() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let outgoings = table.apply(writer_conn(), PipeRequest::Close { id, end: END_WRITER }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Eof));
    }

    #[test]
    fn close_writer_wakes_a_parked_read_with_eof_when_the_ring_is_empty() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(writer_conn(), PipeRequest::Close { id, end: END_WRITER }, &[]);
        assert_eq!(outgoings.len(), 1);
        assert_eq!(outgoings[0].conn(), reader_conn());
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Eof));
    }

    #[test]
    fn close_reader_breaks_a_parked_write_and_later_writes() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let filler = vec![b'f'; RING_BYTES];
        let _ = table.apply(writer_conn(), PipeRequest::WriteBulk { id, token: 0 }, &filler);
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"parked",
            },
            &[],
        );
        assert!(outgoings.is_empty());
        let outgoings = table.apply(reader_conn(), PipeRequest::Close { id, end: END_READER }, &[]);
        assert_eq!(outgoings.len(), 1);
        assert_eq!(outgoings[0].conn(), writer_conn());
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"again",
            },
            &[],
        );
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
    }

    #[test]
    fn close_is_idempotent_and_an_unknown_end_is_a_no_op() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let outgoings = table.apply(writer_conn(), PipeRequest::Close { id, end: END_WRITER }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(writer_conn(), PipeRequest::Close { id, end: END_WRITER }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(writer_conn(), PipeRequest::Close { id, end: 9 }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(reader_conn(), PipeRequest::Close { id, end: END_READER }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.apply(writer_conn(), PipeRequest::Write { id, bytes: b"x" }, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_NO_SUCH_PIPE
            })
        );
    }

    #[test]
    fn a_recycled_slot_rejects_the_stale_generation() {
        let mut table = PipeTable::new();
        let stale = create(&mut table, writer_conn());
        let _ = table.apply(reader_conn(), PipeRequest::Close { id: stale, end: END_READER }, &[]);
        let _ = table.apply(writer_conn(), PipeRequest::Close { id: stale, end: END_WRITER }, &[]);
        let fresh = create(&mut table, writer_conn());
        assert_eq!(fresh.slot(), stale.slot());
        assert_ne!(fresh.generation(), stale.generation());
        let outgoings = table.apply(writer_conn(), PipeRequest::Write { id: stale, bytes: b"x" }, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_NO_SUCH_PIPE
            })
        );
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id: fresh,
                bytes: b"x",
            },
            &[],
        );
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Wrote { count: 1 }));
    }

    #[test]
    fn peer_died_closes_the_reader_end_and_breaks_its_parked_write() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let _ = table.apply(writer_conn(), PipeRequest::Write { id, bytes: b"hi" }, &[]);
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Data { bytes: b"hi" }));
        let filler = vec![b'f'; RING_BYTES];
        let _ = table.apply(writer_conn(), PipeRequest::WriteBulk { id, token: 0 }, &filler);
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"parked",
            },
            &[],
        );
        assert!(outgoings.is_empty());
        let outgoings = table.peer_died(reader_conn());
        assert_eq!(outgoings.len(), 1);
        assert_eq!(outgoings[0].conn(), writer_conn());
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"x",
            },
            &[],
        );
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
    }

    #[test]
    fn peer_died_closes_the_writer_end_and_wakes_the_parked_read_with_eof() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let _ = table.apply(writer_conn(), PipeRequest::Write { id, bytes: b"hi" }, &[]);
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Data { bytes: b"hi" })
        );
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert!(outgoings.is_empty());
        let outgoings = table.peer_died(writer_conn());
        assert_eq!(outgoings.len(), 1);
        assert_eq!(outgoings[0].conn(), reader_conn());
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Eof));
    }

    #[test]
    fn peer_died_closes_the_writer_end_when_the_parked_write_used_a_later_connection() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let filler = vec![b'f'; RING_BYTES];
        let _ = table.apply(writer_conn(), PipeRequest::WriteBulk { id, token: 0 }, &filler);
        let outgoings = table.apply(
            writer_conn_later(),
            PipeRequest::Write {
                id,
                bytes: b"parked",
            },
            &[],
        );
        assert!(outgoings.is_empty());
        let _ = table.peer_died(writer_conn_later());
        let outgoings = table.apply(
            reader_conn(),
            PipeRequest::Read {
                id,
                max: RING_BYTES as u16,
            },
            &[],
        );
        match outgoings.as_slice() {
            [
                Outgoing::BulkReply {
                    conn: first,
                    bytes,
                },
                Outgoing::Reply {
                    conn: second,
                    payload: second_payload,
                },
            ] => {
                assert_eq!(*first, reader_conn());
                assert_eq!(bytes.len(), RING_BYTES);
                assert_eq!(*second, writer_conn_later());
                assert!(matches!(
                    decode_reply(second_payload),
                    Some(PipeReply::Wrote { count: 6 })
                ));
            }
            other => panic!(
                "expected the drained ring then the woke write, got {} outgoings",
                other.len()
            ),
        }
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Data { bytes: b"parked" })
        );
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Eof));
    }

    #[test]
    fn peer_died_closes_the_reader_end_when_the_parked_read_used_a_later_connection() {
        let mut table = PipeTable::new();
        let id = create(&mut table, writer_conn());
        let _ = table.apply(writer_conn(), PipeRequest::Write { id, bytes: b"hi" }, &[]);
        let outgoings = table.apply(reader_conn(), PipeRequest::Read { id, max: 64 }, &[]);
        assert_eq!(reply_of(&outgoings), Some(PipeReply::Data { bytes: b"hi" }));
        let outgoings = table.apply(reader_conn_later(), PipeRequest::Read { id, max: 64 }, &[]);
        assert!(outgoings.is_empty());
        let _ = table.peer_died(reader_conn_later());
        let outgoings = table.apply(
            writer_conn(),
            PipeRequest::Write {
                id,
                bytes: b"ho",
            },
            &[],
        );
        assert_eq!(
            reply_of(&outgoings),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
    }

    struct FakeKpipedHost;

    static FAKE_ACCEPT: KernelCell<Option<FutureHandle>> = KernelCell::new(None);
    static FAKE_REQUEST: KernelCell<Option<Message>> = KernelCell::new(None);
    static FAKE_SEND_FAIL_CONN: KernelCell<Option<u32>> = KernelCell::new(None);
    static FAKE_SENDS: KernelCell<Vec<Message>> = KernelCell::new(Vec::new());
    static FAKE_BULK_PAYLOAD: KernelCell<Vec<u8>> = KernelCell::new(Vec::new());
    static FAKE_BULK_WRITES: KernelCell<Vec<Vec<u8>>> = KernelCell::new(Vec::new());
    static FAKE_BULK_RELEASED: KernelCell<Vec<usize>> = KernelCell::new(Vec::new());
    static FAKE_NEXT_TOKEN: KernelCell<usize> = KernelCell::new(9);
    static FAKE_READ_BULK_FAIL: KernelCell<bool> = KernelCell::new(false);
    static FAKE_READ_BULK_DST_LENS: KernelCell<Vec<usize>> = KernelCell::new(Vec::new());
    static FAKE_WRITE_BULK_FAIL: KernelCell<Option<DataError>> = KernelCell::new(None);

    impl KpipedHost for FakeKpipedHost {
        fn current_task(&self) -> TaskHandle {
            TaskHandle::new(20, 1)
        }

        fn bind(&self) -> Result<IpcBindingHandle, IpcBindingError> {
            Ok(BINDING)
        }

        fn accept(&self, _binding: IpcBindingHandle, _task: TaskHandle) -> Option<FutureHandle> {
            *FAKE_ACCEPT.borrow()
        }

        fn await_request(&self, _accepted: FutureHandle) -> Option<Message> {
            *FAKE_REQUEST.borrow()
        }

        fn pause(&self) {}

        fn send(&self, _writer: TaskHandle, message: &Message) -> Result<(), IpcSendError> {
            if *FAKE_SEND_FAIL_CONN.borrow() == Some(message.conn()) {
                return Err(IpcSendError::ConnectionNotFound);
            }
            FAKE_SENDS.borrow_mut().push(*message);
            Ok(())
        }

        fn read_bulk(
            &self,
            _reader: TaskHandle,
            _token: IpcDataHandle,
            dst: &mut [u8],
        ) -> Result<usize, DataError> {
            FAKE_READ_BULK_DST_LENS.borrow_mut().push(dst.len());
            if *FAKE_READ_BULK_FAIL.borrow() {
                return Err(DataError::NotFound);
            }
            let payload = FAKE_BULK_PAYLOAD.borrow();
            let count = min(dst.len(), payload.len());
            dst[..count].copy_from_slice(&payload[..count]);
            Ok(count)
        }

        fn write_bulk(
            &self,
            _writer: TaskHandle,
            _connection: IpcConnectionHandle,
            blob: &[u8],
        ) -> Result<IpcDataHandle, DataError> {
            if let Some(error) = *FAKE_WRITE_BULK_FAIL.borrow() {
                return Err(error);
            }
            FAKE_BULK_WRITES.borrow_mut().push(blob.to_vec());
            let index = *FAKE_NEXT_TOKEN.borrow();
            *FAKE_NEXT_TOKEN.borrow_mut() = index + 1;
            Ok(IpcDataHandle::from_packed(index).unwrap())
        }

        fn release_bulk(&self, _writer: TaskHandle, token: IpcDataHandle) -> Result<(), DataError> {
            FAKE_BULK_RELEASED.borrow_mut().push(token.pack());
            Ok(())
        }
    }

    fn fake_turn(request: Option<Message>) {
        *FAKE_ACCEPT.borrow_mut() = Some(FutureHandle::new(7, 0));
        *FAKE_REQUEST.borrow_mut() = request;
        FAKE_SENDS.borrow_mut().clear();
        FAKE_BULK_WRITES.borrow_mut().clear();
        FAKE_BULK_RELEASED.borrow_mut().clear();
        *FAKE_NEXT_TOKEN.borrow_mut() = 9;
        *FAKE_READ_BULK_FAIL.borrow_mut() = false;
        FAKE_READ_BULK_DST_LENS.borrow_mut().clear();
        *FAKE_WRITE_BULK_FAIL.borrow_mut() = None;
    }

    fn fake_serve(
        table: &mut PipeTable,
        bulks: &mut BTreeMap<u32, IpcDataHandle>,
        request: Option<Message>,
    ) -> Served {
        fake_turn(request);
        let mut scratch = vec![0u8; RING_BYTES];
        serve_one(&FakeKpipedHost, BINDING, table, bulks, &mut scratch)
    }

    #[test]
    fn a_create_turn_answers_created_on_the_requests_conn() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &encode_create_request())),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        let reply = FAKE_SENDS.borrow()[0];
        assert_eq!(reply.conn(), writer_conn());
        match decode_reply(reply.data()) {
            Some(PipeReply::Created { id }) => assert!(id.is_valid()),
            other => panic!("expected Created, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_op_turn_answers_malformed_on_the_requests_conn() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let mut request = encode_create_request();
        request[0] = 99;
        let served = fake_serve(&mut table, &mut bulks, Some(Message::new(writer_conn(), &request)));
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(FAKE_SENDS.borrow()[0].conn(), writer_conn());
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Error {
                code: ERROR_MALFORMED
            })
        );
    }

    #[test]
    fn a_write_bulk_with_an_unpacked_token_answers_malformed() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(
                writer_conn(),
                &encode_write_bulk_request(id, 0x8000_0000),
            )),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Error {
                code: ERROR_MALFORMED
            })
        );
    }

    #[test]
    fn a_failed_bulk_read_answers_malformed_instead_of_silently_dropping_the_write() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        let request = encode_write_bulk_request(id, 0x1234);
        fake_turn(Some(Message::new(writer_conn(), &request)));
        *FAKE_READ_BULK_FAIL.borrow_mut() = true;
        let mut scratch = vec![0u8; RING_BYTES];
        let served = serve_one(&FakeKpipedHost, BINDING, &mut table, &mut bulks, &mut scratch);
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(FAKE_SENDS.borrow()[0].conn(), writer_conn());
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Error {
                code: ERROR_MALFORMED
            })
        );
    }

    #[test]
    fn a_failed_bulk_reply_answers_busy_and_keeps_the_live_reader() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        *FAKE_BULK_PAYLOAD.borrow_mut() = vec![b'k'; 100];
        let write_request = encode_write_bulk_request(id, 0x1234);
        let _ = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &write_request)),
        );
        let read_request = encode_read_request(id, 100);
        fake_turn(Some(Message::new(reader_conn(), &read_request)));
        *FAKE_WRITE_BULK_FAIL.borrow_mut() = Some(DataError::BudgetExceeded);
        let mut scratch = vec![0u8; RING_BYTES];
        let served = serve_one(&FakeKpipedHost, BINDING, &mut table, &mut bulks, &mut scratch);
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(FAKE_SENDS.borrow()[0].conn(), reader_conn());
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Error {
                code: ERROR_BUSY
            })
        );
    }

    #[test]
    fn a_gone_connection_on_a_bulk_reply_evicts_the_peer_without_erroring_the_live_end() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        *FAKE_BULK_PAYLOAD.borrow_mut() = vec![b'k'; 100];
        let write_request = encode_write_bulk_request(id, 0x1234);
        let _ = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &write_request)),
        );
        let read_request = encode_read_request(id, 100);
        fake_turn(Some(Message::new(reader_conn(), &read_request)));
        *FAKE_WRITE_BULK_FAIL.borrow_mut() = Some(DataError::ConnectionNotFound);
        let mut scratch = vec![0u8; RING_BYTES];
        let served = serve_one(&FakeKpipedHost, BINDING, &mut table, &mut bulks, &mut scratch);
        assert_eq!(served, Served::Replied);
        assert!(FAKE_SENDS.borrow().is_empty());
        let write_request = encode_write_request(id, b"x").unwrap();
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &write_request)),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(FAKE_SENDS.borrow()[0].conn(), writer_conn());
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
    }

    #[test]
    fn the_bulk_read_buffer_is_one_ring() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        *FAKE_BULK_PAYLOAD.borrow_mut() = vec![b'k'; 100];
        let request = encode_write_bulk_request(id, 0x1234);
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &request)),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(*FAKE_READ_BULK_DST_LENS.borrow(), vec![RING_BYTES]);
    }

    #[test]
    fn a_bulk_object_larger_than_the_ring_answers_wrote_within_the_ring() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        *FAKE_BULK_PAYLOAD.borrow_mut() = vec![b'k'; RING_BYTES + 100];
        let request = encode_write_bulk_request(id, 0x1234);
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &request)),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(FAKE_SENDS.borrow()[0].conn(), writer_conn());
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Wrote {
                count: RING_BYTES as u16
            })
        );
    }

    #[test]
    fn a_write_bulk_turn_reads_the_object_then_answers_wrote() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        *FAKE_BULK_PAYLOAD.borrow_mut() = vec![b'k'; 100];
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(
                writer_conn(),
                &encode_write_bulk_request(id, 0x1234),
            )),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Wrote { count: 100 })
        );
    }

    #[test]
    fn a_bulk_reply_writes_the_object_sends_the_token_and_releases_the_previous_one() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        *FAKE_BULK_PAYLOAD.borrow_mut() = vec![b'k'; 100];
        let _ = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(
                writer_conn(),
                &encode_write_bulk_request(id, 0x1234),
            )),
        );
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(reader_conn(), &encode_read_request(id, 100))),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_BULK_WRITES.borrow().len(), 1);
        assert_eq!(FAKE_BULK_WRITES.borrow()[0], vec![b'k'; 100]);
        assert_eq!(FAKE_SENDS.borrow().len(), 1);
        match decode_reply(FAKE_SENDS.borrow()[0].data()) {
            Some(PipeReply::DataBulk { token }) => assert_eq!(token, 9),
            other => panic!("expected DataBulk, got {other:?}"),
        }
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(
                writer_conn(),
                &encode_write_bulk_request(id, 0x1234),
            )),
        );
        assert_eq!(served, Served::Replied);
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(reader_conn(), &encode_read_request(id, 100))),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(FAKE_BULK_RELEASED.borrow().as_slice(), &[9]);
    }

    #[test]
    fn a_failed_send_closes_the_dead_end_and_frees_the_slot() {
        let mut table = PipeTable::new();
        let mut bulks = BTreeMap::new();
        let id = create(&mut table, writer_conn());
        let _ = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(
                writer_conn(),
                &encode_write_request(id, b"x").unwrap(),
            )),
        );
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(reader_conn(), &encode_read_request(id, 64))),
        );
        assert_eq!(served, Served::Replied);
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(reader_conn(), &encode_read_request(id, 64))),
        );
        assert_eq!(served, Served::Ignored);
        *FAKE_SEND_FAIL_CONN.borrow_mut() = Some(reader_conn());
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &encode_close_request(id, END_WRITER))),
        );
        assert_eq!(served, Served::Replied);
        assert!(FAKE_SENDS.borrow().is_empty());
        *FAKE_SEND_FAIL_CONN.borrow_mut() = None;
        let served = fake_serve(
            &mut table,
            &mut bulks,
            Some(Message::new(writer_conn(), &encode_write_request(id, b"x").unwrap())),
        );
        assert_eq!(served, Served::Replied);
        assert_eq!(
            decode_reply(FAKE_SENDS.borrow()[0].data()),
            Some(PipeReply::Error {
                code: ERROR_NO_SUCH_PIPE
            })
        );
    }

    fn serve_turn(binding: IpcBindingHandle, server: TaskHandle) -> Message {
        let accepted = services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, FutureOwner::Kernel, server)
            .unwrap();
        let future = services()
            .future_registry
            .borrow_mut()
            .consume(accepted)
            .unwrap();
        let received = future.into_any().downcast::<IpcMessageFuture>().ok().unwrap();
        received.result().unwrap()
    }

    fn client_reply(connection: IpcConnectionHandle, client: TaskHandle) -> Message {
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
        let received = future.into_any().downcast::<IpcMessageFuture>().ok().unwrap();
        received.result().unwrap()
    }

    #[test]
    fn a_full_pipeline_turnaround_runs_through_the_real_ipc_manager() {
        init_services();
        let client = TaskHandle::new(31, 1);
        let server = TaskHandle::new(32, 1);
        let binding = services()
            .ipc_manager
            .borrow_mut()
            .bind_service(KPIPED_SERVICE_NAME, None)
            .unwrap();
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect(KPIPED_SERVICE_NAME, client)
            .unwrap();
        let conn_word = connection.pack() as u32;
        let mut table = PipeTable::new();

        services()
            .ipc_manager
            .borrow_mut()
            .send_message(client, &Message::new(conn_word, &encode_create_request()))
            .unwrap();
        let request = serve_turn(binding, server);
        let outgoings = table.apply(request.conn(), PipeRequest::Create, &[]);
        let Outgoing::Reply { payload, .. } = &outgoings[0] else {
            panic!("expected a reply");
        };
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(server, &Message::new(request.conn(), payload))
            .unwrap();
        let reply = client_reply(connection, client);
        let id = match decode_reply(reply.data()) {
            Some(PipeReply::Created { id }) => id,
            other => panic!("expected Created, got {other:?}"),
        };

        let write = encode_write_request(id, b"hello").unwrap();
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(client, &Message::new(conn_word, &write))
            .unwrap();
        let request = serve_turn(binding, server);
        let outgoings = table.apply(request.conn(), decode_request(request.data()).unwrap(), &[]);
        let Outgoing::Reply { payload, .. } = &outgoings[0] else {
            panic!("expected a reply");
        };
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(server, &Message::new(request.conn(), payload))
            .unwrap();
        let reply = client_reply(connection, client);
        assert_eq!(decode_reply(reply.data()), Some(PipeReply::Wrote { count: 5 }));

        let read = encode_read_request(id, 64);
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(client, &Message::new(conn_word, &read))
            .unwrap();
        let request = serve_turn(binding, server);
        let outgoings = table.apply(request.conn(), decode_request(request.data()).unwrap(), &[]);
        let Outgoing::Reply { payload, .. } = &outgoings[0] else {
            panic!("expected a reply");
        };
        services()
            .ipc_manager
            .borrow_mut()
            .send_message(server, &Message::new(request.conn(), payload))
            .unwrap();
        let reply = client_reply(connection, client);
        assert_eq!(
            decode_reply(reply.data()),
            Some(PipeReply::Data { bytes: b"hello" })
        );
    }
}
