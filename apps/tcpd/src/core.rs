use alloc::vec;
use alloc::vec::Vec;
use net_protocol::tcp::{self, Flags, SegmentSpec};
use usrlib::random::Pcg32;

use crate::buffer::BUFFER_BYTES;
use crate::connection::{
    CloseReason, Connection, EPHEMERAL_BASE, EPHEMERAL_SPAN, IDLE_REAP_MS, INITIAL_RTO_MS,
    LISTENER_LEASE_MS, MAX_BACKLOG, MAX_CONNECTIONS, MAX_LISTENERS, MAX_RETRANSMITS, MAX_RTO_MS,
    MSS, State, TIME_WAIT_MS,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ConnId(u32);

const CONN_SLOT_BITS: u32 = MAX_CONNECTIONS.ilog2();
const CONN_GENERATION_MASK: u32 = (1 << (31 - CONN_SLOT_BITS)) - 1;

impl ConnId {
    fn from_parts(generation: u32, slot: usize) -> ConnId {
        ConnId(((generation & CONN_GENERATION_MASK) << CONN_SLOT_BITS) | slot as u32)
    }

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn from_bits(bits: u32) -> ConnId {
        ConnId(bits)
    }

    fn slot(self) -> usize {
        (self.0 & ((1 << CONN_SLOT_BITS) - 1)) as usize
    }

    fn generation(self) -> u32 {
        self.0 >> CONN_SLOT_BITS
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ListenerId(u32);

const LISTENER_GENERATION_MASK: u32 = 0x1FFF_FFFF;

impl ListenerId {
    fn from_parts(generation: u32, slot: usize) -> ListenerId {
        ListenerId(((generation & LISTENER_GENERATION_MASK) << 2) | slot as u32)
    }

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn from_bits(bits: u32) -> ListenerId {
        ListenerId(bits)
    }

    fn slot(self) -> usize {
        (self.0 & (MAX_LISTENERS as u32 - 1)) as usize
    }

    fn generation(self) -> u32 {
        self.0 >> 2
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ListenError {
    NotConfigured,
    PortInUse,
    TooManyListeners,
}

struct Listener {
    port: u16,
    owner: u32,
    expires_at: u64,
    queue: Vec<ConnId>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ConnectError {
    NotConfigured,
    TooManyConnections,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recv {
    Data(Vec<u8>),
    Empty,
    Eof,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Notice {
    Connected(ConnId),
    Readable(ConnId),
    Writable(ConnId),
    Closed { id: ConnId, reason: CloseReason },
    Enqueued { listener: ListenerId, id: ConnId },
}

pub struct Core {
    slots: Vec<Option<Connection>>,
    generations: Vec<u32>,
    listeners: [Option<Listener>; MAX_LISTENERS],
    listener_generations: [u32; MAX_LISTENERS],
    local: Option<[u8; 4]>,
    rng: Pcg32,
    port_cursor: Option<u16>,
    next_share_ticket: u32,
    output: Vec<([u8; 4], Vec<u8>)>,
}

fn held_origin(connection: &Connection) -> Option<u32> {
    matches!(connection.state, State::Established | State::CloseWait)
        .then_some(connection.listener_origin)
        .flatten()
}

impl Core {
    pub fn new(rng: Pcg32) -> Core {
        Core {
            slots: (0..MAX_CONNECTIONS).map(|_| None).collect(),
            generations: vec![1; MAX_CONNECTIONS],
            listeners: core::array::from_fn(|_| None),
            listener_generations: [1; MAX_LISTENERS],
            local: None,
            rng,
            port_cursor: None,
            next_share_ticket: 0,
            output: Vec::new(),
        }
    }

    pub fn listen(&mut self, owner: u32, port: u16, now_ms: u64) -> Result<ListenerId, ListenError> {
        if self.local.is_none() {
            return Err(ListenError::NotConfigured);
        }
        for slot in 0..MAX_LISTENERS {
            if let Some(listener) = self.listeners[slot].as_ref() {
                if listener.port == port && listener.owner == owner {
                    let id = ListenerId::from_parts(self.listener_generations[slot], slot);
                    let entry = self.listeners[slot].as_mut().expect("listed");
                    entry.expires_at = now_ms + LISTENER_LEASE_MS;
                    return Ok(id);
                }
            }
        }
        if self.port_in_use(port) {
            return Err(ListenError::PortInUse);
        }
        let Some(slot) = self.free_listener_slot() else {
            return Err(ListenError::TooManyListeners);
        };
        let generation = self.listener_generations[slot];
        self.listeners[slot] = Some(Listener {
            port,
            owner,
            expires_at: now_ms + LISTENER_LEASE_MS,
            queue: Vec::new(),
        });
        Ok(ListenerId::from_parts(generation, slot))
    }

    pub fn accept(&mut self, listener: ListenerId, now_ms: u64) -> Option<ConnId> {
        let slot = self.resolve_listener(listener)?;
        self.listeners[slot]
            .as_mut()
            .expect("resolved")
            .expires_at = now_ms + LISTENER_LEASE_MS;
        loop {
            let id = {
                let entry = self.listeners[slot].as_mut().expect("resolved");
                match entry.queue.first().copied() {
                    Some(id) => {
                        entry.queue.remove(0);
                        id
                    }
                    None => return None,
                }
            };
            if let Some((_, connection)) = self.resolve(id) {
                connection.listener_origin = Some(listener.bits());
                return Some(id);
            }
        }
    }

    pub fn close_listener(&mut self, listener: ListenerId) -> bool {
        let Some(slot) = self.resolve_listener(listener) else {
            return false;
        };
        let (port, queue) = {
            let entry = self.listeners[slot].as_mut().expect("resolved");
            (entry.port, core::mem::take(&mut entry.queue))
        };
        self.listeners[slot] = None;
        self.listener_generations[slot] += 1;
        for id in queue {
            if let Some((connection_slot, _)) = self.resolve(id) {
                let _ = self.reset_slot(connection_slot);
            }
        }
        for connection_slot in 0..MAX_CONNECTIONS {
            let pending = self.slots[connection_slot].as_ref().is_some_and(|connection| {
                connection.state == State::SynReceived && connection.source_port == port
            });
            if pending {
                let _ = self.reset_slot(connection_slot);
            }
        }
        true
    }

    pub fn set_local(&mut self, local: Option<[u8; 4]>, now_ms: u64) -> Vec<Notice> {
        if self.local == local {
            return Vec::new();
        }
        self.local = local;
        let origins: Vec<u32> = self
            .slots
            .iter()
            .flatten()
            .filter_map(held_origin)
            .collect();
        for origin in origins {
            self.renew_origin_lease(origin, now_ms);
        }
        let mut notices = Vec::new();
        for slot in 0..MAX_CONNECTIONS {
            if self.slots[slot].is_some() {
                notices.push(self.abort_slot(slot, CloseReason::Reset));
            }
        }
        notices
    }

    pub fn connect(
        &mut self,
        owner: u32,
        remote: [u8; 4],
        destination_port: u16,
        now_ms: u64,
    ) -> Result<ConnId, ConnectError> {
        if self.local.is_none() {
            return Err(ConnectError::NotConfigured);
        }
        let Some(slot) = self.free_slot().or_else(|| self.evict_time_wait()) else {
            return Err(ConnectError::TooManyConnections);
        };
        let source_port = self.next_port();
        let isn = self.rng.next_u32();
        let generation = self.generations[slot];
        self.slots[slot] = Some(Connection::new(
            owner,
            source_port,
            remote,
            destination_port,
            isn,
            now_ms,
        ));
        let (destination, spec) = {
            let connection = self.slots[slot].as_ref().expect("just inserted");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: isn,
                acknowledgement: 0,
                flags: Flags::SYN,
                window: BUFFER_BYTES as u16,
                mss: Some(MSS),
                payload: &[],
            };
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
        Ok(ConnId::from_parts(generation, slot))
    }

    pub fn on_segment(&mut self, source: [u8; 4], bytes: &[u8], now_ms: u64) -> Vec<Notice> {
        let Some(local) = self.local else {
            return Vec::new();
        };
        let Ok(segment) = tcp::decode(source, local, bytes) else {
            return Vec::new();
        };
        let Some(slot) = self.find_slot(segment.destination_port, source, segment.source_port)
        else {
            if segment.flags.contains(Flags::RST) {
                return Vec::new();
            }
            if !self.answer_listen(source, &segment, now_ms) {
                self.answer_unknown(source, &segment);
            }
            return Vec::new();
        };
        if segment.flags.contains(Flags::SYN)
            && !segment.flags.contains(Flags::ACK)
            && self.state_of(slot) == State::TimeWait
            && self.find_listener(segment.destination_port).is_some()
            && tcp::seq_lt(self.rcv_nxt(slot), segment.sequence)
        {
            self.drop_queued(slot, self.generations[slot]);
            self.slots[slot] = None;
            self.generations[slot] += 1;
            if !self.answer_listen(source, &segment, now_ms) {
                self.answer_unknown(source, &segment);
            }
            return Vec::new();
        }
        self.handle_known(slot, &segment, now_ms)
    }

    pub fn on_unreachable(&mut self, destination: [u8; 4], now_ms: u64) -> Vec<Notice> {
        let held: Vec<u32> = self
            .slots
            .iter()
            .flatten()
            .filter(|connection| connection.destination == destination)
            .filter_map(held_origin)
            .collect();
        for origin in held {
            self.renew_origin_lease(origin, now_ms);
        }
        let mut notices = Vec::new();
        for slot in 0..MAX_CONNECTIONS {
            if let Some(connection) = &self.slots[slot] {
                if connection.destination == destination {
                    notices.push(self.abort_slot(slot, CloseReason::Unreachable));
                }
            }
        }
        notices
    }

    pub fn send(&mut self, id: ConnId, data: &[u8], now_ms: u64) -> Option<usize> {
        let Some((_slot, connection)) = self.resolve(id) else {
            return None;
        };
        connection.last_client_ms = now_ms;
        let accepted = connection.send_buf.push(data);
        self.pump(now_ms);
        Some(accepted)
    }

    pub fn recv(&mut self, id: ConnId, max: usize) -> Option<Recv> {
        let Some((_slot, connection)) = self.resolve(id) else {
            return None;
        };
        if !connection.recv_buf.is_empty() {
            let mut out = vec![0u8; max];
            let taken = connection.recv_buf.pop(&mut out);
            out.truncate(taken);
            return Some(Recv::Data(out));
        }
        if connection.recv_eof {
            return Some(Recv::Eof);
        }
        Some(Recv::Empty)
    }

    pub fn close(&mut self, id: ConnId, now_ms: u64) -> bool {
        let Some((_slot, connection)) = self.resolve(id) else {
            return false;
        };
        let origin = connection.listener_origin;
        connection.fin_queued = true;
        connection.detached = true;
        if let Some(origin) = origin {
            self.renew_origin_lease(origin, now_ms);
        }
        self.pump(now_ms);
        true
    }

    pub fn abort(&mut self, id: ConnId, now_ms: u64) -> Option<Notice> {
        let Some((slot, connection)) = self.resolve(id) else {
            return None;
        };
        if let Some(origin) = held_origin(connection) {
            self.renew_origin_lease(origin, now_ms);
        }
        Some(self.reset_slot(slot))
    }

    pub fn abort_owner(&mut self, owner: u32) -> Vec<Notice> {
        let mut notices = Vec::new();
        for index in 0..MAX_LISTENERS {
            let owns = self.listeners[index].as_ref().is_some_and(|listener| {
                listener.owner == owner
            });
            if owns {
                let id = ListenerId::from_parts(self.listener_generations[index], index);
                self.close_listener(id);
            }
        }
        for slot in 0..MAX_CONNECTIONS {
            if let Some(connection) = &self.slots[slot] {
                if connection.owner == owner {
                    notices.push(self.abort_slot(slot, CloseReason::Local));
                }
            }
        }
        notices
    }

    pub fn set_attended(&mut self, id: ConnId, attended: bool, now_ms: u64) {
        let slot = id.slot();
        if self.generations.get(slot).copied() != Some(id.generation()) {
            return;
        }
        let Some(connection) = self.slots.get_mut(slot).and_then(|slot| slot.as_mut()) else {
            return;
        };
        connection.attended = attended;
        connection.last_client_ms = now_ms;
    }

    pub fn owner_of(&self, id: ConnId) -> Option<u32> {
        let slot = id.slot();
        let connection = self.slots.get(slot)?.as_ref()?;
        if self.generations[slot] != id.generation() {
            return None;
        }
        Some(connection.owner)
    }

    pub fn share(&mut self, id: ConnId, now_ms: u64) -> Option<u32> {
        let slot = self.resolve_slot(id)?;
        self.next_share_ticket = self.next_share_ticket.wrapping_add(1);
        if self.next_share_ticket == 0 {
            self.next_share_ticket = 1;
        }
        let ticket = self.next_share_ticket;
        let connection = self.slots[slot].as_mut().expect("resolved");
        connection.share_ticket = Some(ticket);
        connection.last_client_ms = now_ms;
        Some(ticket)
    }

    pub fn adopt(&mut self, id: ConnId, ticket: u32, owner: u32, now_ms: u64) -> bool {
        let Some(slot) = self.resolve_slot(id) else {
            return false;
        };
        if self.slots[slot].as_ref().expect("resolved").share_ticket != Some(ticket) {
            return false;
        }
        let connection = self.slots[slot].as_mut().expect("resolved");
        connection.owner = owner;
        connection.share_ticket = None;
        connection.last_client_ms = now_ms;
        true
    }

    pub fn peer_of(&self, id: ConnId) -> Option<([u8; 4], u16)> {
        let slot = id.slot();
        let connection = self.slots.get(slot)?.as_ref()?;
        if connection.detached || self.generations[slot] != id.generation() {
            return None;
        }
        Some((connection.destination, connection.destination_port))
    }

    pub fn owner_of_listener(&self, id: ListenerId) -> Option<u32> {
        let slot = self.resolve_listener(id)?;
        Some(self.listeners[slot].as_ref().expect("resolved").owner)
    }

    pub fn reseed(&mut self, rng: Pcg32) {
        self.rng = rng;
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<Notice> {
        let mut notices = Vec::new();
        for slot in 0..MAX_CONNECTIONS {
            if self.slots[slot].is_none() {
                continue;
            }
            if let Some(end) = self.time_wait_end(slot) {
                if now_ms >= end {
                    self.drop_queued(slot, self.generations[slot]);
                    self.slots[slot] = None;
                    self.generations[slot] += 1;
                }
                continue;
            }
            if let Some(at) = self.retransmit_at(slot) {
                if now_ms >= at {
                    if self.retransmits(slot) + 1 > MAX_RETRANSMITS {
                        if let Some(origin) = self.slots[slot].as_ref().and_then(held_origin) {
                            self.renew_origin_lease(origin, now_ms);
                        }
                        notices.push(self.abort_slot(slot, CloseReason::Timeout));
                        continue;
                    }
                    self.fire_retransmit(slot, now_ms);
                }
            }
            if !self.attended(slot) && now_ms >= self.last_client_ms(slot) + IDLE_REAP_MS {
                notices.push(self.abort_slot(slot, CloseReason::Timeout));
            }
        }
        for index in 0..MAX_LISTENERS {
            if self.listeners[index].is_none() {
                continue;
            }
            if self.listener_held(index) {
                self.listeners[index].as_mut().expect("held").expires_at =
                    now_ms + LISTENER_LEASE_MS;
                continue;
            }
            let expired = self.listeners[index]
                .as_ref()
                .is_some_and(|listener| now_ms >= listener.expires_at);
            if expired {
                let id = ListenerId::from_parts(self.listener_generations[index], index);
                self.close_listener(id);
            }
        }
        self.pump(now_ms);
        notices
    }

    pub fn next_deadline(&self) -> Option<u64> {
        let mut deadline: Option<u64> = None;
        for slot in 0..MAX_CONNECTIONS {
            if let Some(connection) = &self.slots[slot] {
                let idle_reap = (!connection.attended && connection.time_wait_end.is_none())
                    .then_some(connection.last_client_ms + IDLE_REAP_MS);
                for candidate in [
                    connection.retransmit_at,
                    connection.time_wait_end,
                    idle_reap,
                ]
                .into_iter()
                .flatten()
                {
                    deadline = Some(deadline.map_or(candidate, |best: u64| best.min(candidate)));
                }
            }
        }
        for listener in self.listeners.iter().flatten() {
            deadline = Some(
                deadline
                    .map_or(listener.expires_at, |best: u64| best.min(listener.expires_at)),
            );
        }
        deadline
    }

    pub fn output(&mut self) -> Vec<([u8; 4], Vec<u8>)> {
        core::mem::take(&mut self.output)
    }

    fn free_slot(&self) -> Option<usize> {
        self.slots.iter().position(|slot| slot.is_none())
    }

    fn evict_time_wait(&mut self) -> Option<usize> {
        let mut oldest: Option<(usize, u64)> = None;
        for slot in 0..MAX_CONNECTIONS {
            let Some(connection) = self.slots[slot].as_ref() else {
                continue;
            };
            if connection.state != State::TimeWait {
                continue;
            }
            let Some(end) = connection.time_wait_end else {
                continue;
            };
            if oldest.is_none_or(|(_, best)| end < best) {
                oldest = Some((slot, end));
            }
        }
        let (slot, _) = oldest?;
        self.drop_queued(slot, self.generations[slot]);
        self.slots[slot] = None;
        self.generations[slot] += 1;
        Some(slot)
    }

    fn find_slot(
        &self,
        destination_port: u16,
        source: [u8; 4],
        source_port: u16,
    ) -> Option<usize> {
        self.slots.iter().position(|slot| {
            slot.as_ref().is_some_and(|connection| {
                connection.source_port == destination_port
                    && connection.destination == source
                    && connection.destination_port == source_port
            })
        })
    }

    fn resolve_slot(&self, id: ConnId) -> Option<usize> {
        let slot = id.slot();
        let connection = self.slots.get(slot)?.as_ref()?;
        if connection.detached || self.generations[slot] != id.generation() {
            return None;
        }
        Some(slot)
    }

    fn resolve(&mut self, id: ConnId) -> Option<(usize, &mut Connection)> {
        let slot = self.resolve_slot(id)?;
        Some((slot, self.slots[slot].as_mut().expect("resolved")))
    }

    fn abort_slot(&mut self, slot: usize, reason: CloseReason) -> Notice {
        let id = ConnId::from_parts(self.generations[slot], slot);
        self.drop_queued(slot, self.generations[slot]);
        self.slots[slot] = None;
        self.generations[slot] += 1;
        Notice::Closed { id, reason }
    }

    fn drop_queued(&mut self, slot: usize, generation: u32) {
        let id = ConnId::from_parts(generation, slot);
        for listener in self.listeners.iter_mut().flatten() {
            listener.queue.retain(|queued| *queued != id);
        }
    }

    fn next_port(&mut self) -> u16 {
        let start = self.port_cursor.unwrap_or_else(|| {
            EPHEMERAL_BASE + self.rng.next_below(EPHEMERAL_SPAN as u32) as u16
        });
        let mut candidate = start;
        for _ in 0..EPHEMERAL_SPAN {
            if !self.port_in_use(candidate) {
                self.port_cursor = Some(next_ephemeral(candidate));
                return candidate;
            }
            candidate = next_ephemeral(candidate);
        }
        start
    }

    fn listener_held(&self, index: usize) -> bool {
        self.slots.iter().any(|slot| {
            slot.as_ref().is_some_and(|connection| {
                matches!(connection.state, State::Established | State::CloseWait)
                    && connection.listener_origin.is_some_and(|origin| {
                        ListenerId::from_bits(origin).slot() == index
                            && ListenerId::from_bits(origin).generation()
                                == self.listener_generations[index]
                    })
            })
        })
    }

    fn renew_origin_lease(&mut self, origin: u32, now_ms: u64) {
        let listener = ListenerId::from_bits(origin);
        if let Some(slot) = self.resolve_listener(listener) {
            self.listeners[slot]
                .as_mut()
                .expect("resolved")
                .expires_at = now_ms + LISTENER_LEASE_MS;
        }
    }

    fn port_in_use(&self, port: u16) -> bool {
        self.slots.iter().any(|slot| {
            slot.as_ref().is_some_and(|connection| {
                connection.source_port == port && !connection.closing()
            })
        }) || self.listeners.iter().any(|listener| {
            listener
                .as_ref()
                .is_some_and(|listener| listener.port == port)
        })
    }
}

fn next_ephemeral(port: u16) -> u16 {
    const EPHEMERAL_LAST: u16 = (EPHEMERAL_BASE as u32 + EPHEMERAL_SPAN as u32 - 1) as u16;
    if port == EPHEMERAL_LAST {
        EPHEMERAL_BASE
    } else {
        port + 1
    }
}

impl Core {
    fn emit(&mut self, destination: [u8; 4], spec: &SegmentSpec<'_>) {
        let Some(local) = self.local else {
            return;
        };
        let mut bytes = Vec::new();
        if tcp::encode(local, destination, spec, &mut bytes).is_ok() {
            self.output.push((destination, bytes));
        }
    }

    fn answer_unknown(&mut self, source: [u8; 4], segment: &tcp::Segment<'_>) {
        let consumed = segment.payload.len() as u32
            + u32::from(segment.flags.contains(Flags::SYN));
        let (sequence, flags) = if segment.flags.contains(Flags::ACK) {
            (segment.acknowledgement, Flags::RST)
        } else {
            (0, Flags::RST | Flags::ACK)
        };
        let spec = SegmentSpec {
            source_port: segment.destination_port,
            destination_port: segment.source_port,
            sequence,
            acknowledgement: segment.sequence.wrapping_add(consumed),
            flags,
            window: 0,
            mss: None,
            payload: &[],
        };
        self.emit(source, &spec);
    }

    fn answer_listen(
        &mut self,
        source: [u8; 4],
        segment: &tcp::Segment<'_>,
        now_ms: u64,
    ) -> bool {
        if !segment.flags.contains(Flags::SYN) || segment.flags.contains(Flags::ACK) {
            return false;
        }
        let Some(listener_slot) = self.find_listener(segment.destination_port) else {
            return false;
        };
        if self.backlog_full(segment.destination_port) {
            return true;
        }
        let Some(slot) = self.free_slot().or_else(|| self.evict_time_wait()) else {
            return true;
        };
        let owner = self.listeners[listener_slot].as_ref().expect("found").owner;
        let isn = self.rng.next_u32();
        let mut connection = Connection::new(
            owner,
            segment.destination_port,
            source,
            segment.source_port,
            isn,
            now_ms,
        );
        connection.state = State::SynReceived;
        connection.rcv_nxt = segment.sequence.wrapping_add(1);
        connection.peer_window = segment.window;
        self.slots[slot] = Some(connection);
        let (destination, spec) = {
            let connection = self.slots[slot].as_ref().expect("listening");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: isn,
                acknowledgement: connection.rcv_nxt,
                flags: Flags::SYN | Flags::ACK,
                window: BUFFER_BYTES as u16,
                mss: Some(MSS),
                payload: &[],
            };
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
        true
    }

    fn resend_syn_ack(&mut self, slot: usize) {
        let (destination, spec) = {
            let connection = self.slots[slot].as_ref().expect("resending");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: connection.send_una,
                acknowledgement: connection.rcv_nxt,
                flags: Flags::SYN | Flags::ACK,
                window: BUFFER_BYTES as u16,
                mss: Some(MSS),
                payload: &[],
            };
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
    }

    fn complete_syn_received(
        &mut self,
        slot: usize,
        id: ConnId,
        segment: &tcp::Segment<'_>,
        notices: &mut Vec<Notice>,
    ) -> bool {
        if segment.acknowledgement != self.send_una(slot).wrapping_add(1) {
            return false;
        }
        {
            let connection = self.slots[slot].as_mut().expect("completing");
            connection.state = State::Established;
            connection.peer_window = segment.window;
            connection.send_una = segment.acknowledgement;
            connection.rto_ms = INITIAL_RTO_MS;
            connection.retransmits = 0;
            connection.retransmit_at = None;
        }
        let port = self.source_port(slot);
        if let Some(listener_slot) = self.find_listener(port) {
            let listener =
                ListenerId::from_parts(self.listener_generations[listener_slot], listener_slot);
            self.listeners[listener_slot]
                .as_mut()
                .expect("enqueuing")
                .queue
                .push(id);
            notices.push(Notice::Enqueued { listener, id });
        }
        true
    }

    fn reset_slot(&mut self, slot: usize) -> Notice {
        let (destination, spec) = {
            let connection = self.slots[slot].as_ref().expect("resetting");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: connection.send_nxt,
                acknowledgement: connection.rcv_nxt,
                flags: Flags::RST,
                window: 0,
                mss: None,
                payload: &[],
            };
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
        self.abort_slot(slot, CloseReason::Local)
    }

    fn free_listener_slot(&self) -> Option<usize> {
        self.listeners.iter().position(|listener| listener.is_none())
    }

    fn resolve_listener(&self, id: ListenerId) -> Option<usize> {
        let slot = id.slot();
        self.listeners.get(slot)?.as_ref()?;
        if self.listener_generations[slot] != id.generation() {
            return None;
        }
        Some(slot)
    }

    fn find_listener(&self, port: u16) -> Option<usize> {
        self.listeners
            .iter()
            .position(|listener| {
                listener
                    .as_ref()
                    .is_some_and(|listener| listener.port == port)
            })
    }

    fn backlog_full(&self, port: u16) -> bool {
        let pending = self
            .slots
            .iter()
            .filter(|slot| {
                slot.as_ref().is_some_and(|connection| {
                    connection.state == State::SynReceived && connection.source_port == port
                })
            })
            .count();
        let queued = self
            .listeners
            .iter()
            .filter_map(|listener| listener.as_ref())
            .filter(|listener| listener.port == port)
            .map(|listener| listener.queue.len())
            .sum::<usize>();
        pending + queued >= MAX_BACKLOG
    }

    fn handle_known(
        &mut self,
        slot: usize,
        segment: &tcp::Segment<'_>,
        now_ms: u64,
    ) -> Vec<Notice> {
        let mut notices = Vec::new();
        if segment.flags.contains(Flags::RST) {
            let plausible = {
                let connection = self.slots[slot].as_ref().expect("found above");
                segment.acknowledgement == connection.send_nxt
                    || segment.sequence == connection.rcv_nxt
                    || (!segment.payload.is_empty()
                        && tcp::seq_le(segment.sequence, connection.rcv_nxt)
                        && tcp::seq_le(
                            connection.rcv_nxt,
                            segment.sequence.wrapping_add(segment.payload.len() as u32),
                        ))
            };
            if plausible {
                let reason = if self.state_of(slot) == State::SynSent {
                    CloseReason::Refused
                } else {
                    CloseReason::Reset
                };
                if let Some(origin) = self.slots[slot].as_ref().and_then(held_origin) {
                    self.renew_origin_lease(origin, now_ms);
                }
                notices.push(self.abort_slot(slot, reason));
            }
            return notices;
        }
        let id = ConnId::from_parts(self.generations[slot], slot);
        if segment.flags.contains(Flags::SYN) {
            if self.state_of(slot) == State::SynReceived {
                self.resend_syn_ack(slot);
            } else {
                self.handle_syn(slot, id, segment, &mut notices);
            }
            return notices;
        }
        if self.state_of(slot) == State::SynReceived
            && !self.complete_syn_received(slot, id, segment, &mut notices)
        {
            return notices;
        }
        if self.acknowledge(slot, id, segment, now_ms, &mut notices) {
            return notices;
        }
        self.deliver(slot, id, segment, now_ms, &mut notices);
        self.pump(now_ms);
        notices
    }

    fn handle_syn(
        &mut self,
        slot: usize,
        id: ConnId,
        segment: &tcp::Segment<'_>,
        notices: &mut Vec<Notice>,
    ) {
        {
            let connection = self.slots[slot].as_mut().expect("found above");
            if connection.state != State::SynSent
                || !segment.flags.contains(Flags::ACK)
                || segment.acknowledgement != connection.send_una.wrapping_add(1)
            {
                return;
            }
            connection.peer_window = segment.window;
            connection.rcv_nxt = segment.sequence.wrapping_add(1);
            connection.send_una = segment.acknowledgement;
            connection.rto_ms = INITIAL_RTO_MS;
            connection.retransmits = 0;
            connection.retransmit_at = None;
            connection.state = State::Established;
        }
        let (destination, spec) = {
            let connection = self.slots[slot].as_ref().expect("established");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: connection.send_nxt,
                acknowledgement: connection.rcv_nxt,
                flags: Flags::ACK,
                window: connection.recv_buf.free() as u16,
                mss: None,
                payload: &[],
            };
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
        notices.push(Notice::Connected(id));
    }

    fn acknowledge(
        &mut self,
        slot: usize,
        id: ConnId,
        segment: &tcp::Segment<'_>,
        now_ms: u64,
        notices: &mut Vec<Notice>,
    ) -> bool {
        if segment.acknowledgement == 0 {
            return false;
        }
        let progress = {
            let connection = self.slots[slot].as_ref().expect("found above");
            if connection.state == State::SynSent {
                return false;
            }
            let ack = segment.acknowledgement;
            if !tcp::seq_le(ack, connection.send_nxt) {
                return false;
            }
            if !tcp::seq_lt(connection.send_una, ack) {
                None
            } else {
                Some(tcp::seq_diff(connection.send_una, ack))
            }
        };
        let Some(progress) = progress else {
            let connection = self.slots[slot].as_mut().expect("found above");
            connection.peer_window = segment.window;
            return false;
        };
        let (was_full, fin_newly_acked, state) = {
            let connection = self.slots[slot].as_mut().expect("found above");
            let was_full = connection.send_buf.free() == 0;
            connection.send_una = segment.acknowledgement;
            connection.peer_window = segment.window;
            connection.send_buf.consume(progress as usize);
            connection.rto_ms = INITIAL_RTO_MS;
            connection.retransmits = 0;
            let fin_newly_acked =
                connection.fin_sent && !connection.fin_acked && connection.send_una == connection.send_nxt;
            if fin_newly_acked {
                connection.fin_acked = true;
            }
            (was_full, fin_newly_acked, connection.state)
        };
        if was_full && self.send_free(slot) > 0 {
            notices.push(Notice::Writable(id));
        }
        if fin_newly_acked {
            match state {
                State::FinWait1 => {
                    if self.peer_fin(slot) {
                        self.send_ack(slot);
                        self.enter_wait(slot, now_ms, State::TimeWait);
                    } else {
                        self.set_state(slot, State::FinWait2);
                    }
                }
                State::Closing => {
                    self.send_ack(slot);
                    self.enter_wait(slot, now_ms, State::TimeWait);
                }
                State::LastAck => {
                    self.drop_queued(slot, self.generations[slot]);
                    self.slots[slot] = None;
                    self.generations[slot] += 1;
                    return true;
                }
                _ => {}
            }
        }
        let timer = self.refresh_timer(slot, now_ms);
        let connection = self.slots[slot].as_mut().expect("found above");
        connection.retransmit_at = timer;
        false
    }

    fn deliver(
        &mut self,
        slot: usize,
        id: ConnId,
        segment: &tcp::Segment<'_>,
        now_ms: u64,
        notices: &mut Vec<Notice>,
    ) {
        let mut readable = false;
        if !segment.payload.is_empty() {
            if self.is_detached(slot) || !self.can_receive(slot) {
                if !segment.flags.contains(Flags::FIN) {
                    self.send_ack(slot);
                    return;
                }
                let rcv_nxt = self.rcv_nxt(slot);
                let fin_sequence =
                    segment.sequence.wrapping_add(segment.payload.len() as u32);
                if tcp::seq_le(segment.sequence, rcv_nxt) && tcp::seq_le(rcv_nxt, fin_sequence) {
                    self.advance_rcv(slot, fin_sequence);
                }
            } else {
                let rcv_nxt = self.rcv_nxt(slot);
                let fresh: &[u8] = if segment.sequence == rcv_nxt {
                    segment.payload
                } else if tcp::seq_lt(segment.sequence, rcv_nxt) {
                    let end = segment.sequence.wrapping_add(segment.payload.len() as u32);
                    if !tcp::seq_le(rcv_nxt, end) {
                        self.send_ack(slot);
                        return;
                    }
                    let skip = tcp::seq_diff(segment.sequence, rcv_nxt) as usize;
                    &segment.payload[skip..]
                } else {
                    self.send_ack(slot);
                    return;
                };
                let accepted = {
                    let connection = self.slots[slot].as_mut().expect("delivering");
                    let accepted = connection.recv_buf.push(fresh);
                    connection.rcv_nxt = rcv_nxt.wrapping_add(accepted as u32);
                    accepted
                };
                self.send_ack(slot);
                readable = accepted > 0;
            }
        }
        if readable {
            notices.push(Notice::Readable(id));
        }
        if segment.flags.contains(Flags::FIN) {
            self.deliver_fin(slot, id, segment, now_ms, notices, readable);
        }
    }

    fn deliver_fin(
        &mut self,
        slot: usize,
        id: ConnId,
        segment: &tcp::Segment<'_>,
        now_ms: u64,
        notices: &mut Vec<Notice>,
        payload_readable: bool,
    ) {
        let fin_sequence = segment.sequence.wrapping_add(segment.payload.len() as u32);
        let rcv_nxt = self.rcv_nxt(slot);
        if fin_sequence != rcv_nxt {
            self.send_ack(slot);
            return;
        }
        match self.state_of(slot) {
            State::Established => {
                {
                    let connection = self.slots[slot].as_mut().expect("delivering fin");
                    connection.state = State::CloseWait;
                    connection.peer_fin = true;
                    connection.recv_eof = true;
                }
                self.advance_rcv(slot, rcv_nxt.wrapping_add(1));
                self.send_ack(slot);
                if !payload_readable {
                    notices.push(Notice::Readable(id));
                }
            }
            State::FinWait1 => {
                let connection = self.slots[slot].as_mut().expect("delivering fin");
                connection.peer_fin = true;
                let fin_acked = connection.fin_acked;
                self.advance_rcv(slot, rcv_nxt.wrapping_add(1));
                if fin_acked {
                    self.send_ack(slot);
                    self.enter_wait(slot, now_ms, State::TimeWait);
                } else {
                    self.set_state(slot, State::Closing);
                }
            }
            State::FinWait2 => {
                let connection = self.slots[slot].as_mut().expect("delivering fin");
                connection.peer_fin = true;
                self.advance_rcv(slot, rcv_nxt.wrapping_add(1));
                self.send_ack(slot);
                self.enter_wait(slot, now_ms, State::TimeWait);
            }
            State::CloseWait | State::Closing | State::LastAck | State::TimeWait => {
                self.advance_rcv(slot, rcv_nxt.wrapping_add(1));
                self.send_ack(slot);
            }
            State::SynSent | State::SynReceived => {}
        }
    }

    fn send_ack(&mut self, slot: usize) {
        let (destination, spec) = {
            let connection = self.slots[slot].as_ref().expect("acking");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: connection.send_nxt,
                acknowledgement: connection.rcv_nxt,
                flags: Flags::ACK,
                window: connection.recv_buf.free() as u16,
                mss: None,
                payload: &[],
            };
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
    }

    fn enter_wait(&mut self, slot: usize, now_ms: u64, state: State) {
        let connection = self.slots[slot].as_mut().expect("waiting");
        connection.state = state;
        connection.time_wait_end = Some(now_ms + TIME_WAIT_MS);
        connection.retransmit_at = None;
    }

    fn set_state(&mut self, slot: usize, state: State) {
        let connection = self.slots[slot].as_mut().expect("setting state");
        connection.state = state;
    }

    fn refresh_timer(&self, slot: usize, now_ms: u64) -> Option<u64> {
        let connection = self.slots[slot].as_ref().expect("refreshing");
        if connection.state == State::SynSent {
            return Some(now_ms + connection.rto_ms);
        }
        if connection.in_flight() > 0
            || !connection.send_buf.is_empty()
            || (connection.fin_sent && !connection.fin_acked)
        {
            Some(now_ms + connection.rto_ms)
        } else {
            None
        }
    }

    fn fire_retransmit(&mut self, slot: usize, now_ms: u64) {
        enum Kind {
            Syn,
            SynAck,
            Data(usize),
            Fin,
            Probe,
        }
        let (kind, destination, ports, numbers, window) = {
            let connection = self.slots[slot].as_ref().expect("retransmitting");
            let in_flight = connection.in_flight();
            let unacked = in_flight.min(connection.send_buf.len() as u32) as usize;
            let kind = if connection.state == State::SynSent {
                Kind::Syn
            } else if connection.state == State::SynReceived {
                Kind::SynAck
            } else if unacked > 0 {
                Kind::Data(unacked.min(MSS as usize))
            } else if connection.fin_sent && !connection.fin_acked {
                Kind::Fin
            } else if connection.peer_window == 0 && !connection.send_buf.is_empty() {
                Kind::Probe
            } else {
                let connection = self.slots[slot].as_mut().expect("retransmitting");
                connection.retransmit_at = None;
                return;
            };
            (
                kind,
                connection.destination,
                (connection.source_port, connection.destination_port),
                (
                    connection.send_una,
                    connection.send_nxt,
                    connection.rcv_nxt,
                ),
                connection.recv_buf.free() as u16,
            )
        };
        {
            let connection = self.slots[slot].as_mut().expect("retransmitting");
            connection.retransmits += 1;
            connection.rto_ms = (connection.rto_ms * 2).min(MAX_RTO_MS);
            connection.retransmit_at = Some(now_ms + connection.rto_ms);
        }
        let (source_port, destination_port) = ports;
        let (send_una, send_nxt, rcv_nxt) = numbers;
        let mut chunk: Vec<u8>;
        let spec = match kind {
            Kind::Syn => SegmentSpec {
                source_port,
                destination_port,
                sequence: send_una,
                acknowledgement: 0,
                flags: Flags::SYN,
                window: BUFFER_BYTES as u16,
                mss: Some(MSS),
                payload: &[],
            },
            Kind::SynAck => SegmentSpec {
                source_port,
                destination_port,
                sequence: send_una,
                acknowledgement: rcv_nxt,
                flags: Flags::SYN | Flags::ACK,
                window: BUFFER_BYTES as u16,
                mss: Some(MSS),
                payload: &[],
            },
            Kind::Data(len) => {
                chunk = vec![0u8; len];
                let copied = {
                    let connection = self.slots[slot].as_ref().expect("retransmitting");
                    connection.send_buf.copy_front(len, &mut chunk)
                };
                chunk.truncate(copied);
                SegmentSpec {
                    source_port,
                    destination_port,
                    sequence: send_una,
                    acknowledgement: rcv_nxt,
                    flags: Flags::ACK,
                    window,
                    mss: None,
                    payload: &chunk,
                }
            }
            Kind::Fin => SegmentSpec {
                source_port,
                destination_port,
                sequence: send_nxt,
                acknowledgement: rcv_nxt,
                flags: Flags::FIN | Flags::ACK,
                window,
                mss: None,
                payload: &[],
            },
            Kind::Probe => SegmentSpec {
                source_port,
                destination_port,
                sequence: send_una.wrapping_sub(1),
                acknowledgement: rcv_nxt,
                flags: Flags::ACK,
                window,
                mss: None,
                payload: &[],
            },
        };
        self.emit(destination, &spec);
    }

    fn pump(&mut self, now_ms: u64) {
        for slot in 0..MAX_CONNECTIONS {
            self.pump_slot(slot, now_ms);
        }
    }

    fn pump_slot(&mut self, slot: usize, now_ms: u64) {
        while self.can_chunk(slot) {
            let Some(local) = self.local else {
                return;
            };
            let Some((destination, bytes)) = self.take_chunk(slot, local) else {
                break;
            };
            self.output.push((destination, bytes));
        }
        if self.may_send_fin(slot) {
            self.send_fin(slot);
        }
        self.arm_stall_timer(slot, now_ms);
    }

    fn take_chunk(&mut self, slot: usize, local: [u8; 4]) -> Option<([u8; 4], Vec<u8>)> {
        let connection = self.slots[slot].as_ref().expect("chunking");
        let window = u32::from(connection.peer_window).min(4 * u32::from(MSS));
        let in_flight = connection.in_flight();
        let unsent = (connection.send_buf.len() as u32).saturating_sub(in_flight);
        let room = window.saturating_sub(in_flight);
        let chunk_len = (room as usize).min(unsent as usize).min(MSS as usize);
        if chunk_len == 0 {
            return None;
        }
        let mut chunk = vec![0u8; chunk_len];
        let copied = connection.send_buf.copy_range(in_flight as usize, chunk_len, &mut chunk);
        chunk.truncate(copied);
        if chunk.is_empty() {
            return None;
        }
        let spec = SegmentSpec {
            source_port: connection.source_port,
            destination_port: connection.destination_port,
            sequence: connection.send_una.wrapping_add(in_flight),
            acknowledgement: connection.rcv_nxt,
            flags: Flags::ACK,
            window: connection.recv_buf.free() as u16,
            mss: None,
            payload: &chunk,
        };
        let sent = chunk.len() as u32;
        let destination = connection.destination;
        let mut bytes = Vec::new();
        if tcp::encode(local, destination, &spec, &mut bytes).is_err() {
            return None;
        }
        let connection = self.slots[slot].as_mut().expect("chunking");
        connection.send_nxt = connection.send_nxt.wrapping_add(sent);
        Some((destination, bytes))
    }

    fn can_chunk(&self, slot: usize) -> bool {
        self.slots[slot].as_ref().is_some_and(|connection| {
            if !connection.can_send_data()
                || connection.peer_window == 0
                || connection.send_buf.is_empty()
            {
                return false;
            }
            let window = u32::from(connection.peer_window).min(4 * u32::from(MSS));
            let in_flight = connection.in_flight();
            let unsent = (connection.send_buf.len() as u32).saturating_sub(in_flight);
            unsent > 0 && window > in_flight
        })
    }

    fn may_send_fin(&self, slot: usize) -> bool {
        self.slots[slot].as_ref().is_some_and(|connection| {
            connection.can_send_data()
                && connection.fin_queued
                && connection.send_buf.is_empty()
                && connection.in_flight() == 0
        })
    }

    fn send_fin(&mut self, slot: usize) {
        let (destination, spec) = {
            let connection = self.slots[slot].as_mut().expect("sending fin");
            let spec = SegmentSpec {
                source_port: connection.source_port,
                destination_port: connection.destination_port,
                sequence: connection.send_nxt,
                acknowledgement: connection.rcv_nxt,
                flags: Flags::FIN | Flags::ACK,
                window: connection.recv_buf.free() as u16,
                mss: None,
                payload: &[],
            };
            connection.fin_queued = false;
            connection.fin_sent = true;
            connection.send_nxt = connection.send_nxt.wrapping_add(1);
            match connection.state {
                State::Established => connection.state = State::FinWait1,
                State::CloseWait => connection.state = State::LastAck,
                _ => {}
            }
            (connection.destination, spec)
        };
        self.emit(destination, &spec);
    }

    fn arm_stall_timer(&mut self, slot: usize, now_ms: u64) {
        let needs = self.slots[slot].as_ref().is_some_and(|connection| {
            connection.retransmit_at.is_none()
                && (connection.in_flight() > 0
                    || !connection.send_buf.is_empty()
                    || (connection.fin_sent && !connection.fin_acked))
        });
        if needs {
            let rto = self.slots[slot].as_ref().expect("arming").rto_ms;
            let connection = self.slots[slot].as_mut().expect("arming");
            connection.retransmit_at = Some(now_ms + rto);
        }
    }

    fn state_of(&self, slot: usize) -> State {
        self.slots[slot].as_ref().expect("found above").state
    }

    fn rcv_nxt(&self, slot: usize) -> u32 {
        self.slots[slot].as_ref().expect("found above").rcv_nxt
    }

    fn send_una(&self, slot: usize) -> u32 {
        self.slots[slot].as_ref().expect("found above").send_una
    }

    fn source_port(&self, slot: usize) -> u16 {
        self.slots[slot].as_ref().expect("found above").source_port
    }

    fn is_detached(&self, slot: usize) -> bool {
        self.slots[slot].as_ref().expect("found above").detached
    }

    fn can_receive(&self, slot: usize) -> bool {
        self.slots[slot].as_ref().expect("found above").can_receive()
    }

    fn peer_fin(&self, slot: usize) -> bool {
        self.slots[slot].as_ref().expect("found above").peer_fin
    }

    fn send_free(&self, slot: usize) -> usize {
        self.slots[slot]
            .as_ref()
            .expect("found above")
            .send_buf
            .free()
    }

    fn advance_rcv(&mut self, slot: usize, rcv_nxt: u32) {
        let connection = self.slots[slot].as_mut().expect("found above");
        connection.rcv_nxt = rcv_nxt;
    }

    fn time_wait_end(&self, slot: usize) -> Option<u64> {
        self.slots[slot].as_ref().expect("found above").time_wait_end
    }

    fn retransmit_at(&self, slot: usize) -> Option<u64> {
        self.slots[slot].as_ref().expect("found above").retransmit_at
    }

    fn retransmits(&self, slot: usize) -> u32 {
        self.slots[slot].as_ref().expect("found above").retransmits
    }

    fn attended(&self, slot: usize) -> bool {
        self.slots[slot].as_ref().expect("found above").attended
    }

    fn last_client_ms(&self, slot: usize) -> u64 {
        self.slots[slot].as_ref().expect("found above").last_client_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const LOCAL: [u8; 4] = [10, 0, 0, 15];
    const PEER: [u8; 4] = [10, 0, 0, 2];
    const PEER_PORT: u16 = 80;
    const PEER_ISN: u32 = 9_000;
    const PEER_WINDOW: u16 = 4_096;
    const LISTEN_PORT: u16 = 8_080;
    const OTHER_LISTEN_PORT: u16 = 8_081;

    struct Harness {
        core: Core,
        port: u16,
        isn: u32,
    }

    impl Harness {
        fn new() -> Harness {
            let mut probe = Pcg32::new(42, 54);
            let port = EPHEMERAL_BASE + probe.next_below(EPHEMERAL_SPAN as u32) as u16;
            let isn = probe.next_u32();
            let mut core = Core::new(Pcg32::new(42, 54));
            core.set_local(Some(LOCAL), 0);
            Harness { core, port, isn }
        }

        fn connect(&mut self, owner: u32, now_ms: u64) -> ConnId {
            self.core
                .connect(owner, PEER, PEER_PORT, now_ms)
                .expect("connect")
        }

        fn establish(&mut self, owner: u32, now_ms: u64) -> ConnId {
            let id = self.connect(owner, now_ms);
            self.core.output();
            let syn_ack = self.peer(
                Flags::SYN | Flags::ACK,
                PEER_ISN,
                self.isn.wrapping_add(1),
                PEER_WINDOW,
                Some(MSS),
                &[],
            );
            let notices = self.core.on_segment(PEER, &syn_ack, now_ms + 10);
            assert_eq!(notices, vec![Notice::Connected(id)]);
            self.core.output();
            id
        }

        fn establish_to(&mut self, owner: u32, now_ms: u64) -> ConnId {
            let id = self.core
                .connect(owner, PEER, PEER_PORT, now_ms)
                .expect("connect");
            let (source_port, our_isn) = {
                let our_syn = &self.received()[0];
                (our_syn.source_port, our_syn.sequence)
            };
            let syn_ack = self.from_peer_to(
                source_port,
                PEER_PORT,
                Flags::SYN | Flags::ACK,
                PEER_ISN,
                our_isn.wrapping_add(1),
                PEER_WINDOW,
                Some(MSS),
                &[],
            );
            let notices = self.core.on_segment(PEER, &syn_ack, now_ms + 10);
            assert_eq!(notices, vec![Notice::Connected(id)]);
            self.core.output();
            id
        }

        fn from_peer(
            &self,
            source_port: u16,
            flags: Flags,
            sequence: u32,
            acknowledgement: u32,
            window: u16,
            mss: Option<u16>,
            payload: &[u8],
        ) -> Vec<u8> {
            self.from_peer_to(self.port, source_port, flags, sequence, acknowledgement, window, mss, payload)
        }

        fn from_peer_to(
            &self,
            destination_port: u16,
            source_port: u16,
            flags: Flags,
            sequence: u32,
            acknowledgement: u32,
            window: u16,
            mss: Option<u16>,
            payload: &[u8],
        ) -> Vec<u8> {
            let mut bytes = Vec::new();
            tcp::encode(
                PEER,
                LOCAL,
                &SegmentSpec {
                    source_port,
                    destination_port,
                    sequence,
                    acknowledgement,
                    flags,
                    window,
                    mss,
                    payload,
                },
                &mut bytes,
            )
            .expect("encode");
            bytes
        }

        fn peer(
            &self,
            flags: Flags,
            sequence: u32,
            acknowledgement: u32,
            window: u16,
            mss: Option<u16>,
            payload: &[u8],
        ) -> Vec<u8> {
            self.from_peer(PEER_PORT, flags, sequence, acknowledgement, window, mss, payload)
        }

        fn deliver_peer(
            &mut self,
            flags: Flags,
            sequence: u32,
            acknowledgement: u32,
            window: u16,
            payload: &[u8],
            now_ms: u64,
        ) -> Vec<Notice> {
            let bytes = self.peer(flags, sequence, acknowledgement, window, None, payload);
            self.core.on_segment(PEER, &bytes, now_ms)
        }

        fn received(&mut self) -> Vec<Seen> {
            self.core
                .output()
                .into_iter()
                .map(|(_, bytes)| {
                    let segment = tcp::decode(LOCAL, PEER, &bytes).expect("we emitted a valid segment");
                    Seen {
                        source_port: segment.source_port,
                        destination_port: segment.destination_port,
                        sequence: segment.sequence,
                        acknowledgement: segment.acknowledgement,
                        flags: segment.flags,
                        window: segment.window,
                        mss: segment.mss,
                        payload: segment.payload.to_vec(),
                    }
                })
                .collect()
        }

        fn listen(&mut self, owner: u32, port: u16, now_ms: u64) -> ListenerId {
            self.core.listen(owner, port, now_ms).expect("listen")
        }

        fn peer_syn(&self, peer_port: u16, destination_port: u16, sequence: u32) -> Vec<u8> {
            let mut bytes = Vec::new();
            tcp::encode(
                PEER,
                LOCAL,
                &SegmentSpec {
                    source_port: peer_port,
                    destination_port,
                    sequence,
                    acknowledgement: 0,
                    flags: Flags::SYN,
                    window: PEER_WINDOW,
                    mss: Some(MSS),
                    payload: &[],
                },
                &mut bytes,
            )
            .expect("encode");
            bytes
        }

        fn listen_peer(
            &self,
            peer_port: u16,
            flags: Flags,
            sequence: u32,
            acknowledgement: u32,
            window: u16,
            mss: Option<u16>,
            payload: &[u8],
        ) -> Vec<u8> {
            let mut bytes = Vec::new();
            tcp::encode(
                PEER,
                LOCAL,
                &SegmentSpec {
                    source_port: peer_port,
                    destination_port: LISTEN_PORT,
                    sequence,
                    acknowledgement,
                    flags,
                    window,
                    mss,
                    payload,
                },
                &mut bytes,
            )
            .expect("encode");
            bytes
        }
    }

    struct Seen {
        source_port: u16,
        destination_port: u16,
        sequence: u32,
        acknowledgement: u32,
        flags: Flags,
        window: u16,
        mss: Option<u16>,
        payload: Vec<u8>,
    }

    #[test]
    fn three_way_handshake_and_generator_isn() {
        let mut harness = Harness::new();
        let id = harness.connect(1, 0);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        let syn = &segments[0];
        assert_eq!(syn.source_port, harness.port);
        assert_eq!(syn.destination_port, PEER_PORT);
        assert_eq!(syn.sequence, harness.isn);
        assert!(syn.flags.contains(Flags::SYN));
        assert!(!syn.flags.contains(Flags::ACK));
        assert_eq!(syn.mss, Some(MSS));
        assert_eq!(syn.window, BUFFER_BYTES as u16);
        let syn_ack = harness.peer(
            Flags::SYN | Flags::ACK,
            PEER_ISN,
            harness.isn.wrapping_add(1),
            PEER_WINDOW,
            Some(MSS),
            &[],
        );
        let notices = harness.core.on_segment(PEER, &syn_ack, 10);
        assert_eq!(notices, vec![Notice::Connected(id)]);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::ACK));
        assert!(!segments[0].flags.contains(Flags::SYN));
        assert_eq!(segments[0].sequence, harness.isn.wrapping_add(1));
        assert_eq!(segments[0].acknowledgement, PEER_ISN.wrapping_add(1));
        assert_eq!(harness.core.recv(id, 64), Some(Recv::Empty));
    }

    #[test]
    fn data_travels_both_ways_with_acks() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert_eq!(harness.core.send(id, b"hello", 100), Some(5));
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].payload.as_slice(), b"hello");
        assert_eq!(segments[0].sequence, harness.isn.wrapping_add(1));
        assert_eq!(segments[0].acknowledgement, PEER_ISN.wrapping_add(1));
        let notices =
            harness.deliver_peer(Flags::ACK, PEER_ISN + 1, harness.isn + 6, PEER_WINDOW, &[], 200);
        assert!(notices.is_empty());
        assert!(harness.received().is_empty());
        let notices = harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn + 6,
            PEER_WINDOW,
            b"world",
            300,
        );
        assert_eq!(notices, vec![Notice::Readable(id)]);
        let segments = harness.received();
        assert_eq!(segments[0].acknowledgement, PEER_ISN + 6);
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"world"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn lost_data_retransmits_on_the_backoff_and_aborts_after_the_fifth() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.send(id, b"ping", 0);
        harness.core.output();
        assert!(harness.core.tick(999).is_empty());
        assert!(harness.received().is_empty());
        harness.core.tick(1_000);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].payload.as_slice(), b"ping");
        assert_eq!(segments[0].sequence, harness.isn.wrapping_add(1));
        assert!(harness.core.tick(2_999).is_empty());
        harness.core.tick(3_000);
        assert_eq!(harness.received().len(), 1);
        harness.core.tick(7_000);
        assert_eq!(harness.received().len(), 1);
        harness.core.tick(15_000);
        assert_eq!(harness.received().len(), 1);
        harness.core.tick(23_000);
        assert_eq!(harness.received().len(), 1);
        let notices = harness.core.tick(31_000);
        assert_eq!(
            notices,
            vec![Notice::Closed {
                id,
                reason: CloseReason::Timeout
            }]
        );
        assert!(harness.received().is_empty());
        assert!(harness.core.recv(id, 64).is_none());
        let next = harness.connect(2, 31_000);
        assert_ne!(next, id);
    }

    #[test]
    fn lost_syn_retries_and_times_out() {
        let mut harness = Harness::new();
        let id = harness.connect(1, 0);
        harness.core.output();
        harness.core.tick(999);
        assert!(harness.received().is_empty());
        for at in [1_000u64, 3_000, 7_000, 15_000, 23_000] {
            harness.core.tick(at);
            let segments = harness.received();
            assert_eq!(segments.len(), 1, "one SYN at {at}");
            assert!(segments[0].flags.contains(Flags::SYN));
            assert_eq!(segments[0].sequence, harness.isn);
        }
        let notices = harness.core.tick(31_000);
        assert_eq!(
            notices,
            vec![Notice::Closed {
                id,
                reason: CloseReason::Timeout
            }]
        );
    }

    #[test]
    fn rst_in_syn_sent_is_refused() {
        let mut harness = Harness::new();
        let id = harness.connect(1, 0);
        harness.core.output();
        let rst = harness.peer(Flags::RST, 0, 0, 0, None, &[]);
        let notices = harness.core.on_segment(PEER, &rst, 10);
        assert_eq!(
            notices,
            vec![Notice::Closed {
                id,
                reason: CloseReason::Refused
            }]
        );
        assert!(harness.received().is_empty());
    }

    #[test]
    fn rst_when_established_is_reset() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.output();
        let rst = harness.peer(
            Flags::RST,
            PEER_ISN + 1,
            harness.isn.wrapping_add(1),
            0,
            None,
            &[],
        );
        let notices = harness.core.on_segment(PEER, &rst, 10);
        assert_eq!(
            notices,
            vec![Notice::Closed {
                id,
                reason: CloseReason::Reset
            }]
        );
    }

    #[test]
    fn peer_fin_delivers_eof_after_buffered_data() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn + 1,
            PEER_WINDOW,
            b"buffered",
            100,
        );
        harness.core.output();
        let fin_seq = PEER_ISN + 1 + b"buffered".len() as u32;
        let notices = harness.deliver_peer(
            Flags::FIN | Flags::ACK,
            fin_seq,
            harness.isn + 1,
            PEER_WINDOW,
            &[],
            200,
        );
        assert_eq!(notices, vec![Notice::Readable(id)]);
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"buffered"),
            other => panic!("{other:?}"),
        }
        assert_eq!(harness.core.recv(id, 64), Some(Recv::Eof));
    }

    #[test]
    fn data_and_fin_in_one_segment_deliver_both() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        let notices = harness.deliver_peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn + 1,
            PEER_WINDOW,
            b"last bytes",
            100,
        );
        assert_eq!(notices, vec![Notice::Readable(id)]);
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"last bytes"),
            other => panic!("{other:?}"),
        }
        assert_eq!(harness.core.recv(id, 64), Some(Recv::Eof));
        let segments = harness.received();
        assert!(!segments.is_empty());
        let last = &segments[segments.len() - 1];
        assert_eq!(
            last.acknowledgement,
            PEER_ISN + 1 + b"last bytes".len() as u32 + 1
        );
    }

    #[test]
    fn data_and_fin_on_a_detached_connection_still_reaches_time_wait() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert!(harness.core.close(id, 100));
        let segments = harness.received();
        assert!(segments[0].flags.contains(Flags::FIN));
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            200,
        );
        harness.core.output();
        let data_fin = harness.peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            None,
            b"tail",
        );
        let notices = harness.core.on_segment(PEER, &data_fin, 300);
        assert!(notices.is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(!segments[0].flags.contains(Flags::FIN));
        assert_eq!(segments[0].acknowledgement, PEER_ISN + 6);
        assert_eq!(harness.core.next_deadline(), Some(30_300));
        assert!(harness.core.recv(id, 64).is_none());
    }

    #[test]
    fn local_close_sends_fin_and_frees_the_slot_after_the_handshake() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert_eq!(harness.core.send(id, b"bye", 100), Some(3));
        harness.core.output();
        assert!(harness.core.close(id, 200));
        assert!(harness.received().is_empty());
        harness.deliver_peer(Flags::ACK, PEER_ISN + 1, harness.isn + 4, PEER_WINDOW, &[], 300);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::FIN));
        assert_eq!(segments[0].sequence, harness.isn.wrapping_add(4));
        let notices = harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(5),
            PEER_WINDOW,
            &[],
            400,
        );
        assert!(notices.is_empty());
        assert!(harness.received().is_empty());
        let fin = harness.peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(5),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &fin, 500);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(!segments[0].flags.contains(Flags::FIN));
        assert_eq!(segments[0].acknowledgement, PEER_ISN + 2);
        assert!(harness.core.send(id, b"x", 600).is_none());
        assert!(harness.core.recv(id, 64).is_none());
        assert!(!harness.core.close(id, 600));
    }

    #[test]
    fn time_wait_expires_at_thirty_seconds() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.close(id, 100);
        let segments = harness.received();
        assert!(segments[0].flags.contains(Flags::FIN));
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            200,
        );
        harness.core.output();
        let fin = harness.peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &fin, 300);
        harness.core.output();
        assert_eq!(harness.core.owner_of(id), Some(1));
        assert!(harness.core.tick(30_299).is_empty());
        assert_eq!(harness.core.next_deadline(), Some(30_300));
        assert_eq!(harness.core.owner_of(id), Some(1));
        assert!(harness.core.tick(30_300).is_empty());
        assert_eq!(harness.core.next_deadline(), None);
        assert!(harness.core.recv(id, 64).is_none());
    }

    #[test]
    fn an_unattended_detached_fin_wait_two_has_the_idle_deadline() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert!(harness.core.close(id, 100));
        harness.core.set_attended(id, false, 100);
        let fin = harness.received();
        assert_eq!(fin.len(), 1);
        assert!(fin[0].flags.contains(Flags::FIN));
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            200,
        );
        harness.core.output();
        assert_eq!(harness.core.state_of(id.slot()), State::FinWait2);
        assert!(harness.core.slots[id.slot()].as_ref().expect("waiting").detached);
        assert_eq!(harness.core.next_deadline(), Some(300_100));
        assert!(harness.core.tick(300_099).is_empty());
        assert_eq!(
            harness.core.tick(300_100),
            vec![Notice::Closed {
                id,
                reason: CloseReason::Timeout,
            }]
        );
    }

    #[test]
    fn a_detached_fin_wait_two_survives_the_idle_reap_while_attended() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert!(harness.core.close(id, 100));
        let fin = harness.received();
        assert_eq!(fin.len(), 1);
        assert!(fin[0].flags.contains(Flags::FIN));
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            200,
        );
        harness.core.output();
        assert_eq!(harness.core.state_of(id.slot()), State::FinWait2);
        assert!(harness.core.slots[id.slot()].as_ref().expect("waiting").detached);
        harness.core.set_attended(id, true, 200);
        assert!(harness.core.tick(300_199).is_empty());
        assert!(harness.core.tick(300_200).is_empty());
        assert_eq!(harness.core.owner_of(id), Some(1));
        assert_eq!(harness.core.state_of(id.slot()), State::FinWait2);
        harness.core.set_attended(id, false, 300_200);
        assert!(harness.core.tick(600_199).is_empty());
        assert_eq!(
            harness.core.tick(600_200),
            vec![Notice::Closed {
                id,
                reason: CloseReason::Timeout,
            }]
        );
    }

    #[test]
    fn a_passive_close_frees_its_slot_on_the_ack_of_its_fin() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.output();
        let notices = harness.deliver_peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(1),
            PEER_WINDOW,
            &[],
            100,
        );
        assert_eq!(notices, vec![Notice::Readable(id)]);
        harness.core.output();
        assert!(harness.core.close(id, 200));
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::FIN));
        let notices = harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 2,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            300,
        );
        assert!(notices.is_empty());
        harness.core.output();
        assert_eq!(harness.core.owner_of(id), None);
        assert_eq!(harness.core.next_deadline(), None);
        assert!(harness.core.recv(id, 64).is_none());
        assert!(!harness.core.close(id, 400));
    }

    #[test]
    fn a_simultaneous_close_reaches_time_wait() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.output();
        assert!(harness.core.close(id, 100));
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::FIN));
        harness.deliver_peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(1),
            PEER_WINDOW,
            &[],
            200,
        );
        harness.core.output();
        assert_eq!(harness.core.owner_of(id), Some(1));
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 2,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            300,
        );
        let acks = harness.received();
        assert_eq!(acks.len(), 1);
        assert!(acks[0].flags.contains(Flags::ACK));
        assert!(!acks[0].flags.contains(Flags::FIN));
        assert_eq!(harness.core.owner_of(id), Some(1));
        assert_eq!(harness.core.next_deadline(), Some(30_300));
        assert!(harness.core.tick(30_299).is_empty());
        assert_eq!(harness.core.owner_of(id), Some(1));
        assert!(harness.core.tick(30_300).is_empty());
        assert_eq!(harness.core.owner_of(id), None);
        assert_eq!(harness.core.next_deadline(), None);
    }

    #[test]
    fn a_syn_on_a_time_wait_four_tuple_reuses_the_slot() {
        let mut harness = Harness::new();
        let listener = harness.listen(2, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let first_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            first_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        let notices = harness.core.on_segment(PEER, &final_ack, 20);
        let first = match notices.as_slice() {
            [Notice::Enqueued { id, .. }] => *id,
            other => panic!("unexpected notices: {other:?}"),
        };
        assert_eq!(harness.core.accept(listener, 20), Some(first));
        assert!(harness.core.close(first, 100));
        let fin = harness.received();
        assert!(fin[0].flags.contains(Flags::FIN));
        let fin_seq = fin[0].sequence;
        harness.core.output();
        harness.core.on_segment(
            PEER,
            &harness.listen_peer(1_234, Flags::FIN, 5_001, first_isn.wrapping_add(1), PEER_WINDOW, None, &[]),
            200,
        );
        harness.core.output();
        harness.core.on_segment(
            PEER,
            &harness.listen_peer(1_234, Flags::ACK, 5_002, fin_seq.wrapping_add(1), PEER_WINDOW, None, &[]),
            300,
        );
        harness.core.output();
        assert!(harness.core.next_deadline().is_some());
        assert_eq!(harness.core.owner_of(first), Some(2));
        let reuse = harness.peer_syn(1_234, LISTEN_PORT, 6_000);
        assert!(harness.core.on_segment(PEER, &reuse, 400).is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::SYN));
        assert!(segments[0].flags.contains(Flags::ACK));
        assert_eq!(segments[0].source_port, LISTEN_PORT);
        assert_eq!(segments[0].destination_port, 1_234);
        assert_eq!(harness.core.owner_of(first), None);
        assert_eq!(harness.core.recv(first, 64), None);
        assert!(!harness.core.close(first, 500));
        let second_isn = segments[0].sequence;
        let notices = harness.core.on_segment(
            PEER,
            &harness.listen_peer(
                1_234,
                Flags::ACK,
                6_001,
                second_isn.wrapping_add(1),
                PEER_WINDOW,
                None,
                &[],
            ),
            500,
        );
        let second = match notices.as_slice() {
            [Notice::Enqueued { listener: queued, id }] if *queued == listener => *id,
            other => panic!("unexpected notices: {other:?}"),
        };
        assert_eq!(harness.core.accept(listener, 500), Some(second));
        assert_ne!(second, first);
    }

    #[test]
    fn a_bare_syn_on_an_outbound_time_wait_draws_nothing_and_keeps_the_slot() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.close(id, 100);
        let segments = harness.received();
        assert!(segments[0].flags.contains(Flags::FIN));
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            200,
        );
        harness.core.output();
        harness.deliver_peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN + 1,
            harness.isn.wrapping_add(2),
            PEER_WINDOW,
            &[],
            300,
        );
        harness.core.output();
        assert_eq!(harness.core.next_deadline(), Some(30_300));
        let syn = harness.peer(Flags::SYN, PEER_ISN + 100, 0, PEER_WINDOW, Some(MSS), &[]);
        assert!(harness.core.on_segment(PEER, &syn, 400).is_empty());
        assert!(harness.received().is_empty());
        assert_eq!(harness.core.owner_of(id), Some(1));
        assert_eq!(harness.core.next_deadline(), Some(30_300));
    }

    #[test]
    fn a_full_table_evicts_the_oldest_time_wait_first() {
        let mut harness = Harness::new();
        let mut ids = Vec::new();
        for index in 0..MAX_CONNECTIONS as u64 {
            ids.push(harness.establish_to(1, 100 + index * 10));
        }
        for id in &ids {
            assert!(harness.core.close(*id, 1_000));
        }
        let fins = harness.received();
        assert_eq!(fins.len(), MAX_CONNECTIONS);
        for (index, fin) in fins.iter().enumerate() {
            assert!(fin.flags.contains(Flags::FIN));
            harness.core.on_segment(
                PEER,
                &harness.from_peer_to(
                    fin.source_port,
                    PEER_PORT,
                    Flags::FIN | Flags::ACK,
                    PEER_ISN + 1,
                    fin.sequence.wrapping_add(1),
                    PEER_WINDOW,
                    None,
                    &[],
                ),
                2_000 + index as u64 * 10,
            );
        }
        harness.core.output();
        assert_eq!(harness.core.next_deadline(), Some(32_000));
        assert!(harness.core.connect(1, PEER, PEER_PORT, 5_000).is_ok());
        assert_eq!(harness.core.owner_of(ids[0]), None);
        assert_eq!(harness.core.recv(ids[0], 64), None);
        for id in &ids[1..] {
            assert_eq!(harness.core.owner_of(*id), Some(1));
        }
    }

    #[test]
    fn eviction_never_touches_a_state_other_than_time_wait() {
        let mut harness = Harness::new();
        let mut live = Vec::new();
        for index in 0..(MAX_CONNECTIONS as u64 - 1) {
            live.push(harness.establish_to(1, 100 + index * 10));
        }
        let waiting = harness.establish_to(1, 200);
        assert!(harness.core.close(waiting, 1_000));
        let fin = harness.received();
        assert!(fin[0].flags.contains(Flags::FIN));
        harness.core.on_segment(
            PEER,
            &harness.from_peer_to(
                fin[0].source_port,
                PEER_PORT,
                Flags::FIN | Flags::ACK,
                PEER_ISN + 1,
                fin[0].sequence.wrapping_add(1),
                PEER_WINDOW,
                None,
                &[],
            ),
            2_000,
        );
        harness.core.output();
        assert!(harness.core.connect(1, PEER, PEER_PORT, 5_000).is_ok());
        assert_eq!(harness.core.owner_of(waiting), None);
        for id in &live {
            assert_eq!(harness.core.owner_of(*id), Some(1));
        }
    }

    #[test]
    fn conn_ids_carry_the_slot_and_generation_without_touching_the_listener_bit() {
        assert_eq!(CONN_SLOT_BITS, MAX_CONNECTIONS.ilog2());
        assert_eq!(CONN_GENERATION_MASK, (1 << 26) - 1);
        for slot in 0..MAX_CONNECTIONS {
            let id = ConnId::from_parts(u32::MAX, slot);
            assert_eq!(id.slot(), slot);
            assert_eq!(id.generation(), CONN_GENERATION_MASK);
            assert_eq!(id.bits() & tcp_protocol::wire::LISTENER_BIT, 0);
        }
        let wrapped = ConnId::from_parts(CONN_GENERATION_MASK + 1, 7);
        assert_eq!(wrapped.slot(), 7);
        assert_eq!(ConnId::from_bits(wrapped.bits()).bits(), wrapped.bits());
    }

    #[test]
    fn out_of_order_segment_is_dropped_and_duplicate_acked() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.output();
        let notices = harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 11,
            harness.isn + 1,
            PEER_WINDOW,
            b"gap",
            100,
        );
        assert!(notices.is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].acknowledgement, PEER_ISN + 1);
        assert_eq!(harness.core.recv(id, 64), Some(Recv::Empty));
    }

    #[test]
    fn overlapping_retransmission_is_trimmed() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn + 1,
            PEER_WINDOW,
            b"ABC",
            100,
        );
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"ABC"),
            other => panic!("{other:?}"),
        }
        harness.core.output();
        let notices = harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 2,
            harness.isn + 1,
            PEER_WINDOW,
            b"WXY",
            200,
        );
        assert_eq!(notices, vec![Notice::Readable(id)]);
        let segments = harness.received();
        assert_eq!(segments[0].acknowledgement, PEER_ISN + 5);
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"Y"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn receive_window_follows_the_buffer() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.output();
        let payload = [7u8; 1_460];
        for chunk in 0..5 {
            harness.deliver_peer(
                Flags::ACK,
                PEER_ISN + 1 + chunk * 1_460,
                harness.isn + 1,
                PEER_WINDOW,
                &payload,
                100,
            );
        }
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1 + 5 * 1_460,
            harness.isn + 1,
            PEER_WINDOW,
            &payload[..892],
            200,
        );
        let segments = harness.received();
        assert_eq!(segments.len(), 6);
        assert_eq!(segments[0].window, (BUFFER_BYTES - 1_460) as u16);
        assert_eq!(segments[5].window, 0);
        assert_eq!(
            harness.core.recv(id, BUFFER_BYTES),
            Some(Recv::Data(vec![7u8; BUFFER_BYTES]))
        );
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1 + BUFFER_BYTES as u32,
            harness.isn + 1,
            PEER_WINDOW,
            b"more",
            300,
        );
        let segments = harness.received();
        assert_eq!(segments[0].window, (BUFFER_BYTES - 4) as u16);
    }

    #[test]
    fn zero_window_is_probed() {
        let mut harness = Harness::new();
        let id = harness.connect(1, 0);
        harness.core.output();
        let syn_ack = harness.peer(
            Flags::SYN | Flags::ACK,
            PEER_ISN,
            harness.isn.wrapping_add(1),
            0,
            Some(MSS),
            &[],
        );
        harness.core.on_segment(PEER, &syn_ack, 10);
        harness.core.output();
        assert_eq!(harness.core.send(id, b"data", 100), Some(4));
        assert!(harness.received().is_empty());
        harness.core.tick(1_100);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::ACK));
        assert!(!segments[0].flags.contains(Flags::FIN));
        assert_eq!(segments[0].sequence, harness.isn);
        assert!(segments[0].payload.is_empty());
    }

    #[test]
    fn the_peer_window_tracks_every_accepted_segment() {
        let mut harness = Harness::new();
        let id = harness.connect(1, 0);
        harness.core.output();
        let syn_ack = harness.peer(
            Flags::SYN | Flags::ACK,
            PEER_ISN,
            harness.isn.wrapping_add(1),
            64,
            Some(MSS),
            &[],
        );
        harness.core.on_segment(PEER, &syn_ack, 10);
        harness.core.output();
        assert_eq!(harness.core.send(id, &[7u8; 1_000], 100), Some(1_000));
        let mut sent: usize = 0;
        sent += harness
            .received()
            .iter()
            .map(|segment| segment.payload.len())
            .sum::<usize>();
        assert_eq!(sent, 64);
        harness.deliver_peer(
            Flags::ACK,
            PEER_ISN + 1,
            harness.isn + 1,
            PEER_WINDOW,
            &[],
            200,
        );
        sent += harness
            .received()
            .iter()
            .map(|segment| segment.payload.len())
            .sum::<usize>();
        assert_eq!(sent, 1_000);
    }

    #[test]
    fn a_send_larger_than_the_buffer_is_partially_accepted() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert_eq!(harness.core.send(id, &[9u8; 10_000], 100), Some(BUFFER_BYTES));
        assert_eq!(harness.core.send(id, &[1u8; 10], 200), Some(0));
    }

    #[test]
    fn a_segment_for_an_unknown_four_tuple_draws_a_rst() {
        let mut harness = Harness::new();
        let bytes = harness.from_peer(1_234, Flags::ACK, 500, 777, PEER_WINDOW, None, b"hey");
        let notices = harness.core.on_segment(PEER, &bytes, 10);
        assert!(notices.is_empty());
        let outputs = harness.core.output();
        let rst = tcp::decode(LOCAL, PEER, &outputs[0].1).expect("rst");
        assert_eq!(rst.flags, Flags::RST);
        assert_eq!(rst.sequence, 777);
        assert_eq!(rst.destination_port, 1_234);
        assert_eq!(rst.acknowledgement, 503);
        assert!(rst.payload.is_empty());
    }

    #[test]
    fn an_unknown_segment_without_ack_draws_a_rst_with_zero_sequence() {
        let mut harness = Harness::new();
        let bytes = harness.from_peer(1_234, Flags::SYN, 500, 0, PEER_WINDOW, None, &[]);
        let notices = harness.core.on_segment(PEER, &bytes, 10);
        assert!(notices.is_empty());
        let outputs = harness.core.output();
        let rst = tcp::decode(LOCAL, PEER, &outputs[0].1).expect("rst");
        assert_eq!(rst.flags, Flags::RST | Flags::ACK);
        assert_eq!(rst.sequence, 0);
        assert_eq!(rst.destination_port, 1_234);
        assert!(rst.payload.is_empty());
    }

    #[test]
    fn a_syn_ack_for_an_unknown_four_tuple_draws_a_rst() {
        let mut harness = Harness::new();
        let bytes =
            harness.from_peer(1_234, Flags::SYN | Flags::ACK, 500, 777, PEER_WINDOW, None, &[]);
        let notices = harness.core.on_segment(PEER, &bytes, 10);
        assert!(notices.is_empty());
        let outputs = harness.core.output();
        let rst = tcp::decode(LOCAL, PEER, &outputs[0].1).expect("rst");
        assert_eq!(rst.flags, Flags::RST);
        assert_eq!(rst.sequence, 777);
        assert_eq!(rst.destination_port, 1_234);
        assert_eq!(rst.acknowledgement, 501);
        assert!(rst.payload.is_empty());
    }

    #[test]
    fn a_repeated_syn_ack_after_the_handshake_is_ignored() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        harness.core.output();
        let syn_ack = harness.peer(
            Flags::SYN | Flags::ACK,
            PEER_ISN,
            harness.isn.wrapping_add(1),
            PEER_WINDOW,
            Some(MSS),
            &[],
        );
        let notices = harness.core.on_segment(PEER, &syn_ack, 10);
        assert!(notices.is_empty());
        assert!(harness.received().is_empty());
        assert_eq!(harness.core.send(id, b"still here", 20), Some(10));
    }

    #[test]
    fn listen_answers_a_bare_syn_with_a_syn_ack_and_accept_answers_the_final_ack() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        assert!(harness.core.on_segment(PEER, &syn, 10).is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::SYN));
        assert!(segments[0].flags.contains(Flags::ACK));
        assert_eq!(segments[0].source_port, LISTEN_PORT);
        assert_eq!(segments[0].destination_port, 1_234);
        assert_eq!(segments[0].acknowledgement, 5_001);
        assert_eq!(segments[0].window, BUFFER_BYTES as u16);
        assert_eq!(segments[0].mss, Some(MSS));
        let our_isn = segments[0].sequence;
        let final_ack =
            harness.listen_peer(1_234, Flags::ACK, 5_001, our_isn.wrapping_add(1), PEER_WINDOW, None, &[]);
        let notices = harness.core.on_segment(PEER, &final_ack, 20);
        let id = match notices.as_slice() {
            [Notice::Enqueued {
                listener: queued, id,
            }] if *queued == listener => *id,
            other => panic!("unexpected notices: {other:?}"),
        };
        assert!(harness.received().is_empty());
        assert_eq!(harness.core.accept(listener, 20), Some(id));
        assert_eq!(harness.core.recv(id, 64), Some(Recv::Empty));
        assert_eq!(harness.core.accept(listener, 25), None);
        assert_eq!(harness.core.send(id, b"hi", 30), Some(2));
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].payload.as_slice(), b"hi");
        assert_eq!(segments[0].source_port, LISTEN_PORT);
    }

    #[test]
    fn data_on_the_final_ack_is_delivered_to_the_accepted_connection() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            b"hello",
        );
        let notices = harness.core.on_segment(PEER, &final_ack, 20);
        let id = match notices.as_slice() {
            [Notice::Enqueued { id: queued, .. }, Notice::Readable(readable)]
                if queued == readable =>
            {
                *readable
            }
            _ => panic!("unexpected notices: {notices:?}"),
        };
        assert_eq!(harness.core.accept(listener, 20), Some(id));
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"hello"),
            other => panic!("{other:?}"),
        }
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].acknowledgement, 5_006);
    }

    #[test]
    fn a_lost_syn_ack_retransmits_on_the_backoff_and_the_slot_is_freed() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 0);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        assert!(harness.core.tick(999).is_empty());
        assert!(harness.received().is_empty());
        for at in [1_000u64, 3_000, 7_000, 15_000, 23_000] {
            harness.core.tick(at);
            let segments = harness.received();
            assert_eq!(segments.len(), 1, "one SYN-ACK at {at}");
            assert!(segments[0].flags.contains(Flags::SYN));
            assert!(segments[0].flags.contains(Flags::ACK));
            assert_eq!(segments[0].sequence, our_isn);
            assert_eq!(segments[0].acknowledgement, 5_001);
        }
        let renewed = harness.listen(1, LISTEN_PORT, 25_000);
        assert_eq!(renewed, listener);
        let notices = harness.core.tick(31_000);
        assert!(matches!(
            notices.as_slice(),
            [Notice::Closed {
                reason: CloseReason::Timeout,
                ..
            }]
        ));
        assert!(harness.received().is_empty());
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        assert!(harness.core.on_segment(PEER, &syn, 31_500).is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::SYN));
        assert!(segments[0].flags.contains(Flags::ACK));
        assert_eq!(segments[0].destination_port, 1_235);
    }

    #[test]
    fn a_rst_during_the_handshake_frees_the_syn_received_slot() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let rst = harness.listen_peer(1_234, Flags::RST, 0, our_isn.wrapping_add(1), 0, None, &[]);
        let notices = harness.core.on_segment(PEER, &rst, 20);
        assert!(matches!(
            notices.as_slice(),
            [Notice::Closed {
                reason: CloseReason::Reset,
                ..
            }]
        ));
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        assert!(harness.core.on_segment(PEER, &syn, 30).is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert!(segments[0].flags.contains(Flags::SYN));
        assert!(segments[0].flags.contains(Flags::ACK));
        assert_eq!(segments[0].destination_port, 1_235);
        assert!(harness.core.accept(listener, 30).is_none());
    }

    #[test]
    fn a_seventeenth_pending_syn_is_ignored() {
        let mut harness = Harness::new();
        harness.listen(1, LISTEN_PORT, 0);
        for peer_port in 1_234u16..=1_249 {
            let syn = harness.peer_syn(peer_port, LISTEN_PORT, 5_000);
            assert!(harness.core.on_segment(PEER, &syn, 10).is_empty());
        }
        let segments = harness.received();
        assert_eq!(segments.len(), 16);
        for (index, segment) in segments.iter().enumerate() {
            assert_eq!(segment.destination_port, 1_234 + index as u16);
            assert!(segment.flags.contains(Flags::SYN));
            assert!(segment.flags.contains(Flags::ACK));
        }
        let syn = harness.peer_syn(1_250, LISTEN_PORT, 7_000);
        assert!(harness.core.on_segment(PEER, &syn, 20).is_empty());
        assert!(harness.received().is_empty());
    }

    #[test]
    fn a_reset_frees_its_queued_slot_from_the_backlog() {
        let mut harness = Harness::new();
        harness.listen(1, LISTEN_PORT, 0);
        let mut isns = Vec::new();
        for peer_port in [1_234u16, 1_235, 1_236, 1_237] {
            let syn = harness.peer_syn(peer_port, LISTEN_PORT, 5_000);
            harness.core.on_segment(PEER, &syn, 10);
            let segments = harness.received();
            assert_eq!(segments.len(), 1);
            isns.push(segments[0].sequence);
            harness.core.output();
            let final_ack = harness.listen_peer(
                peer_port,
                Flags::ACK,
                5_001,
                segments[0].sequence.wrapping_add(1),
                PEER_WINDOW,
                None,
                &[],
            );
            harness.core.on_segment(PEER, &final_ack, 20);
            harness.core.output();
        }
        for (index, our_isn) in isns.iter().enumerate() {
            let peer_port = 1_234 + index as u16;
            let rst = harness.listen_peer(
                peer_port,
                Flags::RST,
                5_001,
                our_isn.wrapping_add(1),
                PEER_WINDOW,
                None,
                &[],
            );
            harness.core.on_segment(PEER, &rst, 30);
        }
        harness.core.output();
        let syn = harness.peer_syn(1_238, LISTEN_PORT, 7_000);
        harness.core.on_segment(PEER, &syn, 40);
        let segments = harness.received();
        assert_eq!(
            segments.len(),
            1,
            "the reset peers still held backlog slots"
        );
        assert!(segments[0].flags.contains(Flags::SYN));
        assert!(segments[0].flags.contains(Flags::ACK));
    }

    #[test]
    fn a_syn_with_no_free_slot_is_ignored() {
        let mut harness = Harness::new();
        harness.listen(1, LISTEN_PORT, 0);
        for peer_port in [1_234u16, 1_235] {
            let syn = harness.peer_syn(peer_port, LISTEN_PORT, 5_000);
            harness.core.on_segment(PEER, &syn, 10);
        }
        harness.core.output();
        for owner in 2..32 {
            harness.connect(owner, 10);
            harness.core.output();
        }
        let syn = harness.peer_syn(1_236, LISTEN_PORT, 6_000);
        assert!(harness.core.on_segment(PEER, &syn, 20).is_empty());
        assert!(harness.received().is_empty());
    }

    #[test]
    fn abort_owner_resets_the_listeners_pending_and_queued_slots() {
        let mut harness = Harness::new();
        harness.listen(1, LISTEN_PORT, 0);
        harness.listen(2, OTHER_LISTEN_PORT, 0);
        let pending_syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &pending_syn, 10);
        let queued_syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &queued_syn, 11);
        let segments = harness.received();
        assert_eq!(segments.len(), 2);
        let queued_isn = segments[1].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            queued_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        let notices = harness.core.on_segment(PEER, &final_ack, 20);
        assert!(matches!(notices.as_slice(), [Notice::Enqueued { .. }]));
        harness.core.output();
        let notices = harness.core.abort_owner(1);
        assert!(notices.is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 2);
        for (index, segment) in segments.iter().enumerate() {
            assert_eq!(segment.flags, Flags::RST);
            assert_eq!(segment.destination_port, if index == 0 { 1_235 } else { 1_234 });
        }
        let syn = harness.peer_syn(1_236, LISTEN_PORT, 7_000);
        harness.core.on_segment(PEER, &syn, 30);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].flags, Flags::RST | Flags::ACK);
        assert_eq!(segments[0].sequence, 0);
        let other_syn = harness.peer_syn(1_237, OTHER_LISTEN_PORT, 8_000);
        assert!(harness.core.on_segment(PEER, &other_syn, 40).is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].source_port, OTHER_LISTEN_PORT);
        assert!(segments[0].flags.contains(Flags::SYN));
        assert!(segments[0].flags.contains(Flags::ACK));
    }

    #[test]
    fn a_listener_lease_expires_and_resets_its_queued_connection() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 20);
        harness.core.output();
        assert_eq!(harness.core.next_deadline(), Some(30_000));
        assert!(harness.core.tick(29_999).is_empty());
        assert!(harness.received().is_empty());
        let notices = harness.core.tick(30_000);
        assert!(notices.is_empty());
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].flags, Flags::RST);
        assert_eq!(segments[0].destination_port, 1_234);
        assert_eq!(harness.core.accept(listener, 30_000), None);
        assert_eq!(harness.core.next_deadline(), None);
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 30_100);
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].flags, Flags::RST | Flags::ACK);
        assert_eq!(segments[0].sequence, 0);
    }

    #[test]
    fn accept_renews_the_lease() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 20);
        harness.core.output();
        let id = harness.core.accept(listener, 29_000).expect("accepted");
        assert_eq!(harness.core.next_deadline(), Some(59_000));
        assert!(harness.core.tick(30_000).is_empty());
        assert!(harness.received().is_empty());
        assert!(harness.core.recv(id, 64).is_some());
    }

    #[test]
    fn a_held_connection_keeps_the_lease_alive() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let first_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            first_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 20);
        harness.core.output();
        let first = harness.core.accept(listener, 20).expect("accepted");
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 25);
        let second_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            second_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 26);
        harness.core.output();
        assert!(harness.core.tick(50_100).is_empty());
        assert!(
            harness.received().is_empty(),
            "the held first connection must keep the queued peer alive"
        );
        let second = harness
            .core
            .accept(listener, 50_200)
            .expect("the queued peer survived");
        assert_ne!(first, second);
    }

    #[test]
    fn a_closewait_connection_still_holds_the_lease() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 0);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 1);
        harness.core.output();
        let first = harness.core.accept(listener, 1).expect("accepted");
        let peer_fin = harness.listen_peer(
            1_234,
            Flags::FIN | Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &peer_fin, 2);
        harness.core.output();
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 3);
        let second_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            second_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 4);
        harness.core.output();
        assert!(harness.core.tick(31_000).is_empty());
        assert!(
            harness.received().is_empty(),
            "a CloseWait connection the program did not close must keep the queued peer alive"
        );
        assert!(
            harness.core.send(first, b"still serving", 31_100).is_some(),
            "the program still serves the CloseWait connection"
        );
        harness.core.output();
        let second = harness
            .core
            .accept(listener, 31_200)
            .expect("the queued peer survived the peer's FIN");
        assert_ne!(first, second);
    }

    #[test]
    fn closing_a_held_connection_gives_the_listener_a_full_lease() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 5);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 6);
        harness.core.output();
        let first = harness.core.accept(listener, 6).expect("accepted");
        assert!(harness.core.tick(30_000).is_empty());
        harness.core.output();
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 50);
        let second_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            second_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 51);
        harness.core.output();
        assert!(harness.core.close(first, 59_990));
        harness.core.output();
        assert!(
            harness.core.tick(60_100).is_empty(),
            "the close must have renewed the lease past the old expiry"
        );
        assert!(
            harness.received().is_empty(),
            "a renewed listener RSTs nothing at the old expiry"
        );
        let second = harness
            .core
            .accept(listener, 60_200)
            .expect("the listener survived the close-to-accept gap");
        assert_ne!(first, second);
    }

    #[test]
    fn aborting_an_established_connection_emits_a_reset() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        assert!(harness.core.abort(id, 10).is_some());
        let reset = harness.received();
        assert_eq!(reset.len(), 1);
        assert!(reset[0].flags.contains(Flags::RST));
        assert!(harness.core.owner_of(id).is_none());
    }

    #[test]
    fn aborting_a_held_connection_gives_the_listener_a_full_lease() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 5);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 6);
        harness.core.output();
        let first = harness.core.accept(listener, 6).expect("accepted");
        assert!(harness.core.tick(30_000).is_empty());
        harness.core.output();
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 50);
        let second_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            second_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 51);
        harness.core.output();
        assert!(harness.core.abort(first, 59_990).is_some());
        harness.core.output();
        assert!(
            harness.core.tick(60_100).is_empty(),
            "the abort must have renewed the lease past the old expiry"
        );
        assert!(
            harness.received().is_empty(),
            "a renewed listener RSTs nothing at the old expiry"
        );
        let second = harness
            .core
            .accept(listener, 60_200)
            .expect("the listener survived the abort-to-accept gap");
        assert_ne!(first, second);
    }

    #[test]
    fn a_peer_reset_of_a_held_connection_gives_the_listener_a_full_lease() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 5);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 6);
        harness.core.output();
        let first = harness.core.accept(listener, 6).expect("accepted");
        assert!(harness.core.tick(30_000).is_empty());
        harness.core.output();
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 50);
        let second_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            second_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 51);
        harness.core.output();
        let rst = harness.listen_peer(
            1_234,
            Flags::RST,
            5_001,
            our_isn.wrapping_add(1),
            0,
            None,
            &[],
        );
        assert_eq!(
            harness.core.on_segment(PEER, &rst, 59_990),
            vec![Notice::Closed {
                id: first,
                reason: CloseReason::Reset
            }]
        );
        harness.core.output();
        assert!(
            harness.core.tick(60_100).is_empty(),
            "the reset must have renewed the lease past the old expiry"
        );
        assert!(
            harness.received().is_empty(),
            "a renewed listener RSTs nothing at the old expiry"
        );
        let second = harness
            .core
            .accept(listener, 60_200)
            .expect("the listener survived the reset-to-accept gap");
        assert_ne!(first, second);
    }

    #[test]
    fn a_held_connection_made_unreachable_gives_the_listener_a_full_lease() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 5);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 6);
        harness.core.output();
        let first = harness.core.accept(listener, 6).expect("accepted");
        assert!(harness.core.tick(30_000).is_empty());
        harness.core.output();
        assert_eq!(
            harness.core.on_unreachable(PEER, 59_990),
            vec![Notice::Closed {
                id: first,
                reason: CloseReason::Unreachable
            }]
        );
        harness.core.output();
        assert!(harness.core.tick(60_100).is_empty());
        harness.core.output();
        let syn = harness.peer_syn(1_235, LISTEN_PORT, 6_000);
        harness.core.on_segment(PEER, &syn, 60_200);
        let second_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_235,
            Flags::ACK,
            6_001,
            second_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 60_300);
        harness.core.output();
        let second = harness
            .core
            .accept(listener, 60_400)
            .expect("the listener survived the unreachable-to-accept gap");
        assert_ne!(first, second);
    }

    #[test]
    fn listen_refuses_a_port_in_use() {
        let mut harness = Harness::new();
        harness.connect(9, 0);
        let used_port = harness.received()[0].source_port;
        assert_eq!(
            harness.core.listen(1, used_port, 0),
            Err(ListenError::PortInUse)
        );
    }

    #[test]
    fn a_closing_connection_does_not_own_its_port() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        let final_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &final_ack, 20);
        harness.core.output();
        let id = harness.core.accept(listener, 20).expect("accepted");
        harness.core.close(id, 30);
        assert!(harness.received()[0].flags.contains(Flags::FIN));
        harness.core.output();
        assert!(harness.core.close_listener(listener));
        let peer_ack = harness.listen_peer(
            1_234,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(2),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &peer_ack, 40);
        harness.core.output();
        let peer_fin = harness.listen_peer(
            1_234,
            Flags::FIN | Flags::ACK,
            5_001,
            our_isn.wrapping_add(2),
            PEER_WINDOW,
            None,
            &[],
        );
        harness.core.on_segment(PEER, &peer_fin, 50);
        harness.core.output();
        let reopened = harness.core.listen(2, LISTEN_PORT, 60);
        assert!(reopened.is_ok(), "a TIME_WAIT connection owns no port: {reopened:?}");
    }

    #[test]
    fn listen_renews_for_the_same_owner_and_refuses_a_second_owner() {
        let mut harness = Harness::new();
        let first = harness.listen(1, LISTEN_PORT, 0);
        assert_eq!(first, harness.listen(1, LISTEN_PORT, 10_000));
        assert_eq!(harness.core.next_deadline(), Some(40_000));
        assert_eq!(
            harness.core.listen(2, LISTEN_PORT, 0),
            Err(ListenError::PortInUse)
        );
    }

    #[test]
    fn the_fifth_listener_answers_too_many_listeners() {
        let mut harness = Harness::new();
        for port in [8_080u16, 8_081, 8_082, 8_083] {
            harness.listen(1, port, 0);
        }
        assert_eq!(
            harness.core.listen(1, 8_084, 0),
            Err(ListenError::TooManyListeners)
        );
    }

    #[test]
    fn listen_without_a_local_address_answers_not_configured() {
        let mut core = Core::new(Pcg32::new(42, 54));
        assert_eq!(core.listen(1, LISTEN_PORT, 0), Err(ListenError::NotConfigured));
    }

    #[test]
    fn a_repeated_syn_resends_the_syn_ack_without_taking_a_second_slot() {
        let mut harness = Harness::new();
        harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 0);
        let first = harness.received();
        assert_eq!(first.len(), 1);
        harness.core.on_segment(PEER, &syn, 5);
        let repeated = harness.received();
        assert_eq!(repeated.len(), 1);
        assert_eq!(repeated[0].sequence, first[0].sequence);
        assert_eq!(repeated[0].acknowledgement, first[0].acknowledgement);
        assert!(repeated[0].flags.contains(Flags::SYN));
        assert!(repeated[0].flags.contains(Flags::ACK));
        for peer_port in 1_235u16..=1_249 {
            let syn = harness.peer_syn(peer_port, LISTEN_PORT, 5_000);
            harness.core.on_segment(PEER, &syn, 10);
        }
        harness.core.output();
        let syn = harness.peer_syn(1_250, LISTEN_PORT, 7_000);
        assert!(harness.core.on_segment(PEER, &syn, 20).is_empty());
        assert!(harness.received().is_empty());
    }

    #[test]
    fn a_syn_ack_to_a_listening_port_still_draws_a_rst() {
        let mut harness = Harness::new();
        harness.listen(1, LISTEN_PORT, 0);
        let bytes = harness.listen_peer(1_234, Flags::SYN | Flags::ACK, 500, 777, PEER_WINDOW, None, &[]);
        let notices = harness.core.on_segment(PEER, &bytes, 10);
        assert!(notices.is_empty());
        let outputs = harness.core.output();
        let rst = tcp::decode(LOCAL, PEER, &outputs[0].1).expect("rst");
        assert_eq!(rst.flags, Flags::RST);
        assert_eq!(rst.sequence, 777);
        assert_eq!(rst.acknowledgement, 501);
        assert_eq!(rst.destination_port, 1_234);
    }

    #[test]
    fn close_listener_resets_its_pending_slot_and_a_second_close_fails() {
        let mut harness = Harness::new();
        let listener = harness.listen(1, LISTEN_PORT, 0);
        let syn = harness.peer_syn(1_234, LISTEN_PORT, 5_000);
        harness.core.on_segment(PEER, &syn, 10);
        let our_isn = harness.received()[0].sequence;
        harness.core.output();
        assert!(harness.core.close_listener(listener));
        let segments = harness.received();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].flags, Flags::RST);
        assert_eq!(segments[0].destination_port, 1_234);
        assert_eq!(segments[0].sequence, our_isn.wrapping_add(1));
        assert_eq!(segments[0].acknowledgement, 5_001);
        assert!(!harness.core.close_listener(listener));
    }

    #[test]
    fn no_connection_id_sets_the_listener_bit() {
        use tcp_protocol::wire::LISTENER_BIT;
        for generation in [0, 1, 2, 1_000, CONN_GENERATION_MASK] {
            for slot in 0..MAX_CONNECTIONS {
                let id = ConnId::from_parts(generation, slot);
                assert_eq!(id.bits() & LISTENER_BIT, 0);
                let back = ConnId::from_bits(id.bits());
                assert_eq!(back.slot(), slot);
                assert_eq!(back.generation(), generation & CONN_GENERATION_MASK);
            }
        }
        assert_eq!(
            ConnId::from_parts(CONN_GENERATION_MASK + 1, 0).bits(),
            ConnId::from_parts(0, 0).bits()
        );
    }

    #[test]
    fn no_listener_id_sets_the_listener_bit_before_the_server_adds_it() {
        use tcp_protocol::wire::LISTENER_BIT;
        for generation in [0, 1, 2, 1_000, LISTENER_GENERATION_MASK] {
            for slot in 0..MAX_LISTENERS {
                let id = ListenerId::from_parts(generation, slot);
                assert_eq!(id.bits() & LISTENER_BIT, 0);
                let back = ListenerId::from_bits(id.bits());
                assert_eq!(back.slot(), slot);
                assert_eq!(back.generation(), generation & LISTENER_GENERATION_MASK);
            }
        }
    }

    #[test]
    fn the_ninth_connect_answers_too_many_connections() {
        let mut core = Core::new(Pcg32::new(42, 54));
        assert_eq!(
            core.connect(1, PEER, PEER_PORT, 0),
            Err(ConnectError::NotConfigured)
        );
        core.set_local(Some(LOCAL), 0);
        for _ in 0..MAX_CONNECTIONS {
            assert!(core.connect(1, PEER, PEER_PORT, 0).is_ok());
            core.output();
        }
        assert_eq!(
            core.connect(1, PEER, PEER_PORT, 0),
            Err(ConnectError::TooManyConnections)
        );
    }

    #[test]
    fn port_selection_runs_sequentially_skips_in_use_and_wraps() {
        let mut probe = Pcg32::new(42, 54);
        let base = EPHEMERAL_BASE + probe.next_below(EPHEMERAL_SPAN as u32) as u16;
        let mut harness = Harness::new();
        assert_eq!(harness.port, base);
        harness.connect(1, 0);
        harness.core.output();
        harness.core.slots[1] = Some(Connection::new(
            99,
            harness.port.wrapping_add(1),
            PEER,
            PEER_PORT,
            0,
            0,
        ));
        harness.connect(2, 0);
        let segments = harness.received();
        assert_eq!(segments[0].source_port, harness.port.wrapping_add(2));
        harness.core.port_cursor = Some(u16::MAX);
        harness.core.slots[1] = Some(Connection::new(
            99,
            u16::MAX,
            PEER,
            PEER_PORT,
            0,
            0,
        ));
        harness.connect(3, 0);
        let segments = harness.received();
        assert_eq!(segments[0].source_port, EPHEMERAL_BASE);
    }

    #[test]
    fn set_local_to_a_new_address_aborts_every_connection() {
        let mut harness = Harness::new();
        let mut ids = Vec::new();
        for owner in 1..=MAX_CONNECTIONS as u32 {
            ids.push(harness.connect(owner, 0));
            harness.core.output();
        }
        assert!(harness.core.set_local(Some(LOCAL), 0).is_empty());
        let notices = harness.core.set_local(Some([10, 0, 0, 16]), 0);
        assert_eq!(notices.len(), MAX_CONNECTIONS);
        for (notice, expected) in notices.iter().zip(ids.iter()) {
            assert_eq!(
                *notice,
                Notice::Closed {
                    id: *expected,
                    reason: CloseReason::Reset
                }
            );
        }
        assert_eq!(harness.core.next_deadline(), None);
    }

    #[test]
    fn abort_owner_aborts_only_that_owners() {
        let mut harness = Harness::new();
        let mine = harness.connect(1, 0);
        harness.core.output();
        let theirs = harness.connect(2, 0);
        harness.core.output();
        let notices = harness.core.abort_owner(1);
        assert_eq!(
            notices,
            vec![Notice::Closed {
                id: mine,
                reason: CloseReason::Local
            }]
        );
        assert!(harness.core.recv(theirs, 64).is_some());
        assert!(harness.core.abort(theirs, 0).is_some());
        assert!(harness.core.abort(theirs, 0).is_none());
        assert!(harness.core.abort(mine, 0).is_none());
    }

    #[test]
    fn idle_reap_fires_at_300s_only_for_unattended_connections() {
        let mut harness = Harness::new();
        let lone = harness.connect(1, 0);
        harness.core.output();
        let busy = harness.connect(2, 0);
        harness.core.output();
        harness.core.set_attended(lone, false, 0);
        harness.core.set_attended(busy, true, 80_000);
        assert!(harness.core.tick(299_999).is_empty());
        let notices = harness.core.tick(300_000);
        assert_eq!(
            notices,
            vec![Notice::Closed {
                id: lone,
                reason: CloseReason::Timeout
            }]
        );
        assert!(harness.core.recv(busy, 64).is_some());
    }

    #[test]
    fn sequence_numbers_wrap_during_a_transfer() {
        let mut harness = Harness::new();
        let id = harness.establish(1, 0);
        {
            let connection = harness.core.slots[id.slot()].as_mut().expect("established");
            connection.send_una = 0xFFFF_FFF0;
            connection.send_nxt = 0xFFFF_FFF0;
            connection.rcv_nxt = 0xFFFF_FFF0;
        }
        assert_eq!(harness.core.send(id, &[0xFD, 0xFE, 0xFF], 100), Some(3));
        let segments = harness.received();
        assert_eq!(segments[0].sequence, 0xFFFF_FFF0);
        assert_eq!(segments[0].payload.as_slice(), &[0xFD, 0xFE, 0xFF]);
        harness.deliver_peer(Flags::ACK, 0xFFFF_FFF0, 0xFFFF_FFF3, PEER_WINDOW, &[], 200);
        harness.deliver_peer(Flags::ACK, 0xFFFF_FFF0, 0xFFFF_FFF3, PEER_WINDOW, b"wr", 300);
        let segments = harness.received();
        assert_eq!(segments[0].acknowledgement, 0xFFFF_FFF2);
        match harness.core.recv(id, 64) {
            Some(Recv::Data(bytes)) => assert_eq!(bytes, b"wr"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn next_deadline_tracks_the_earliest_timer() {
        let mut harness = Harness::new();
        let first = harness.connect(1, 0);
        harness.core.output();
        let second = harness.connect(2, 500);
        harness.core.output();
        assert_eq!(harness.core.next_deadline(), Some(1_000));
        harness.core.tick(1_000);
        assert_eq!(harness.core.next_deadline(), Some(1_500));
        harness.core.tick(1_500);
        assert_eq!(harness.core.next_deadline(), Some(3_000));
        assert!(harness.core.abort(first, 1_500).is_some());
        assert_eq!(harness.core.next_deadline(), Some(3_500));
        assert!(harness.core.abort(second, 1_500).is_some());
        assert_eq!(harness.core.next_deadline(), None);
    }
}
