use crate::buffer::RingBuffer;

pub const MSS: u16 = 1460;
pub const MAX_CONNECTIONS: usize = 32;
pub const MAX_LISTENERS: usize = 4;
pub const MAX_BACKLOG: usize = 16;
pub const LISTENER_LEASE_MS: u64 = 30_000;
pub const MAX_SEND_REQUEST_BYTES: usize = 4096;
pub const EPHEMERAL_BASE: u16 = 49152;
pub const EPHEMERAL_SPAN: u16 = 16384;
pub const INITIAL_RTO_MS: u64 = 1000;
pub const MAX_RTO_MS: u64 = 8000;
pub const MAX_RETRANSMITS: u32 = 5;
pub const TIME_WAIT_MS: u64 = 30_000;
pub const IDLE_REAP_MS: u64 = 300_000;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum State {
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    Closing,
    TimeWait,
    CloseWait,
    LastAck,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum CloseReason {
    Local,
    Reset,
    Timeout,
    Refused,
    Unreachable,
}

pub struct Connection {
    pub state: State,
    pub owner: u32,
    pub share_ticket: Option<u32>,
    pub source_port: u16,
    pub destination: [u8; 4],
    pub destination_port: u16,
    pub listener_origin: Option<u32>,
    pub send_buf: RingBuffer,
    pub send_una: u32,
    pub send_nxt: u32,
    pub peer_window: u16,
    pub rcv_nxt: u32,
    pub recv_buf: RingBuffer,
    pub recv_eof: bool,
    pub fin_queued: bool,
    pub fin_sent: bool,
    pub fin_acked: bool,
    pub peer_fin: bool,
    pub detached: bool,
    pub rto_ms: u64,
    pub retransmits: u32,
    pub retransmit_at: Option<u64>,
    pub time_wait_end: Option<u64>,
    pub attended: bool,
    pub last_client_ms: u64,
}

impl Connection {
    pub fn new(
        owner: u32,
        source_port: u16,
        destination: [u8; 4],
        destination_port: u16,
        isn: u32,
        now_ms: u64,
    ) -> Connection {
        Connection {
            state: State::SynSent,
            owner,
            share_ticket: None,
            source_port,
            destination,
            destination_port,
            listener_origin: None,
            send_buf: RingBuffer::new(),
            send_una: isn,
            send_nxt: isn.wrapping_add(1),
            peer_window: 0,
            rcv_nxt: 0,
            recv_buf: RingBuffer::new(),
            recv_eof: false,
            fin_queued: false,
            fin_sent: false,
            fin_acked: false,
            peer_fin: false,
            detached: false,
            rto_ms: INITIAL_RTO_MS,
            retransmits: 0,
            retransmit_at: Some(now_ms + INITIAL_RTO_MS),
            time_wait_end: None,
            attended: true,
            last_client_ms: now_ms,
        }
    }

    pub fn in_flight(&self) -> u32 {
        self.send_nxt.wrapping_sub(self.send_una)
    }

    pub fn can_receive(&self) -> bool {
        matches!(
            self.state,
            State::Established | State::CloseWait | State::FinWait1 | State::FinWait2
        )
    }

    pub fn closing(&self) -> bool {
        matches!(
            self.state,
            State::FinWait1
                | State::FinWait2
                | State::Closing
                | State::TimeWait
                | State::CloseWait
                | State::LastAck
        )
    }

    pub fn can_send_data(&self) -> bool {
        matches!(self.state, State::Established | State::CloseWait)
    }
}
