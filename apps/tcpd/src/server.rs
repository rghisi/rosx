use alloc::vec;
use alloc::vec::Vec;
use ip_protocol::client::IpEvent;
use ip_protocol::wire::{IpError, Status};
use net_protocol::ipv4::PROTO_TCP;
use tcp_protocol::wire::{ErrCode, Reason, Reply};
use usrlib::random::Pcg32;

use crate::connection::CloseReason;
use crate::core::{ConnId, ConnectError, Core, Notice, Recv};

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
    send: Option<(u32, Vec<u8>)>,
    recv: Option<(u32, u16)>,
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
                let notices = self.core.on_unreachable(destination);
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
            return vec![err_reply(owner, ErrCode::Busy)];
        }
        match self.core.connect(owner, address, port, now_ms) {
            Ok(id) => {
                self.owner_state(owner).connect = Some(id.bits());
                self.connects += 1;
                self.sync_attended(owner, now_ms);
                vec![Action::AskStatus]
            }
            Err(ConnectError::NotConfigured) => vec![
                err_reply(owner, ErrCode::NotConfigured),
                Action::AskStatus,
            ],
            Err(ConnectError::TooManyConnections) => {
                vec![err_reply(owner, ErrCode::TooManyConnections)]
            }
        }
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
            return vec![err_reply(owner, ErrCode::BadConnection)];
        }
        if self
            .owners
            .iter()
            .any(|state| state.owner == owner && state.send.is_some())
        {
            return vec![err_reply(owner, ErrCode::Busy)];
        }
        match self.core.send(id, &payload, now_ms) {
            Some(accepted) if accepted > 0 => vec![Action::Reply {
                owner,
                reply: Reply::Sent {
                    conn,
                    accepted: accepted as u16,
                },
            }],
            Some(_) => {
                self.owner_state(owner).send = Some((conn, payload));
                self.sync_attended(owner, now_ms);
                Vec::new()
            }
            None => vec![err_reply(owner, ErrCode::BadConnection)],
        }
    }

    pub fn on_recv(&mut self, owner: u32, conn: u32, max: u16, now_ms: u64) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) {
            return vec![err_reply(owner, ErrCode::BadConnection)];
        }
        if self
            .owners
            .iter()
            .any(|state| state.owner == owner && state.recv.is_some())
        {
            return vec![err_reply(owner, ErrCode::Busy)];
        }
        match self.core.recv(id, max as usize) {
            Some(Recv::Data(payload)) => vec![Action::Data { owner, conn, payload }],
            Some(Recv::Eof) => vec![Action::Reply {
                owner,
                reply: Reply::Data {
                    conn,
                    token: 0,
                    length: 0,
                },
            }],
            Some(Recv::Empty) => {
                self.owner_state(owner).recv = Some((conn, max));
                self.sync_attended(owner, now_ms);
                Vec::new()
            }
            None => vec![err_reply(owner, ErrCode::BadConnection)],
        }
    }

    pub fn on_close(&mut self, owner: u32, conn: u32, now_ms: u64) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) || !self.core.close(id, now_ms) {
            return vec![err_reply(owner, ErrCode::BadConnection)];
        }
        let mut actions = vec![Action::Reply {
            owner,
            reply: Reply::Ack { conn },
        }];
        actions.extend(self.complete(conn, Reason::Local));
        self.sync_attended(owner, now_ms);
        actions
    }

    pub fn on_abort(&mut self, owner: u32, conn: u32, now_ms: u64) -> Vec<Action> {
        let id = ConnId::from_bits(conn);
        if self.core.owner_of(id) != Some(owner) || self.core.abort(id).is_none() {
            return vec![err_reply(owner, ErrCode::BadConnection)];
        }
        let mut actions = vec![Action::Reply {
            owner,
            reply: Reply::Ack { conn },
        }];
        actions.extend(self.complete(conn, Reason::Local));
        self.sync_attended(owner, now_ms);
        actions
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
        let notices = self.core.set_local(local);
        self.apply(notices, now_ms)
    }

    fn apply(&mut self, notices: Vec<Notice>, now_ms: u64) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut touched: Vec<u32> = Vec::new();
        for notice in notices {
            match notice {
                Notice::Connected(id) => {
                    let bits = id.bits();
                    if let Some(index) =
                        self.owners.iter().position(|state| state.connect == Some(bits))
                    {
                        let owner = self.owners[index].owner;
                        self.owners[index].connect = None;
                        touched.push(owner);
                        actions.push(Action::Reply {
                            owner,
                            reply: Reply::Connected { conn: bits },
                        });
                    }
                }
                Notice::Readable(id) => {
                    let bits = id.bits();
                    if let Some(index) = self
                        .owners
                        .iter()
                        .position(|state| state.recv.as_ref().is_some_and(|(pending, _)| *pending == bits))
                    {
                        let owner = self.owners[index].owner;
                        let max = self.owners[index]
                            .recv
                            .map_or(0, |(_, max)| max)
                            .max(1);
                        self.owners[index].recv = None;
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
                        touched.push(owner);
                    }
                }
                Notice::Writable(id) => {
                    let bits = id.bits();
                    if let Some(index) = self
                        .owners
                        .iter()
                        .position(|state| state.send.as_ref().is_some_and(|(pending, _)| *pending == bits))
                    {
                        let owner = self.owners[index].owner;
                        let payload = self.owners[index]
                            .send
                            .as_ref()
                            .map_or(Vec::new(), |(_, payload)| payload.clone());
                        if let Some(accepted) = self.core.send(id, &payload, now_ms) {
                            if accepted > 0 {
                                self.owners[index].send = None;
                                actions.push(Action::Reply {
                                    owner,
                                    reply: Reply::Sent {
                                        conn: bits,
                                        accepted: accepted as u16,
                                    },
                                });
                                touched.push(owner);
                            }
                        }
                    }
                }
                Notice::Closed { id, reason } => {
                    let bits = id.bits();
                    let reason = wire_reason(reason);
                    for index in 0..self.owners.len() {
                        let pending = {
                            let state = &self.owners[index];
                            state.connect == Some(bits)
                                || state.send.as_ref().is_some_and(|(pending, _)| *pending == bits)
                                || state.recv.as_ref().is_some_and(|(pending, _)| *pending == bits)
                        };
                        if pending {
                            let owner = self.owners[index].owner;
                            self.owners[index].connect = None;
                            self.owners[index].send = None;
                            self.owners[index].recv = None;
                            touched.push(owner);
                            actions.push(Action::Reply {
                                owner,
                                reply: Reply::Closed { conn: bits, reason },
                            });
                        }
                    }
                }
            }
        }
        for owner in touched {
            self.sync_attended(owner, now_ms);
        }
        actions
    }

    fn complete(&mut self, conn: u32, reason: Reason) -> Vec<Action> {
        let mut actions = Vec::new();
        for index in 0..self.owners.len() {
            let pending = {
                let state = &self.owners[index];
                state.connect == Some(conn)
                    || state.send.as_ref().is_some_and(|(pending, _)| *pending == conn)
                    || state.recv.as_ref().is_some_and(|(pending, _)| *pending == conn)
            };
            if pending {
                let owner = self.owners[index].owner;
                self.owners[index].connect = None;
                self.owners[index].send = None;
                self.owners[index].recv = None;
                actions.push(Action::Reply {
                    owner,
                    reply: Reply::Closed { conn, reason },
                });
            }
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
            send: None,
            recv: None,
        });
        let index = self.owners.len() - 1;
        &mut self.owners[index]
    }

    fn sync_attended(&mut self, owner: u32, now_ms: u64) {
        let attended = self.owners.iter().any(|state| {
            state.owner == owner
                && (state.connect.is_some() || state.send.is_some() || state.recv.is_some())
        });
        self.core.set_attended(owner, attended, now_ms);
    }
}

fn err_reply(owner: u32, code: ErrCode) -> Action {
    Action::Reply {
        owner,
        reply: Reply::Err { code, conn: 0 },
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
        Action::Reply {
            owner,
            reply: Reply::Err {
                code: ErrCode::BadConnection,
                conn: 0,
            },
        }
    }

    fn busy(owner: u32) -> Action {
        Action::Reply {
            owner,
            reply: Reply::Err {
                code: ErrCode::Busy,
                conn: 0,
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
        assert_eq!(fixture.server.on_recv(1, conn, 64, 110), vec![busy(1)]);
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
        assert_eq!(fixture.server.on_send(1, conn, vec![2u8; 10], 140), vec![busy(1)]);
        assert_eq!(fixture.connect(2, 150), vec![Action::AskStatus]);
        assert_eq!(fixture.connect(2, 160), vec![busy(2)]);
    }

    #[test]
    fn a_pending_request_blocks_the_same_kind_on_another_connection() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        let other = fixture.establish(1, 50);
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        assert_eq!(fixture.server.on_recv(1, other, 64, 110), vec![busy(1)]);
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
        fixture.server.output();
        assert!(fixture.server.on_send(1, conn, vec![9u8; 100], 130).is_empty());
        assert_eq!(
            fixture.server.on_send(1, other, vec![1u8; 10], 140),
            vec![busy(1)]
        );
    }

    #[test]
    fn a_foreign_connection_answers_bad_connection() {
        let mut fixture = Fixture::new();
        let conn = fixture.establish(1, 0);
        assert_eq!(fixture.server.on_send(2, conn, vec![1], 100), vec![bad(2)]);
        assert_eq!(fixture.server.on_recv(2, conn, 64, 100), vec![bad(2)]);
        assert_eq!(fixture.server.on_close(2, conn, 100), vec![bad(2)]);
        assert_eq!(fixture.server.on_abort(2, conn, 100), vec![bad(2)]);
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
        assert_eq!(fixture.server.on_recv(1, conn, 64, 300), vec![bad(1)]);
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
        assert_eq!(fixture.server.on_recv(1, conn, 64, 300), vec![bad(1)]);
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
        assert!(fixture.server.on_recv(1, conn, 64, 100).is_empty());
        fixture.server.fail_owner(1);
        assert_eq!(fixture.server.on_recv(1, conn, 64, 200), vec![bad(1)]);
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
        assert_eq!(fixture.server.on_recv(1, conn, 64, 600), vec![bad(1)]);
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
}

