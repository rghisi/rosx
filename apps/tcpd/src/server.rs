use alloc::vec;
use alloc::vec::Vec;
use ip_protocol::client::IpEvent;
use ip_protocol::wire::{IpError, Status};
use net_protocol::ipv4::PROTO_TCP;
use tcp_protocol::wire::{ErrCode, Reason, Reply, LISTENER_BIT};
use usrlib::random::Pcg32;

use crate::connection::CloseReason;
use crate::core::{ConnId, ConnectError, Core, ListenError, ListenerId, Notice, Recv};

const SEED_STREAM_MIX: u64 = 0x9E37_79B9_7F4A_7C15;

pub fn seed(now_ms: u64, mac: [u8; 6]) -> Pcg32 {
    let low = u32::from_le_bytes([mac[2], mac[3], mac[4], mac[5]]);
    let mac48 = u64::from_le_bytes([mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], 0, 0]);
    Pcg32::new(
        now_ms.wrapping_shl(32) | u64::from(low),
        mac48 ^ SEED_STREAM_MIX,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Bind,
    Reply {
        owner: u32,
        reply: Reply,
    },
    Data {
        owner: u32,
        conn: u32,
        payload: Vec<u8>,
    },
    AskStatus,
    Exit,
}

struct OwnerState {
    owner: u32,
    connect: Option<u32>,
    send: Vec<(u32, Vec<u8>)>,
    recv: Vec<(u32, u16)>,
    accept: Option<u32>,
    handed: Option<(u32, u32)>,
}

impl OwnerState {
    fn has_request(&self, conn: u32) -> bool {
        self.connect == Some(conn)
            || self.send.iter().any(|(pending, _)| *pending == conn)
            || self.recv.iter().any(|(pending, _)| *pending == conn)
    }
}

pub struct Server {
    core: Core,
    claimed: bool,
    connects: usize,
    status_seen: bool,
    owners: Vec<OwnerState>,
}

impl Server {
    pub fn new(now_ms: u64, mac: [u8; 6]) -> Server {
        Server {
            core: Core::new(seed(now_ms, mac)),
            claimed: false,
            connects: 0,
            status_seen: false,
            owners: Vec::new(),
        }
    }

    pub fn on_ip_event(&mut self, event: IpEvent, now_ms: u64) -> Vec<Action> {
        match event {
            IpEvent::Datagram {
                source,
                protocol,
                payload,
            } => {
                if protocol != PROTO_TCP {
                    return Vec::new();
                }
                let notices = self.core.on_segment(source, &payload, now_ms);
                self.apply(notices, now_ms)
            }
            IpEvent::Unreachable { destination, .. } => {
                let notices = self.core.on_unreachable(destination, now_ms);
                self.apply(notices, now_ms)
            }
            IpEvent::Ack => {
                if core::mem::replace(&mut self.claimed, true) {
                    Vec::new()
                } else {
                    vec![Action::Bind]
                }
            }
            IpEvent::Status(status) => self.on_status(&status, now_ms),
            IpEvent::Error(IpError::Claimed) => vec![Action::Exit],
            IpEvent::Error(_) => Vec::new(),
        }
    }

    pub fn on_connect(
        &mut self,
        owner: u32,
        address: [u8; 4],
        port: u16,
        now_ms: u64,
    ) -> Vec<Action> {
        if self.owner_state(owner).connect.is_some() {
            return vec![err_reply(owner, ErrCode::Busy, 0)];
        }
        match self.core.connect(owner, address, port, now_ms) {
            Ok(id) => {
                self.owner_state(owner).connect = Some(id.bits());
                self.connects += 1;
                self.sync_attended(owner, id.bits(), now_ms);
                vec![Action::AskStatus]
            }
            Err(ConnectError::NotConfigured) => vec![
                err_reply(owner, ErrCode::NotConfigured, 0),
                Action::AskStatus,
            ],
            Err(ConnectError::TooManyConnections) => {
                vec![err_reply(owner, ErrCode::TooManyConnections, 0)]
            }
        }
    }

    pub fn on_listen(&mut self, owner: u32, port: u16, now_ms: u64) -> Vec<Action> {
        match self.core.listen(owner, port, now_ms) {
            Ok(id) => vec![Action::Reply {
                owner,
                reply: Reply::Listening {
                    listener: id.bits() | LISTENER_BIT,
                },
            }],
            Err(ListenError::NotConfigured) => vec![
                err_reply(owner, ErrCode::NotConfigured, 0),
                Action::AskStatus,
            ],
            Err(ListenError::PortInUse) => vec![err_reply(owner, ErrCode::PortInUse, 0)],
            Err(ListenError::TooManyListeners) => {
                vec![err_reply(owner, ErrCode::TooManyConnections, 0)]
            }
        }
    }

    pub fn on_accept(&mut self, owner: u32, listener: u32, now_ms: u64) -> Vec<Action> {
        if listener & LISTENER_BIT == 0 {
            return vec![err_reply(owner, ErrCode::BadConnection, 0)];
        }
        let id = ListenerId::from_bits(listener & !LISTENER_BIT);
        if self.core.owner_of_listener(id) != Some(owner) {
            return vec![err_reply(owner, ErrCode::BadConnection, 0)];
        }
        if let Some(pending) = self.owner_state(owner).accept {
            let pending_id = ListenerId::from_bits(pending & !LISTENER_BIT);
            if self.core.owner_of_listener(pending_id) != Some(owner) {
                self.owner_state(owner).accept = None;
            } else if pending != listener {
                return vec![err_reply(owner, ErrCode::Busy, 0)];
            }
        }
        if self.owner_state(owner).handed.is_some_and(|(wire, _)| wire == listener) {
            self.owner_state(owner).handed = None;
            return Vec::new();
        }
        if let Some(conn) = self.core.accept(id, now_ms) {
            let (address, port) = self.core.peer_of(conn).expect("just enqueued");
            self.owner_state(owner).accept = None;
            self.owner_state(owner).handed = Some((listener, conn.bits()));
            self.sync_attended(owner, conn.bits(), now_ms);
            return vec![Action::Reply {
                owner,
                reply: Reply::Accepted {
                    conn: conn.bits(),
                    address,
                    port,
                },
            }];
        }
        self.owner_state(owner).accept = Some(listener);
        Vec::new()
    }

    pub fn on_share(&mut self, owner: u32, conn: u32, now_ms: u64) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        }
        let Some(ticket) = self.core.share(id, now_ms) else {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        };
        self.clear_handed(owner, conn);
        self.sync_attended(owner, conn, now_ms);
        vec![Action::Reply {
            owner,
            reply: Reply::Shared { conn, ticket },
        }]
    }

    pub fn on_adopt(
        &mut self,
        owner: u32,
        conn: u32,
        ticket: u32,
        now_ms: u64,
    ) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        let previous = self.core.owner_of(id);
        if !self.core.adopt(id, ticket, owner, now_ms) {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        }
        let mut actions = Vec::new();
        if let Some(previous) = previous {
            if let Some(index) = self
                .owners
                .iter()
                .position(|state| state.owner == previous)
            {
                actions.extend(self.complete_handoff_for_owner(index, conn));
            }
        }
        for state in &mut self.owners {
            if state.handed.is_some_and(|(_, handed)| handed == conn) {
                state.handed = None;
            }
        }
        actions.push(Action::Reply {
            owner,
            reply: Reply::Ack { conn },
        });
        self.sync_attended(owner, conn, now_ms);
        actions
    }

    pub fn on_send(
        &mut self,
        owner: u32,
        conn: u32,
        payload: Vec<u8>,
        now_ms: u64,
    ) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        }
        if self
            .owner_state(owner)
            .send
            .iter()
            .any(|(pending, _)| *pending == conn)
        {
            return vec![err_reply(owner, ErrCode::Busy, conn)];
        }
        self.clear_handed(owner, conn);
        match self.core.send(id, &payload, now_ms) {
            Some(accepted) if accepted > 0 => {
                self.sync_attended(owner, conn, now_ms);
                vec![Action::Reply {
                    owner,
                    reply: Reply::Sent {
                        conn,
                        accepted: accepted as u16,
                    },
                }]
            }
            Some(_) => {
                self.owner_state(owner).send.push((conn, payload));
                self.sync_attended(owner, conn, now_ms);
                Vec::new()
            }
            None => vec![err_reply(owner, ErrCode::BadConnection, conn)],
        }
    }

    pub fn on_recv(&mut self, owner: u32, conn: u32, max: u16, now_ms: u64) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        }
        if self
            .owner_state(owner)
            .recv
            .iter()
            .any(|(pending, _)| *pending == conn)
        {
            return vec![err_reply(owner, ErrCode::Busy, conn)];
        }
        self.clear_handed(owner, conn);
        match self.core.recv(id, max as usize) {
            Some(Recv::Data(payload)) => {
                self.sync_attended(owner, conn, now_ms);
                vec![Action::Data { owner, conn, payload }]
            }
            Some(Recv::Eof) => {
                self.sync_attended(owner, conn, now_ms);
                vec![Action::Reply {
                    owner,
                    reply: Reply::Data {
                        conn,
                        token: 0,
                        length: 0,
                    },
                }]
            }
            Some(Recv::Empty) => {
                self.owner_state(owner).recv.push((conn, max));
                self.sync_attended(owner, conn, now_ms);
                Vec::new()
            }
            None => vec![err_reply(owner, ErrCode::BadConnection, conn)],
        }
    }

    pub fn on_close(&mut self, owner: u32, conn: u32, now_ms: u64) -> Vec<Action> {
        if conn & LISTENER_BIT != 0 {
            return self.on_close_listener(owner, conn);
        }
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) || !self.core.close(id, now_ms) {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        }
        self.clear_handed(owner, conn);
        let mut actions = vec![Action::Reply {
            owner,
            reply: Reply::Ack { conn },
        }];
        actions.extend(self.complete(conn, Reason::Local));
        self.sync_attended(owner, conn, now_ms);
        actions
    }

    pub fn on_abort(&mut self, owner: u32, conn: u32, now_ms: u64) -> Vec<Action> {
        if conn & LISTENER_BIT != 0 {
            return self.on_close_listener(owner, conn);
        }
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) || self.core.abort(id, now_ms).is_none() {
            return vec![err_reply(owner, ErrCode::BadConnection, conn)];
        }
        self.clear_handed(owner, conn);
        let mut actions = vec![Action::Reply {
            owner,
            reply: Reply::Ack { conn },
        }];
        actions.extend(self.complete(conn, Reason::Local));
        self.sync_attended(owner, conn, now_ms);
        actions
    }

    fn on_close_listener(&mut self, owner: u32, listener: u32) -> Vec<Action> {
        let id = ListenerId::from_bits(listener & !LISTENER_BIT);
        if self.core.owner_of_listener(id) != Some(owner) || !self.core.close_listener(id) {
            return vec![err_reply(owner, ErrCode::BadConnection, 0)];
        }
        for state in &mut self.owners {
            if state.owner == owner {
                if state.accept == Some(listener) {
                    state.accept = None;
                }
                if state.handed.is_some_and(|(wire, _)| wire == listener) {
                    state.handed = None;
                }
            }
        }
        vec![Action::Reply {
            owner,
            reply: Reply::Ack { conn: listener },
        }]
    }

    pub fn on_timer(&mut self, now_ms: u64) -> Vec<Action> {
        let notices = self.core.tick(now_ms);
        let mut actions = self.apply(notices, now_ms);
        actions.push(Action::AskStatus);
        actions
    }

    pub fn fail_owner(&mut self, owner: u32) {
        self.core.abort_owner(owner);
        self.owners.retain(|state| state.owner != owner);
    }

    pub fn output(&mut self) -> Vec<([u8; 4], Vec<u8>)> {
        self.core.output()
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.core.next_deadline()
    }

    fn on_status(&mut self, status: &Status, now_ms: u64) -> Vec<Action> {
        if !self.status_seen && self.connects == 0 {
            self.core.reseed(seed(now_ms, status.mac));
        }
        self.status_seen = true;
        let local = if status.configured {
            Some(status.address)
        } else {
            None
        };
        let notices = self.core.set_local(local, now_ms);
        self.apply(notices, now_ms)
    }

    fn apply(&mut self, notices: Vec<Notice>, now_ms: u64) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut touched: Vec<(u32, u32)> = Vec::new();
        for notice in notices {
            match notice {
                Notice::Connected(id) => {
                    let bits = id.bits();
                    if let Some(index) =
                        self.owners.iter().position(|state| state.connect == Some(bits))
                    {
                        let owner = self.owners[index].owner;
                        self.owners[index].connect = None;
                        touched.push((owner, bits));
                        actions.push(Action::Reply {
                            owner,
                            reply: Reply::Connected { conn: bits },
                        });
                    }
                }
                Notice::Readable(id) => {
                    let bits = id.bits();
                    if let Some(index) = self.owners.iter().position(|state| {
                        state.recv.iter().any(|(pending, _)| *pending == bits)
                    }) {
                        let owner = self.owners[index].owner;
                        let max = self.owners[index]
                            .recv
                            .iter()
                            .find(|(pending, _)| *pending == bits)
                            .map_or(0, |(_, max)| *max)
                            .max(1);
                        self.owners[index]
                            .recv
                            .retain(|(pending, _)| *pending != bits);
                        match self.core.recv(id, max as usize) {
                            Some(Recv::Data(payload)) => {
                                actions.push(Action::Data { owner, conn: bits, payload });
                            }
                            Some(Recv::Eof) => actions.push(Action::Reply {
                                owner,
                                reply: Reply::Data {
                                    conn: bits,
                                    token: 0,
                                    length: 0,
                                },
                            }),
                            _ => {}
                        }
                        touched.push((owner, bits));
                    }
                }
                Notice::Writable(id) => {
                    let bits = id.bits();
                    if let Some(index) = self.owners.iter().position(|state| {
                        state.send.iter().any(|(pending, _)| *pending == bits)
                    }) {
                        let owner = self.owners[index].owner;
                        let payload = self.owners[index]
                            .send
                            .iter()
                            .find(|(pending, _)| *pending == bits)
                            .map_or(Vec::new(), |(_, payload)| payload.clone());
                        if let Some(accepted) = self.core.send(id, &payload, now_ms) {
                            if accepted > 0 {
                                self.owners[index]
                                    .send
                                    .retain(|(pending, _)| *pending != bits);
                                actions.push(Action::Reply {
                                    owner,
                                    reply: Reply::Sent {
                                        conn: bits,
                                        accepted: accepted as u16,
                                    },
                                });
                                touched.push((owner, bits));
                            }
                        }
                    }
                }
                Notice::Closed { id, reason } => {
                    let bits = id.bits();
                    let reason = wire_reason(reason);
                    for state in &mut self.owners {
                        if state.handed.is_some_and(|(_, handed)| handed == bits) {
                            state.handed = None;
                        }
                    }
                    for index in 0..self.owners.len() {
                        let owner = self.owners[index].owner;
                        if self.owners[index].has_request(bits) {
                            actions.extend(self.complete_for_owner(index, bits, reason));
                            touched.push((owner, bits));
                        }
                    }
                }
                Notice::Enqueued { listener, .. } => {
                    let bits = listener.bits() | LISTENER_BIT;
                    let index = self
                        .owners
                        .iter()
                        .position(|state| state.accept == Some(bits));
                    let Some(index) = index else {
                        continue;
                    };
                    let Some(conn) = self.core.accept(listener, now_ms) else {
                        continue;
                    };
                    let owner = self.owners[index].owner;
                    let (address, port) = self.core.peer_of(conn).expect("just enqueued");
                    self.owners[index].accept = None;
                    self.owners[index].handed = Some((bits, conn.bits()));
                    touched.push((owner, conn.bits()));
                    actions.push(Action::Reply {
                        owner,
                        reply: Reply::Accepted {
                            conn: conn.bits(),
                            address,
                            port,
                        },
                    });
                }
            }
        }
        for (owner, conn) in touched {
            self.sync_attended(owner, conn, now_ms);
        }
        actions
    }

    fn complete(&mut self, conn: u32, reason: Reason) -> Vec<Action> {
        let mut actions = Vec::new();
        for index in 0..self.owners.len() {
            actions.extend(self.complete_for_owner(index, conn, reason));
        }
        actions
    }

    fn complete_for_owner(&mut self, index: usize, conn: u32, reason: Reason) -> Vec<Action> {
        let owner = self.owners[index].owner;
        let mut actions = Vec::new();
        if self.owners[index].connect == Some(conn) {
            self.owners[index].connect = None;
            actions.push(Action::Reply {
                owner,
                reply: Reply::Closed { conn, reason },
            });
        }
        if self.owners[index]
            .send
            .iter()
            .any(|(pending, _)| *pending == conn)
        {
            self.owners[index]
                .send
                .retain(|(pending, _)| *pending != conn);
            actions.push(Action::Reply {
                owner,
                reply: Reply::Closed { conn, reason },
            });
        }
        if self.owners[index]
            .recv
            .iter()
            .any(|(pending, _)| *pending == conn)
        {
            self.owners[index]
                .recv
                .retain(|(pending, _)| *pending != conn);
            actions.push(Action::Reply {
                owner,
                reply: Reply::Closed { conn, reason },
            });
        }
        actions
    }

    fn complete_handoff_for_owner(&mut self, index: usize, conn: u32) -> Vec<Action> {
        let owner = self.owners[index].owner;
        let mut actions = Vec::new();
        if self.owners[index]
            .send
            .iter()
            .any(|(pending, _)| *pending == conn)
        {
            self.owners[index]
                .send
                .retain(|(pending, _)| *pending != conn);
            actions.push(Action::Reply {
                owner,
                reply: Reply::Closed {
                    conn,
                    reason: Reason::Local,
                },
            });
        }
        if self.owners[index]
            .recv
            .iter()
            .any(|(pending, _)| *pending == conn)
        {
            self.owners[index]
                .recv
                .retain(|(pending, _)| *pending != conn);
            actions.push(Action::Reply {
                owner,
                reply: Reply::Closed {
                    conn,
                    reason: Reason::Local,
                },
            });
        }
        actions
    }

    fn owner_state(&mut self, owner: u32) -> &mut OwnerState {
        if let Some(index) = self.owners.iter().position(|state| state.owner == owner) {
            return &mut self.owners[index];
        }
        self.owners.push(OwnerState {
            owner,
            connect: None,
            send: Vec::new(),
            recv: Vec::new(),
            accept: None,
            handed: None,
        });
        let index = self.owners.len() - 1;
        &mut self.owners[index]
    }

    fn clear_handed(&mut self, owner: u32, conn: u32) {
        if let Some(state) = self.owners.iter_mut().find(|state| state.owner == owner) {
            if state.handed.is_some_and(|(_, handed)| handed == conn) {
                state.handed = None;
            }
        }
    }

    fn sync_attended(&mut self, owner: u32, conn: u32, now_ms: u64) {
        let attended = self
            .owners
            .iter()
            .find(|state| state.owner == owner)
            .is_some_and(|state| state.has_request(conn));
        self.core
            .set_attended(ConnId::from_bits(conn), attended, now_ms);
    }
}

fn err_reply(owner: u32, code: ErrCode, conn: u32) -> Action {
    Action::Reply {
        owner,
        reply: Reply::Err { code, conn },
    }
}

fn wire_reason(reason: CloseReason) -> Reason {
    match reason {
        CloseReason::Local => Reason::Local,
        CloseReason::Reset => Reason::Reset,
        CloseReason::Timeout => Reason::Timeout,
        CloseReason::Refused => Reason::Refused,
        CloseReason::Unreachable => Reason::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::MSS;
    use alloc::vec;
    use ip_protocol::wire::{Status, StatusCounters};
    use net_protocol::tcp::{self, Flags, SegmentSpec};

    const LOCAL: [u8; 4] = [10, 0, 0, 15];
    const MOVED: [u8; 4] = [10, 0, 0, 99];
    const PEER: [u8; 4] = [10, 0, 2, 2];
    const PEER_PORT: u16 = 80;
    const PEER_ISN: u32 = 9_000;
    const PEER_WINDOW: u16 = 4_096;
    const MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
    const OTHER_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x02];

    #[test]
    fn the_server_state_stays_small_enough_for_the_task_stack() {
        assert!(
            core::mem::size_of::<Server>() <= 2048,
            "the daemon's main builds its Server on the task stack (48 KiB on x86_32); the connection buffers must stay behind Box"
        );
        assert!(
            core::mem::size_of::<crate::connection::Connection>() <= 256,
            "a Connection with inline ring buffers overflows the task stack before the first connect"
        );
    }

    fn status(address: [u8; 4], configured: bool) -> Status {
        Status {
            link: true,
            configured,
            address,
            prefix_len: 24,
            gateway: None,
            mac: MAC,
            counters: StatusCounters::default(),
        }
    }

    fn bad(owner: u32) -> Action {
        bad_conn(owner, 0)
    }

    fn bad_conn(owner: u32, conn: u32) -> Action {
        Action::Reply {
            owner,
            reply: Reply::Err {
                code: ErrCode::BadConnection,
                conn,
            },
        }
    }

    fn busy(owner: u32) -> Action {
        busy_conn(owner, 0)
    }

    fn busy_conn(owner: u32, conn: u32) -> Action {
        Action::Reply {
            owner,
            reply: Reply::Err {
                code: ErrCode::Busy,
                conn,
            },
        }
    }

    struct Fixture {
        server: Server,
        local: [u8; 4],
        port: u16,
        isn: u32,
    }

    impl Fixture {
        fn new() -> Fixture {
            let mut server = Server::new(1_000, MAC);
            assert!(server
                .on_ip_event(IpEvent::Status(status(LOCAL, true)), 1_000)
                .is_empty());
            Fixture {
                server,
                local: LOCAL,
                port: 0,
                isn: 0,
            }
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
            let mut bytes = Vec::new();
            tcp::encode(
                PEER,
                self.local,
                &SegmentSpec {
                    source_port: PEER_PORT,
                    destination_port: self.port,
                    sequence,
                    acknowledgement,
                    flags,
                    window,
                    mss,
                    payload,
                },
                &mut bytes,
            )
            .expect("peer segment encodes");
            bytes
        }

        fn datagram(&self, payload: Vec<u8>) -> IpEvent {
            IpEvent::Datagram {
                source: PEER,
                protocol: 6,
                payload,
            }
        }

        fn connect(&mut self, owner: u32, now_ms: u64) -> Vec<Action> {
            let actions = self.server.on_connect(owner, PEER, PEER_PORT, now_ms);
            self.learn();
            actions
        }

        fn learn(&mut self) {
            for (_, bytes) in self.server.output() {
                if let Ok(segment) = tcp::decode(self.local, PEER, &bytes) {
                    if segment.flags.contains(Flags::SYN) && !segment.flags.contains(Flags::ACK) {
                        self.port = segment.source_port;
                        self.isn = segment.sequence;
                    }
                }
            }
        }

        fn establish(&mut self, owner: u32, now_ms: u64) -> u32 {
            assert_eq!(self.connect(owner, now_ms), vec![Action::AskStatus]);
            let syn_ack = self.peer(
                Flags::SYN | Flags::ACK,
                PEER_ISN,
                self.isn.wrapping_add(1),
                PEER_WINDOW,
                Some(MSS),
                &[],
            );
            let actions = self.server.on_ip_event(self.datagram(syn_ack), now_ms + 10);
            let conn = match actions.as_slice() {
                [Action::Reply {
                    owner: replied,
                    reply: Reply::Connected { conn },
                }] if *replied == owner => *conn,
                other => panic!("unexpected actions: {other:?}"),
            };
            self.server.output();
            conn
        }

        fn establish_to(&mut self, owner: u32, now_ms: u64) -> (u32, u16, u32) {
            assert_eq!(
                self.server.on_connect(owner, PEER, PEER_PORT, now_ms),
                vec![Action::AskStatus]
            );
            let syn = self
                .emitted()
                .into_iter()
                .find(|segment| {
                    segment.4.contains(Flags::SYN) && !segment.4.contains(Flags::ACK)
                })
                .expect("the connect emits a SYN");
            let source_port = syn.0;
            let our_isn = syn.2;
            let syn_ack = self.peer_to(
                PEER_PORT,
                source_port,
                Flags::SYN | Flags::ACK,
                PEER_ISN,
                our_isn.wrapping_add(1),
                &[],
            );
            let actions = self
                .server
                .on_ip_event(self.datagram(syn_ack), now_ms + 10);
            let conn = match actions.as_slice() {
                [Action::Reply {
                    owner: replied,
                    reply: Reply::Connected { conn },
                }] if *replied == owner => *conn,
                other => panic!("unexpected actions: {other:?}"),
            };
            self.server.output();
            (conn, source_port, our_isn)
        }

        fn listen(&mut self, owner: u32, port: u16, now_ms: u64) -> u32 {
            let actions = self.server.on_listen(owner, port, now_ms);
            match actions.as_slice() {
                [Action::Reply {
                    owner: replied,
                    reply: Reply::Listening { listener },
                }] if *replied == owner => *listener,
                other => panic!("unexpected actions: {other:?}"),
            }
        }

        fn peer_to(
            &self,
            source_port: u16,
            destination_port: u16,
            flags: Flags,
            sequence: u32,
            acknowledgement: u32,
            payload: &[u8],
        ) -> Vec<u8> {
            let mut bytes = Vec::new();
            tcp::encode(
                PEER,
                self.local,
                &SegmentSpec {
                    source_port,
                    destination_port,
                    sequence,
                    acknowledgement,
                    flags,
                    window: PEER_WINDOW,
                    mss: Some(MSS),
                    payload,
                },
                &mut bytes,
            )
            .expect("peer segment encodes");
            bytes
        }

        fn emitted(&mut self) -> Vec<(u16, u16, u32, u32, Flags)> {
            self.server
                .output()
                .into_iter()
                .map(|(_, bytes)| {
                    let segment =
                        tcp::decode(self.local, PEER, &bytes).expect("we emitted a valid segment");
                    (
                        segment.source_port,
                        segment.destination_port,
                        segment.sequence,
                        segment.acknowledgement,
                        segment.flags,
                    )
                })
                .collect()
        }

        fn queue_connection(&mut self, source_port: u16, sequence: u32, now_ms: u64) {
            self.server.output();
            let syn = self.peer_to(source_port, LISTEN_PORT, Flags::SYN, sequence, 0, &[]);
            assert!(self
                .server
                .on_ip_event(self.datagram(syn), now_ms)
                .is_empty());
            let emitted = self.emitted();
            assert_eq!(emitted.len(), 1);
            let our_isn = emitted[0].2;
            let final_ack = self.peer_to(
                source_port,
                LISTEN_PORT,
                Flags::ACK,
                sequence.wrapping_add(1),
                our_isn.wrapping_add(1),
                &[],
            );
            assert!(self
                .server
                .on_ip_event(self.datagram(final_ack), now_ms + 1)
                .is_empty());
            self.server.output();
        }

        fn accept_queued(&mut self, owner: u32, listener: u32, now_ms: u64) -> u32 {
            let actions = self.server.on_accept(owner, listener, now_ms);
            match actions.as_slice() {
                [Action::Reply {
                    owner: replied,
                    reply: Reply::Accepted { conn, .. },
                }] if *replied == owner => *conn,
                other => panic!("unexpected accept actions: {other:?}"),
            }
        }

        fn accept_connection(
            &mut self,
            owner: u32,
            listener: u32,
            source_port: u16,
            sequence: u32,
            now_ms: u64,
        ) -> u32 {
            self.queue_connection(source_port, sequence, now_ms);
            self.accept_queued(owner, listener, now_ms + 1)
        }

        fn share(&mut self, owner: u32, conn: u32, now_ms: u64) -> u32 {
            let actions = self.server.on_share(owner, conn, now_ms);
            match actions.as_slice() {
                [Action::Reply {
                    owner: replied,
                    reply: Reply::Shared {
                        conn: shared,
                        ticket,
                    },
                }] if *replied == owner && *shared == conn => *ticket,
                other => panic!("unexpected share actions: {other:?}"),
            }
        }
    }

    #[test]
    fn seed_mix_is_pinned_to_its_inputs() {
        let mut first = seed(1_000, MAC);
        let mut again = seed(1_000, MAC);
        assert_eq!(first.next_u32(), again.next_u32());
        assert_eq!(first.next_u32(), again.next_u32());
        assert_ne!(seed(1_000, MAC).next_u32(), seed(1_000, OTHER_MAC).next_u32());
        assert_ne!(seed(1_000, MAC).next_u32(), seed(2_000, MAC).next_u32());
    }

    #[test]
    fn connect_is_answered_when_the_handshake_completes() {
        let mut fixture = Fixture::new();
        assert_eq!(fixture.connect(1, 0), vec![Action::AskStatus]);
        let syn_ack = fixture.peer(
            Flags::SYN | Flags::ACK,
            PEER_ISN,
            fixture.isn.wrapping_add(1),
            PEER_WINDOW,
            Some(MSS),
            &[],
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(syn_ack), 10);
        assert!(matches!(
            actions.as_slice(),
            [Action::Reply {
                owner: 1,
                reply: Reply::Connected { .. },
            }]
        ));
    }

    #[test]
    fn recv_is_deferred_then_answered_with_data() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        let data = fixture.peer(
            Flags::ACK,
            PEER_ISN.wrapping_add(1),
            fixture.isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            b"world",
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(data), 200);
        assert_eq!(
            actions,
            vec![Action::Data {
                owner: 1,
                conn,
                payload: b"world".to_vec(),
            }]
        );
    }

    #[test]
    fn recv_on_eof_answers_length_zero() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        let fin = fixture.peer(
            Flags::FIN | Flags::ACK,
            PEER_ISN.wrapping_add(1),
            fixture.isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            &[],
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(fin), 200);
        assert_eq!(
            actions,
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Data {
                    conn,
                    token: 0,
                    length: 0,
                },
            }]
        );
    }

    #[test]
    fn send_is_deferred_on_a_full_buffer_then_answered() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        let actions = fixture.server.on_send(1, conn, vec![7u8; 8_192], 100);
        assert_eq!(
            actions,
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Sent {
                    conn,
                    accepted: 8_192,
                },
            }]
        );
        fixture.server.output();
        assert!(fixture.server.on_send(1, conn, vec![9u8; 100], 200).is_empty());
        let ack = fixture.peer(
            Flags::ACK,
            PEER_ISN.wrapping_add(1),
            fixture.isn.wrapping_add(1 + 4_096),
            PEER_WINDOW,
            None,
            &[],
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(ack), 300);
        assert_eq!(
            actions,
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Sent {
                    conn,
                    accepted: 100,
                },
            }]
        );
    }

    #[test]
    fn a_second_request_of_the_same_kind_answers_busy() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        assert_eq!(
            fixture.server.on_recv(1, conn, 64, 110),
            vec![busy_conn(1, conn)]
        );
        assert_eq!(
            fixture.server.on_send(1, conn, vec![7u8; 8_192], 120),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Sent {
                    conn,
                    accepted: 8_192,
                },
            }]
        );
        assert!(fixture.server.on_send(1, conn, vec![1u8; 10], 130).is_empty());
        assert_eq!(
            fixture.server.on_send(1, conn, vec![2u8; 10], 140),
            vec![busy_conn(1, conn)]
        );
        assert_eq!(fixture.connect(2, 150), vec![Action::AskStatus]);
        assert_eq!(fixture.connect(2, 160), vec![busy(2)]);
    }

    #[test]
    fn a_pending_request_is_busy_only_on_the_same_connection() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        let other = fixture.establish(1, 50);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        assert!(fixture.server.on_recv(1, other, 64, 110).is_empty());
        assert_eq!(
            fixture.server.on_recv(1, other, 64, 120),
            vec![busy_conn(1, other)]
        );
        assert!(matches!(
            fixture.server.on_send(1, conn, vec![7u8; 8_192], 130).as_slice(),
            [Action::Reply { .. }]
        ));
        fixture.server.output();
        assert!(fixture.server.on_send(1, conn, vec![9u8; 100], 140).is_empty());
        assert_eq!(
            fixture.server.on_send(1, conn, vec![2u8; 10], 150),
            vec![busy_conn(1, conn)]
        );
        assert!(matches!(
            fixture.server.on_send(1, other, vec![7u8; 8_192], 160).as_slice(),
            [Action::Reply { .. }]
        ));
        fixture.server.output();
        assert!(fixture.server.on_send(1, other, vec![9u8; 100], 170).is_empty());
        assert_eq!(
            fixture.server.on_send(1, other, vec![2u8; 10], 180),
            vec![busy_conn(1, other)]
        );
    }

    #[test]
    fn eight_connections_can_each_have_a_pending_recv() {
        let mut fixture = Fixture::new();
        let mut connections = Vec::new();
        for index in 0..8u64 {
            connections.push(fixture.establish_to(1, index * 10));
        }
        for (index, (conn, _, _)) in connections.iter().enumerate() {
            assert!(
                fixture
                    .server
                    .on_recv(1, *conn, 64, 100 + index as u64)
                    .is_empty()
            );
        }
        for (index, (conn, source_port, our_isn)) in
            connections.iter().enumerate().rev()
        {
            let payload = [index as u8];
            let data = fixture.peer_to(
                PEER_PORT,
                *source_port,
                Flags::ACK,
                PEER_ISN + 1,
                our_isn.wrapping_add(1),
                &payload,
            );
            let actions = fixture
                .server
                .on_ip_event(fixture.datagram(data), 500 + index as u64);
            assert_eq!(
                actions,
                vec![Action::Data {
                    owner: 1,
                    conn: *conn,
                    payload: payload.to_vec(),
                }]
            );
            fixture.server.output();
        }
    }

    #[test]
    fn a_foreign_connection_answers_bad_connection() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert_eq!(
            fixture.server.on_send(2, conn, vec![1], 100),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(
            fixture.server.on_recv(2, conn, 64, 100),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(
            fixture.server.on_close(2, conn, 100),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(
            fixture.server.on_abort(2, conn, 100),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(fixture.server.on_send(1, 0, vec![1], 100), vec![bad(1)]);
    }

    #[test]
    fn close_completes_pending_with_local() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        let actions = fixture.server.on_close(1, conn, 200);
        assert_eq!(
            actions,
            vec![
                Action::Reply {
                    owner: 1,
                    reply: Reply::Ack { conn },
                },
                Action::Reply {
                    owner: 1,
                    reply: Reply::Closed {
                        conn,
                        reason: Reason::Local,
                    },
                },
            ]
        );
        assert_eq!(fixture.server.on_recv(1, conn, 64, 300), vec![bad_conn(1, conn)]);
    }

    #[test]
    fn close_with_a_pending_send_completes_pending_with_local() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(matches!(
            fixture.server.on_send(1, conn, vec![7u8; 8_192], 100).as_slice(),
            [Action::Reply { .. }]
        ));
        fixture.server.output();
        assert!(fixture.server.on_send(1, conn, vec![9u8; 100], 110).is_empty());
        let actions = fixture.server.on_close(1, conn, 200);
        assert_eq!(
            actions,
            vec![
                Action::Reply {
                    owner: 1,
                    reply: Reply::Ack { conn },
                },
                Action::Reply {
                    owner: 1,
                    reply: Reply::Closed {
                        conn,
                        reason: Reason::Local,
                    },
                },
            ]
        );
    }

    #[test]
    fn close_with_send_and_recv_pending_answers_two_closed() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        assert!(matches!(
            fixture.server.on_send(1, conn, vec![7u8; 8_192], 110).as_slice(),
            [Action::Reply { .. }]
        ));
        fixture.server.output();
        assert!(fixture.server.on_send(1, conn, vec![9u8; 100], 120).is_empty());
        assert_eq!(
            fixture.server.on_close(1, conn, 200),
            vec![
                Action::Reply {
                    owner: 1,
                    reply: Reply::Ack { conn },
                },
                Action::Reply {
                    owner: 1,
                    reply: Reply::Closed {
                        conn,
                        reason: Reason::Local,
                    },
                },
                Action::Reply {
                    owner: 1,
                    reply: Reply::Closed {
                        conn,
                        reason: Reason::Local,
                    },
                },
            ]
        );
    }

    #[test]
    fn a_clean_close_answers_only_the_ack() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert_eq!(
            fixture.server.on_close(1, conn, 200),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Ack { conn },
            }]
        );
        assert_eq!(fixture.server.on_recv(1, conn, 64, 300), vec![bad_conn(1, conn)]);
    }

    #[test]
    fn data_that_fires_before_close_leaves_the_ack_as_close_s_only_reply() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        let data = fixture.peer(
            Flags::ACK,
            PEER_ISN.wrapping_add(1),
            fixture.isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            b"late",
        );
        assert_eq!(
            fixture.server.on_ip_event(fixture.datagram(data), 200),
            vec![Action::Data {
                owner: 1,
                conn,
                payload: b"late".to_vec(),
            }]
        );
        assert_eq!(
            fixture.server.on_close(1, conn, 300),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Ack { conn },
            }]
        );
    }

    #[test]
    fn a_failed_reply_send_forgets_the_owner() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        let other = fixture.establish(1, 50);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        assert!(fixture.server.on_recv(1, other, 64, 110).is_empty());
        fixture.server.fail_owner(1);
        assert_eq!(
            fixture.server.on_recv(1, conn, 64, 200),
            vec![bad_conn(1, conn)]
        );
        assert_eq!(
            fixture.server.on_recv(1, other, 64, 210),
            vec![bad_conn(1, other)]
        );
        assert_eq!(fixture.connect(1, 300), vec![Action::AskStatus]);
    }

    #[test]
    fn one_stream_dispatches_status_amid_pushes() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert!(fixture.server.on_recv(1, conn, 64, 10).is_empty());
        let data = fixture.peer(
            Flags::ACK,
            PEER_ISN.wrapping_add(1),
            fixture.isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            b"hi",
        );
        let mut actions = fixture.server.on_ip_event(fixture.datagram(data), 20);
        actions.extend(fixture.server.on_ip_event(IpEvent::Status(status(LOCAL, true)), 21));
        actions.extend(fixture.server.on_ip_event(IpEvent::Ack, 22));
        assert_eq!(
            actions,
            vec![
                Action::Data {
                    owner: 1,
                    conn,
                    payload: b"hi".to_vec(),
                },
                Action::Bind,
            ]
        );
    }

    #[test]
    fn a_lost_status_reply_is_tolerated() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert_eq!(fixture.server.on_timer(1_000), vec![Action::AskStatus]);
        assert_eq!(fixture.server.on_timer(2_000), vec![Action::AskStatus]);
        assert!(fixture.server.on_recv(1, conn, 64, 3_000).is_empty());
    }

    #[test]
    fn a_status_with_a_new_address_aborts_every_connection() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        let moved = Status {
            address: MOVED,
            ..status(LOCAL, true)
        };
        assert!(fixture
            .server
            .on_ip_event(IpEvent::Status(moved), 500)
            .is_empty());
        assert_eq!(fixture.server.on_recv(1, conn, 64, 600), vec![bad_conn(1, conn)]);
        fixture.local = MOVED;
        assert_eq!(fixture.connect(1, 700), vec![Action::AskStatus]);
        assert_ne!(fixture.port, 0);
    }

    #[test]
    fn connect_uses_the_cached_address() {
        let mut fixture = Fixture::new();
        fixture.connect(1, 0);
        assert_ne!(fixture.port, 0);
    }

    #[test]
    fn a_connect_on_an_unconfigured_core_asks_for_a_fresh_status() {
        let mut server = Server::new(0, MAC);
        assert_eq!(
            server.on_connect(1, PEER, PEER_PORT, 0),
            vec![
                Action::Reply {
                    owner: 1,
                    reply: Reply::Err {
                        code: ErrCode::NotConfigured,
                        conn: 0,
                    },
                },
                Action::AskStatus,
            ]
        );
    }

    #[test]
    fn the_claim_ack_gates_the_bind() {
        let mut server = Server::new(0, MAC);
        let junk = IpEvent::Datagram {
            source: PEER,
            protocol: 1,
            payload: vec![8, 0, 0, 0],
        };
        assert!(server.on_ip_event(junk, 0).is_empty());
        assert_eq!(server.on_ip_event(IpEvent::Ack, 1), vec![Action::Bind]);
        assert!(server.on_ip_event(IpEvent::Ack, 2).is_empty());
        assert_eq!(
            server.on_ip_event(IpEvent::Error(IpError::Claimed), 3),
            vec![Action::Exit]
        );
    }

    const LISTEN_PORT: u16 = 8_080;

    #[test]
    fn listen_answers_with_the_listener_id_and_renews_for_the_same_owner() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        assert_eq!(listener & LISTENER_BIT, LISTENER_BIT);
        assert_eq!(fixture.listen(1, LISTEN_PORT, 10_100), listener);
        assert_eq!(
            fixture.server.on_listen(2, LISTEN_PORT, 100),
            vec![Action::Reply {
                owner: 2,
                reply: Reply::Err {
                    code: ErrCode::PortInUse,
                    conn: 0,
                },
            }]
        );
    }

    #[test]
    fn listen_on_an_unconfigured_core_asks_for_a_fresh_status() {
        let mut server = Server::new(0, MAC);
        assert_eq!(
            server.on_listen(1, LISTEN_PORT, 0),
            vec![
                Action::Reply {
                    owner: 1,
                    reply: Reply::Err {
                        code: ErrCode::NotConfigured,
                        conn: 0,
                    },
                },
                Action::AskStatus,
            ]
        );
    }

    #[test]
    fn accept_parks_and_wakes_when_a_connection_is_queued() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let other = fixture.listen(1, LISTEN_PORT + 1, 100);
        assert!(fixture.server.on_accept(1, listener, 200).is_empty());
        assert!(fixture.server.on_accept(1, listener, 250).is_empty());
        assert_eq!(fixture.server.on_accept(1, other, 300), vec![busy(1)]);
        let syn = fixture.peer_to(1_234, LISTEN_PORT, Flags::SYN, 5_000, 0, &[]);
        assert!(fixture
            .server
            .on_ip_event(fixture.datagram(syn), 400)
            .is_empty());
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        assert!(emitted[0].4.contains(Flags::SYN));
        assert!(emitted[0].4.contains(Flags::ACK));
        assert_eq!(emitted[0].3, 5_001);
        let our_isn = emitted[0].2;
        let final_ack =
            fixture.peer_to(1_234, LISTEN_PORT, Flags::ACK, 5_001, our_isn.wrapping_add(1), &[]);
        let actions = fixture.server.on_ip_event(fixture.datagram(final_ack), 500);
        let conn = match actions.as_slice() {
            [Action::Reply {
                owner: 1,
                reply: Reply::Accepted {
                    conn,
                    address,
                    port,
                },
            }] if *address == PEER && *port == 1_234 => *conn,
            other => panic!("unexpected actions: {other:?}"),
        };
        fixture.server.output();
        assert!(fixture.server.on_recv(1, conn, 64, 600).is_empty());
        let data = fixture.peer_to(
            1_234,
            LISTEN_PORT,
            Flags::ACK,
            5_001,
            our_isn.wrapping_add(1),
            b"ping",
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(data), 700);
        assert_eq!(
            actions,
            vec![Action::Data {
                owner: 1,
                conn,
                payload: b"ping".to_vec(),
            }]
        );
    }

    #[test]
    fn a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let other = fixture.listen(1, LISTEN_PORT + 1, 100);
        assert!(fixture.server.on_accept(1, listener, 200).is_empty());
        let syn = fixture.peer_to(1_234, LISTEN_PORT, Flags::SYN, 5_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn), 300);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        let our_isn = emitted[0].2;
        let final_ack =
            fixture.peer_to(1_234, LISTEN_PORT, Flags::ACK, 5_001, our_isn.wrapping_add(1), &[]);
        let actions = fixture.server.on_ip_event(fixture.datagram(final_ack), 400);
        let conn = match actions.as_slice() {
            [Action::Reply {
                owner: 1,
                reply: Reply::Accepted { conn, .. },
            }] => *conn,
            other => panic!("unexpected actions: {other:?}"),
        };
        fixture.server.output();
        assert!(fixture.server.on_accept(1, listener, 500).is_empty());
        let syn_two = fixture.peer_to(2_345, LISTEN_PORT, Flags::SYN, 6_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn_two), 600);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        let our_isn_two = emitted[0].2;
        let final_ack_two = fixture.peer_to(
            2_345,
            LISTEN_PORT,
            Flags::ACK,
            6_001,
            our_isn_two.wrapping_add(1),
            &[],
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(final_ack_two), 700);
        assert!(
            actions.is_empty(),
            "the swallowed accept must leave the second connection queued: {actions:?}"
        );
        let actions = fixture.server.on_accept(1, listener, 800);
        let conn_two = match actions.as_slice() {
            [Action::Reply {
                owner: 1,
                reply: Reply::Accepted { conn: accepted, .. },
            }] if *accepted != conn => *accepted,
            other => panic!("the real accept must take the second connection: {other:?}"),
        };
        fixture.server.output();
        assert!(fixture.server.on_recv(1, conn_two, 64, 900).is_empty());
        assert!(fixture.server.on_accept(1, listener, 1_000).is_empty());
        assert_eq!(fixture.server.on_accept(1, other, 1_100), vec![busy(1)]);
    }

    #[test]
    fn a_reset_handed_connection_no_longer_swallows_the_next_accept() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        assert!(fixture.server.on_accept(1, listener, 200).is_empty());
        let syn = fixture.peer_to(1_234, LISTEN_PORT, Flags::SYN, 5_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn), 300);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        let our_isn = emitted[0].2;
        let final_ack =
            fixture.peer_to(1_234, LISTEN_PORT, Flags::ACK, 5_001, our_isn.wrapping_add(1), &[]);
        let actions = fixture.server.on_ip_event(fixture.datagram(final_ack), 400);
        let conn = match actions.as_slice() {
            [Action::Reply {
                owner: 1,
                reply: Reply::Accepted { conn, .. },
            }] => *conn,
            other => panic!("unexpected actions: {other:?}"),
        };
        fixture.server.output();
        let reset =
            fixture.peer_to(1_234, LISTEN_PORT, Flags::RST, 5_001, our_isn.wrapping_add(1), &[]);
        let actions = fixture.server.on_ip_event(fixture.datagram(reset), 500);
        assert!(actions.is_empty(), "a reset with no pending op answers nothing");
        fixture.server.output();
        assert_eq!(fixture.server.on_recv(1, conn, 64, 600), vec![bad_conn(1, conn)]);
        let syn_two = fixture.peer_to(2_345, LISTEN_PORT, Flags::SYN, 6_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn_two), 700);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        let our_isn_two = emitted[0].2;
        let final_ack_two = fixture.peer_to(
            2_345,
            LISTEN_PORT,
            Flags::ACK,
            6_001,
            our_isn_two.wrapping_add(1),
            &[],
        );
        let actions = fixture.server.on_ip_event(fixture.datagram(final_ack_two), 800);
        assert!(actions.is_empty(), "the second connection stays queued: {actions:?}");
        let actions = fixture.server.on_accept(1, listener, 900);
        let conn_two = match actions.as_slice() {
            [Action::Reply {
                owner: 1,
                reply: Reply::Accepted { conn: accepted, .. },
            }] if *accepted != conn => *accepted,
            other => panic!("the real accept must take the second connection: {other:?}"),
        };
        fixture.server.output();
        assert_ne!(conn, conn_two);
    }

    #[test]
    fn accept_with_a_missing_or_foreign_listener_answers_bad_connection() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        assert_eq!(
            fixture.server.on_accept(1, listener & !LISTENER_BIT, 200),
            vec![bad(1)]
        );
        assert_eq!(fixture.server.on_accept(2, listener, 200), vec![bad(2)]);
    }

    #[test]
    fn an_immediately_accepted_connection_is_reaped_when_its_owner_goes_silent() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let syn = fixture.peer_to(1_234, LISTEN_PORT, Flags::SYN, 5_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn), 200);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        let our_isn = emitted[0].2;
        let final_ack =
            fixture.peer_to(1_234, LISTEN_PORT, Flags::ACK, 5_001, our_isn.wrapping_add(1), &[]);
        assert!(fixture
            .server
            .on_ip_event(fixture.datagram(final_ack), 300)
            .is_empty());
        let actions = fixture.server.on_accept(1, listener, 400);
        assert!(matches!(
            actions.as_slice(),
            [Action::Reply {
                owner: 1,
                reply: Reply::Accepted { .. },
            }]
        ));
        fixture.server.output();
        fixture.server.on_timer(300_401);
        fixture.server.output();
        let reopened = fixture.listen(2, LISTEN_PORT, 300_500);
        assert_eq!(reopened & LISTENER_BIT, LISTENER_BIT);
    }

    #[test]
    fn one_pending_recv_does_not_attend_another_connection() {
        let mut fixture = Fixture::new();
        let attended = fixture.establish(1, 0);
        let idle = fixture.establish(1, 50);
        assert!(fixture.server.on_recv(1, attended, 64, 100).is_empty());
        assert_eq!(fixture.server.on_timer(300_100), vec![Action::AskStatus]);
        assert_eq!(
            fixture.server.on_recv(1, attended, 64, 300_200),
            vec![busy_conn(1, attended)]
        );
        assert_eq!(
            fixture.server.on_recv(1, idle, 64, 300_200),
            vec![bad_conn(1, idle)]
        );
    }

    #[test]
    fn a_read_only_client_that_keeps_reading_is_not_reaped() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        let data = fixture.peer(
            Flags::ACK,
            PEER_ISN.wrapping_add(1),
            fixture.isn.wrapping_add(1),
            PEER_WINDOW,
            None,
            b"ping",
        );
        fixture.server.on_ip_event(fixture.datagram(data), 100);
        fixture.server.output();
        let actions = fixture.server.on_recv(1, conn, 64, 200);
        assert!(
            matches!(actions.as_slice(), [Action::Data { .. }]),
            "the buffered segment must answer at once, not park"
        );
        fixture.server.on_timer(300_100);
        fixture.server.output();
        assert!(
            fixture.server.on_recv(1, conn, 64, 300_150).is_empty(),
            "the read at 200 must push the 300 s idle reap past 300_100"
        );
    }

    #[test]
    fn close_with_a_listener_id_releases_the_listener_and_frees_the_port() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let syn = fixture.peer_to(1_234, LISTEN_PORT, Flags::SYN, 5_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn), 200);
        fixture.server.output();
        assert_eq!(
            fixture.server.on_close(1, listener, 300),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Ack { conn: listener },
            }]
        );
        let syn = fixture.peer_to(1_235, LISTEN_PORT, Flags::SYN, 6_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn), 400);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0].4, Flags::RST);
        assert_eq!(emitted[0].1, 1_234);
        assert_eq!(emitted[1].4, Flags::RST | Flags::ACK);
        assert_eq!(emitted[1].2, 0);
        assert_eq!(emitted[1].1, 1_235);
        assert_eq!(fixture.server.on_close(1, listener, 500), vec![bad(1)]);
        assert_eq!(fixture.server.on_abort(2, listener, 600), vec![bad(2)]);
    }

    #[test]
    fn abort_with_a_listener_id_closes_the_listener() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        assert_eq!(
            fixture.server.on_abort(1, listener, 200),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Ack { conn: listener },
            }]
        );
        let syn = fixture.peer_to(1_234, LISTEN_PORT, Flags::SYN, 5_000, 0, &[]);
        fixture.server.on_ip_event(fixture.datagram(syn), 300);
        let emitted = fixture.emitted();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].4, Flags::RST | Flags::ACK);
        assert_eq!(emitted[0].2, 0);
    }

    #[test]
    fn a_pending_accept_is_forgotten_when_the_listener_closes() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        assert!(fixture.server.on_accept(1, listener, 200).is_empty());
        assert_eq!(
            fixture.server.on_close(1, listener, 300),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Ack { conn: listener },
            }]
        );
        assert_eq!(fixture.server.on_accept(1, listener, 400), vec![bad(1)]);
        let reopened = fixture.listen(1, LISTEN_PORT, 500);
        assert!(fixture.server.on_accept(1, reopened, 600).is_empty());
    }

    #[test]
    fn a_stale_pending_accept_does_not_block_a_new_listener() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        assert!(fixture.server.on_accept(1, listener, 200).is_empty());
        fixture.server.on_timer(30_300);
        let reopened = fixture.listen(1, LISTEN_PORT, 40_000);
        assert_ne!(reopened, listener);
        assert!(fixture.server.on_accept(1, reopened, 40_100).is_empty());
    }

    #[test]
    fn the_fifth_listener_answers_too_many_connections() {
        let mut fixture = Fixture::new();
        for port in [LISTEN_PORT, LISTEN_PORT + 1, LISTEN_PORT + 2, LISTEN_PORT + 3] {
            fixture.listen(1, port, 100);
        }
        assert_eq!(
            fixture.server.on_listen(1, LISTEN_PORT + 4, 100),
            vec![Action::Reply {
                owner: 1,
                reply: Reply::Err {
                    code: ErrCode::TooManyConnections,
                    conn: 0,
                },
            }]
        );
    }

    #[test]
    fn share_and_adopt_validate_owner_ticket_replacement_and_reuse() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let conn = fixture.accept_connection(1, listener, 1_234, 5_000, 200);
        assert_eq!(
            fixture.server.on_share(2, conn, 300),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(
            fixture.server.on_adopt(2, conn, 999, 300),
            vec![bad_conn(2, conn)]
        );
        let first = fixture.share(1, conn, 300);
        let second = fixture.share(1, conn, 310);
        assert_ne!(first, second);
        assert_eq!(
            fixture.server.on_adopt(2, conn, first, 400),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(
            fixture.server.core.owner_of(ConnId::from_bits(conn)),
            Some(1)
        );
        assert_eq!(
            fixture.server.on_adopt(2, conn, second, 400),
            vec![Action::Reply {
                owner: 2,
                reply: Reply::Ack { conn },
            }]
        );
        assert_eq!(
            fixture.server.core.owner_of(ConnId::from_bits(conn)),
            Some(2)
        );
        assert_eq!(
            fixture.server.on_adopt(3, conn, second, 500),
            vec![bad_conn(3, conn)]
        );
    }

    #[test]
    fn share_allows_a_pending_request_and_adopt_answers_it_on_the_old_channel() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let conn = fixture.accept_connection(1, listener, 1_234, 5_000, 200);
        assert!(fixture.server.on_recv(1, conn, 64, 300).is_empty());
        let ticket = fixture.share(1, conn, 310);
        assert_eq!(
            fixture.server.on_recv(1, conn, 64, 320),
            vec![busy_conn(1, conn)]
        );
        assert_eq!(
            fixture.server.on_adopt(2, conn, ticket, 400),
            vec![
                Action::Reply {
                    owner: 1,
                    reply: Reply::Closed {
                        conn,
                        reason: Reason::Local,
                    },
                },
                Action::Reply {
                    owner: 2,
                    reply: Reply::Ack { conn },
                },
            ]
        );
        assert_eq!(
            fixture.server.on_recv(1, conn, 64, 500),
            vec![bad_conn(1, conn)]
        );
        assert!(fixture.server.on_recv(2, conn, 64, 500).is_empty());
    }

    #[test]
    fn share_clears_the_handed_mark_for_the_next_accept() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let first = fixture.accept_connection(1, listener, 1_234, 5_000, 200);
        fixture.queue_connection(2_345, 6_000, 300);
        fixture.share(1, first, 310);
        let second = fixture.accept_queued(1, listener, 400);
        assert_ne!(first, second);
    }

    #[test]
    fn adopted_connection_keeps_its_listener_lease_origin() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 0);
        let first = fixture.accept_connection(1, listener, 1_234, 5_000, 20);
        fixture.queue_connection(2_345, 6_000, 25);
        let ticket = fixture.share(1, first, 30);
        assert_eq!(
            fixture.server.on_adopt(2, first, ticket, 40),
            vec![Action::Reply {
                owner: 2,
                reply: Reply::Ack { conn: first },
            }]
        );
        fixture.server.on_timer(50_100);
        fixture.server.output();
        let second = fixture.accept_queued(1, listener, 50_200);
        assert_ne!(first, second);
    }

    #[test]
    fn sharer_death_before_adopt_ends_the_connection() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let conn = fixture.accept_connection(1, listener, 1_234, 5_000, 200);
        let ticket = fixture.share(1, conn, 300);
        fixture.server.fail_owner(1);
        assert_eq!(
            fixture.server.on_adopt(2, conn, ticket, 400),
            vec![bad_conn(2, conn)]
        );
        assert_eq!(
            fixture.server.on_recv(2, conn, 64, 400),
            vec![bad_conn(2, conn)]
        );
    }

    #[test]
    fn adopter_death_ends_the_connection_after_the_sharer_leaves() {
        let mut fixture = Fixture::new();
        let listener = fixture.listen(1, LISTEN_PORT, 100);
        let conn = fixture.accept_connection(1, listener, 1_234, 5_000, 200);
        let ticket = fixture.share(1, conn, 300);
        assert_eq!(
            fixture.server.on_adopt(2, conn, ticket, 310),
            vec![Action::Reply {
                owner: 2,
                reply: Reply::Ack { conn },
            }]
        );
        fixture.server.fail_owner(1);
        assert!(fixture.server.on_recv(2, conn, 64, 400).is_empty());
        fixture.server.fail_owner(2);
        assert_eq!(
            fixture.server.on_recv(2, conn, 64, 500),
            vec![bad_conn(2, conn)]
        );
    }
}

