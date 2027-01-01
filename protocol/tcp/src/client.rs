use crate::wire::{
    Reply, Request, ErrCode, Reason, MAX_PAYLOAD_BYTES, SERVICE_NAME,
};
use core::time::Duration;
use usrlib::ipc::Channel;
use usrlib::ipc::Connection;
use usrlib::ipc::IpcError;
use usrlib::ipc::KernelTransport;
use usrlib::ipc::Message;
use usrlib::ipc::Retry;
use usrlib::ipc::read_data;

const CONNECT_ATTEMPTS: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TcpClientError {
    NoService,
    NotConfigured,
    TooManyConnections,
    BadConnection,
    Busy,
    Oversize,
    Protocol,
    PortInUse,
    Transport,
    Local,
    Reset,
    Timeout,
    Refused,
    Unreachable,
}

impl From<Reason> for TcpClientError {
    fn from(reason: Reason) -> TcpClientError {
        match reason {
            Reason::Local => TcpClientError::Local,
            Reason::Reset => TcpClientError::Reset,
            Reason::Timeout => TcpClientError::Timeout,
            Reason::Refused => TcpClientError::Refused,
            Reason::Unreachable => TcpClientError::Unreachable,
        }
    }
}

impl From<ErrCode> for TcpClientError {
    fn from(code: ErrCode) -> TcpClientError {
        match code {
            ErrCode::NotConfigured => TcpClientError::NotConfigured,
            ErrCode::TooManyConnections => TcpClientError::TooManyConnections,
            ErrCode::BadConnection => TcpClientError::BadConnection,
            ErrCode::Busy => TcpClientError::Busy,
            ErrCode::Oversize => TcpClientError::Oversize,
            ErrCode::Protocol => TcpClientError::Protocol,
            ErrCode::PortInUse => TcpClientError::PortInUse,
        }
    }
}

impl From<IpcError> for TcpClientError {
    fn from(error: IpcError) -> TcpClientError {
        match error {
            IpcError::ServiceNotFound => TcpClientError::NoService,
            IpcError::Refused => TcpClientError::Refused,
            _ => TcpClientError::Transport,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Connected(u32),
    Sent(usize),
    Data {
        token: u32,
        length: u16,
    },
    Eof,
    Ack,
    Failed(TcpClientError),
}

fn outcome(reply: Reply) -> Outcome {
    match reply {
        Reply::Connected { conn } => Outcome::Connected(conn),
        Reply::Sent { accepted, .. } => Outcome::Sent(accepted as usize),
        Reply::Data {
            token: _,
            length: 0, ..
        } => Outcome::Eof,
        Reply::Data { token, length, .. } => Outcome::Data { token, length },
        Reply::Closed { reason, .. } => Outcome::Failed(reason.into()),
        Reply::Ack { .. } => Outcome::Ack,
        Reply::Err { code, .. } => Outcome::Failed(code.into()),
        Reply::Listening { .. } | Reply::Accepted { .. } | Reply::Shared { .. } => {
            Outcome::Failed(TcpClientError::Protocol)
        }
    }
}

fn write_chunks(
    data: &[u8],
    mut send_chunk: impl FnMut(&[u8]) -> Result<usize, TcpClientError>,
) -> Result<usize, TcpClientError> {
    let mut total = 0;
    let mut rest = data;
    while !rest.is_empty() {
        let take = rest.len().min(MAX_PAYLOAD_BYTES);
        let accepted = send_chunk(&rest[..take])?;
        if accepted == 0 {
            return Err(TcpClientError::Protocol);
        }
        total += accepted;
        rest = &rest[accepted..];
    }
    Ok(total)
}

pub struct Tcp {
    channel: Channel,
}

impl Tcp {
    pub fn connect_service() -> Result<Tcp, TcpClientError> {
        let channel = Connection::<KernelTransport>::connect_with(
            SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .map_err(|_| TcpClientError::NoService)?
        .into_channel();
        Ok(Tcp { channel })
    }
}

const ACCEPT_WAIT_MS: u64 = 10_000;

pub struct TcpListener {
    tcp: Tcp,
    listener: u32,
}

impl TcpListener {
    pub fn bind(port: u16) -> Result<TcpListener, TcpClientError> {
        let tcp = Tcp::connect_service()?;
        let frame = Request::Listen { port }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        tcp.channel.send(&frame).map_err(|_| TcpClientError::Transport)?;
        let message = tcp.channel.receive().map_err(|_| TcpClientError::Transport)?;
        if !message.has_connection() {
            return Err(TcpClientError::Transport);
        }
        let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
        match reply {
            Reply::Listening { listener } => Ok(TcpListener { tcp, listener }),
            Reply::Err { code, .. } => Err(code.into()),
            _ => Err(TcpClientError::Protocol),
        }
    }

    pub fn accept(&mut self) -> Result<(TcpStream<'_>, [u8; 4], u16), TcpClientError> {
        loop {
            let frame = Request::Accept {
                listener: self.listener,
            }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
            self.tcp.channel.send(&frame).map_err(|_| TcpClientError::Transport)?;
            let message = match self
                .tcp
                .channel
                .receive_timeout(Duration::from_millis(ACCEPT_WAIT_MS))
            {
                Ok(Some(message)) => message,
                Ok(None) => continue,
                Err(_) => self.tcp.channel.receive().map_err(|_| TcpClientError::Transport)?,
            };
            if !message.has_connection() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
            return match reply {
                Reply::Accepted {
                    conn,
                    address,
                    port,
                } => Ok((
                    TcpStream {
                        source: TcpSource::Borrowed(&self.tcp),
                        conn,
                        read: ReadState::Idle,
                    },
                    address,
                    port,
                )),
                Reply::Err { code, .. } => Err(code.into()),
                _ => Err(TcpClientError::Protocol),
            };
        }
    }

    pub fn close(&mut self) -> Result<(), TcpClientError> {
        let frame = Request::Close {
            conn: self.listener,
        }
        .encode()
        .map_err(|_| TcpClientError::Protocol)?;
        self.tcp.channel.send(&frame).map_err(|_| TcpClientError::Transport)?;
        loop {
            let message = self.tcp.channel.receive().map_err(|_| TcpClientError::Transport)?;
            if !message.has_connection() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
            match outcome(reply) {
                Outcome::Ack => return Ok(()),
                Outcome::Failed(TcpClientError::BadConnection) => return Ok(()),
                _ => {}
            }
        }
    }
}

pub struct TcpStream<'a> {
    source: TcpSource<'a>,
    conn: u32,
    read: ReadState,
}

enum TcpSource<'a> {
    Owned(Tcp),
    Borrowed(&'a Tcp),
}

impl TcpSource<'_> {
    fn channel(&self) -> &Channel {
        match self {
            TcpSource::Owned(tcp) => &tcp.channel,
            TcpSource::Borrowed(tcp) => &tcp.channel,
        }
    }
}

#[derive(Copy, Clone)]
enum ReadState {
    Idle,
    Armed,
    Arrived(Reply),
}

enum SendStep {
    Done {
        accepted: usize,
    },
    Deferred(Reply),
    Closed {
        reply: Reply,
        error: TcpClientError,
    },
    Failed(TcpClientError),
}

enum DrainAction {
    Continue,
    Finish,
    ConsumeData {
        token: u32,
    },
}

struct Drain {
    armed: bool,
    answered: bool,
    saw_ack: bool,
}

impl Drain {
    fn new(armed: bool) -> Self {
        Self {
            armed,
            answered: false,
            saw_ack: false,
        }
    }

    fn step(&mut self, event: Outcome) -> DrainAction {
        match event {
            Outcome::Ack => {
                self.saw_ack = true;
                if self.armed && !self.answered {
                    DrainAction::Continue
                } else {
                    DrainAction::Finish
                }
            }
            Outcome::Failed(TcpClientError::BadConnection) => DrainAction::Finish,
            Outcome::Data { token, .. } => {
                self.answered = true;
                DrainAction::ConsumeData { token }
            }
            Outcome::Eof | Outcome::Failed(_) => {
                self.answered = true;
                if self.saw_ack {
                    DrainAction::Finish
                } else {
                    DrainAction::Continue
                }
            }
            Outcome::Connected(_) | Outcome::Sent(_) => DrainAction::Continue,
        }
    }
}

fn send_step(reply: Reply) -> SendStep {
    match reply {
        Reply::Sent { accepted, .. } => SendStep::Done {
            accepted: accepted as usize,
        },
        Reply::Data { .. } => SendStep::Deferred(reply),
        Reply::Closed { reason, .. } => SendStep::Closed {
            reply,
            error: reason.into(),
        },
        Reply::Err { code, .. } => SendStep::Failed(code.into()),
        Reply::Ack { .. }
        | Reply::Connected { .. }
        | Reply::Listening { .. }
        | Reply::Accepted { .. }
        | Reply::Shared { .. } => SendStep::Failed(TcpClientError::Protocol),
    }
}

impl TcpStream<'_> {
    pub fn connect(address: [u8; 4], port: u16) -> Result<TcpStream<'static>, TcpClientError> {
        let tcp = Tcp::connect_service()?;
        let frame = Request::Connect { address, port }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        tcp.channel.send(&frame).map_err(|_| TcpClientError::Transport)?;
        let message = tcp.channel.receive().map_err(|_| TcpClientError::Transport)?;
        if !message.has_connection() {
            return Err(TcpClientError::Transport);
        }
        let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
        match outcome(reply) {
            Outcome::Connected(conn) => Ok(TcpStream {
                source: TcpSource::Owned(tcp),
                conn,
                read: ReadState::Idle,
            }),
            Outcome::Failed(error) => Err(error),
            _ => Err(TcpClientError::Protocol),
        }
    }

    pub fn write(&mut self, data: &[u8]) -> Result<usize, TcpClientError> {
        write_chunks(data, |chunk| self.send_chunk(chunk))
    }

    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, TcpClientError> {
        if out.is_empty() {
            return Ok(0);
        }
        if let Some(reply) = self.take_arrived() {
            return Ok(self.reply_outcome(reply, out)?.unwrap_or(0));
        }
        self.ensure_arm(out.len())?;
        let message = self.source.channel().receive().map_err(|_| TcpClientError::Transport)?;
        Ok(self.decode_message(message, out)?.unwrap_or(0))
    }

    pub fn read_timeout(
        &mut self,
        out: &mut [u8],
        ms: u64,
    ) -> Result<Option<usize>, TcpClientError> {
        if out.is_empty() {
            return Ok(Some(0));
        }
        if let Some(reply) = self.take_arrived() {
            return Ok(self.reply_outcome(reply, out)?.map_or(Some(0), Some));
        }
        self.ensure_arm(out.len())?;
        match self.source.channel().receive_timeout(Duration::from_millis(ms)) {
            Ok(Some(message)) => {
                Ok(self.decode_message(message, out)?.map_or(Some(0), Some))
            }
            Ok(None) => Ok(None),
            Err(_) => {
                let message = self.source.channel().receive().map_err(|_| TcpClientError::Transport)?;
                Ok(self.decode_message(message, out)?.map_or(Some(0), Some))
            }
        }
    }

    pub fn close(&mut self) -> Result<(), TcpClientError> {
        self.finish(Request::Close { conn: self.conn })
    }

    pub fn abort(&mut self) -> Result<(), TcpClientError> {
        self.finish(Request::Abort { conn: self.conn })
    }

    fn ensure_arm(&mut self, capacity: usize) -> Result<(), TcpClientError> {
        if let ReadState::Idle = self.read {
            let frame = Request::Recv {
                conn: self.conn,
                max: capacity.min(MAX_PAYLOAD_BYTES) as u16,
            }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
            self.source
                .channel()
                .send(&frame)
                .map_err(|_| TcpClientError::Transport)?;
            self.read = ReadState::Armed;
        }
        Ok(())
    }

    fn send_chunk(&mut self, chunk: &[u8]) -> Result<usize, TcpClientError> {
        let object = self
            .source
            .channel()
            .attach(chunk)
            .map_err(|_| TcpClientError::Transport)?;
        let frame = Request::Send {
            conn: self.conn,
            token: object.token(),
            length: chunk.len() as u16,
        }
        .encode()
        .map_err(|_| TcpClientError::Protocol)?;
        self.source.channel().send(&frame).map_err(|_| TcpClientError::Transport)?;
        let mut object = Some(object);
        loop {
            let message = self.source.channel().receive().map_err(|_| TcpClientError::Transport)?;
            if !message.has_connection() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
            match send_step(reply) {
                SendStep::Done { accepted } => {
                    drop(object.take());
                    return Ok(accepted);
                }
                SendStep::Deferred(stored) => {
                    if !matches!(self.read, ReadState::Arrived(_)) {
                        self.read = ReadState::Arrived(stored);
                    }
                }
                SendStep::Closed { reply: stored, error } => {
                    drop(object.take());
                    if !matches!(self.read, ReadState::Arrived(_)) {
                        self.read = ReadState::Arrived(stored);
                    }
                    return Err(error);
                }
                SendStep::Failed(error) => {
                    drop(object.take());
                    return Err(error);
                }
            }
        }
    }

    fn take_arrived(&mut self) -> Option<Reply> {
        match self.read {
            ReadState::Arrived(reply) => {
                self.read = ReadState::Idle;
                Some(reply)
            }
            _ => None,
        }
    }

    fn decode_message(
        &mut self,
        message: Message,
        out: &mut [u8],
    ) -> Result<Option<usize>, TcpClientError> {
        if !message.has_connection() {
            return Err(TcpClientError::Transport);
        }
        let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
        self.reply_outcome(reply, out)
    }

    fn reply_outcome(
        &mut self,
        reply: Reply,
        out: &mut [u8],
    ) -> Result<Option<usize>, TcpClientError> {
        self.read = ReadState::Idle;
        match outcome(reply) {
            Outcome::Data { token, length } => {
                let bytes = read_data(token)?;
                let taken = bytes.len().min(out.len()).min(length as usize);
                out[..taken].copy_from_slice(&bytes[..taken]);
                Ok(Some(taken))
            }
            Outcome::Eof => Ok(None),
            Outcome::Failed(error) => Err(error),
            _ => Err(TcpClientError::Protocol),
        }
    }

    fn finish(&mut self, request: Request) -> Result<(), TcpClientError> {
        let frame = request
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        self.source.channel().send(&frame).map_err(|_| TcpClientError::Transport)?;
        if let ReadState::Arrived(reply) = self.read {
            self.read = ReadState::Idle;
            if let Outcome::Data { token, .. } = outcome(reply) {
                read_data(token)?;
            }
        }
        let mut drain = Drain::new(matches!(self.read, ReadState::Armed));
        self.read = ReadState::Idle;
        loop {
            let message = self.source.channel().receive().map_err(|_| TcpClientError::Transport)?;
            if !message.has_connection() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
            match drain.step(outcome(reply)) {
                DrainAction::Finish => return Ok(()),
                DrainAction::ConsumeData { token } => {
                    read_data(token)?;
                }
                DrainAction::Continue => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn error_mappings_are_total() {
        for reason in [
            Reason::Local,
            Reason::Reset,
            Reason::Timeout,
            Reason::Refused,
            Reason::Unreachable,
        ] {
            let mapped: TcpClientError = reason.into();
            assert!(matches!(
                mapped,
                TcpClientError::Local
                    | TcpClientError::Reset
                    | TcpClientError::Timeout
                    | TcpClientError::Refused
                    | TcpClientError::Unreachable
            ));
        }
        assert_eq!(
            TcpClientError::from(Reason::Refused),
            TcpClientError::Refused
        );
        assert_eq!(TcpClientError::from(ErrCode::Busy), TcpClientError::Busy);
        assert_eq!(
            TcpClientError::from(ErrCode::NotConfigured),
            TcpClientError::NotConfigured
        );
        assert_eq!(
            TcpClientError::from(ErrCode::PortInUse),
            TcpClientError::PortInUse
        );
        assert_eq!(
            TcpClientError::from(IpcError::ServiceNotFound),
            TcpClientError::NoService
        );
        assert_eq!(
            TcpClientError::from(IpcError::Refused),
            TcpClientError::Refused
        );
        assert_eq!(
            TcpClientError::from(IpcError::Congested),
            TcpClientError::Transport
        );
    }

    #[test]
    fn outcomes_classify_every_reply() {
        assert_eq!(outcome(Reply::Connected { conn: 7 }), Outcome::Connected(7));
        assert_eq!(
            outcome(Reply::Sent {
                conn: 7,
                accepted: 12
            }),
            Outcome::Sent(12)
        );
        assert_eq!(
            outcome(Reply::Data {
                conn: 7,
                token: 3,
                length: 9
            }),
            Outcome::Data { token: 3, length: 9 }
        );
        assert_eq!(
            outcome(Reply::Data {
                conn: 7,
                token: 0,
                length: 0
            }),
            Outcome::Eof
        );
        assert_eq!(outcome(Reply::Ack { conn: 7 }), Outcome::Ack);
        assert_eq!(
            outcome(Reply::Closed {
                conn: 7,
                reason: Reason::Timeout
            }),
            Outcome::Failed(TcpClientError::Timeout)
        );
        assert_eq!(
            outcome(Reply::Err {
                code: ErrCode::TooManyConnections,
                conn: 0
            }),
            Outcome::Failed(TcpClientError::TooManyConnections)
        );
        assert_eq!(
            outcome(Reply::Listening {
                listener: 0x8000_0001
            }),
            Outcome::Failed(TcpClientError::Protocol)
        );
        assert_eq!(
            outcome(Reply::Accepted {
                conn: 7,
                address: [10, 0, 2, 2],
                port: 80
            }),
            Outcome::Failed(TcpClientError::Protocol)
        );
    }

    #[test]
    fn write_chunks_loops_until_every_byte_is_accepted() {
        let data = vec![5u8; 10_000];
        let mut seen = Vec::new();
        let total = write_chunks(&data, |chunk| {
            seen.push(chunk.len());
            Ok(chunk.len())
        })
        .expect("all accepted");
        assert_eq!(total, 10_000);
        assert_eq!(seen, [4096, 4096, 1808]);
    }

    #[test]
    fn write_chunks_retries_the_remainder_after_a_partial_accept() {
        let data = vec![6u8; 300];
        let mut accepted_once = false;
        let total = write_chunks(&data, |chunk| {
            if accepted_once {
                return Ok(chunk.len());
            }
            accepted_once = true;
            Ok(chunk.len() - 100)
        })
        .expect("remainder accepted");
        assert_eq!(total, 300);
    }

    #[test]
    fn write_chunks_refuses_a_stalled_chunk_and_propagates_errors() {
        let data = vec![7u8; 10];
        assert_eq!(
            write_chunks(&data, |_chunk| Ok(0)).err(),
            Some(TcpClientError::Protocol)
        );
        assert_eq!(
            write_chunks(&data, |_| Err(TcpClientError::Reset)).err(),
            Some(TcpClientError::Reset)
        );
        assert_eq!(write_chunks(&[], |_| panic!("empty data sends nothing")).expect("zero"), 0);
    }

    #[test]
    fn a_sent_reply_finishes_the_write() {
        let reply = Reply::Sent {
            conn: 7,
            accepted: 12,
        };
        assert!(matches!(send_step(reply), SendStep::Done { accepted: 12 }));
    }

    #[test]
    fn a_data_reply_is_deferred_to_the_read() {
        let reply = Reply::Data {
            conn: 7,
            token: 3,
            length: 9,
        };
        assert!(matches!(send_step(reply), SendStep::Deferred(_)));
    }

    #[test]
    fn an_eof_reply_is_deferred_like_data() {
        let reply = Reply::Data {
            conn: 7,
            token: 0,
            length: 0,
        };
        assert!(matches!(send_step(reply), SendStep::Deferred(_)));
    }

    #[test]
    fn a_closed_reply_answers_the_write_and_keeps_its_reply_for_the_read() {
        let reply = Reply::Closed {
            conn: 7,
            reason: Reason::Reset,
        };
        match send_step(reply) {
            SendStep::Closed { reply: stored, error } => {
                assert_eq!(stored, reply);
                assert_eq!(error, TcpClientError::Reset);
            }
            _ => panic!("a closed reply must answer the write"),
        }
    }

    #[test]
    fn an_err_reply_is_the_writes_answer() {
        let reply = Reply::Err {
            conn: 7,
            code: ErrCode::Busy,
        };
        assert!(matches!(
            send_step(reply),
            SendStep::Failed(TcpClientError::Busy)
        ));
    }

    #[test]
    fn a_stray_ack_connected_listening_or_accepted_reply_is_a_protocol_error() {
        assert!(matches!(
            send_step(Reply::Ack { conn: 7 }),
            SendStep::Failed(TcpClientError::Protocol)
        ));
        assert!(matches!(
            send_step(Reply::Connected { conn: 7 }),
            SendStep::Failed(TcpClientError::Protocol)
        ));
        assert!(matches!(
            send_step(Reply::Listening {
                listener: 0x8000_0001
            }),
            SendStep::Failed(TcpClientError::Protocol)
        ));
        assert!(matches!(
            send_step(Reply::Accepted {
                conn: 7,
                address: [10, 0, 2, 2],
                port: 80
            }),
            SendStep::Failed(TcpClientError::Protocol)
        ));
    }

    #[test]
    fn close_consumes_the_closed_that_answers_an_armed_recv() {
        let mut drain = Drain::new(true);
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 7 })),
            DrainAction::Continue
        ));
        assert!(matches!(
            drain.step(outcome(Reply::Closed {
                conn: 7,
                reason: Reason::Reset
            })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn data_that_answered_the_armed_recv_ends_the_drain_at_the_ack() {
        let mut drain = Drain::new(true);
        assert!(matches!(
            drain.step(outcome(Reply::Data {
                conn: 7,
                token: 3,
                length: 9
            })),
            DrainAction::ConsumeData { token: 3 }
        ));
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 7 })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn an_unarmed_close_ends_the_drain_at_the_ack() {
        let mut drain = Drain::new(false);
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 7 })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn a_failed_frame_before_the_ack_keeps_the_drain_reading() {
        let mut drain = Drain::new(true);
        assert!(matches!(
            drain.step(outcome(Reply::Closed {
                conn: 7,
                reason: Reason::Reset
            })),
            DrainAction::Continue
        ));
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 7 })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn an_eof_after_the_ack_ends_the_drain() {
        let mut drain = Drain::new(true);
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 7 })),
            DrainAction::Continue
        ));
        assert!(matches!(
            drain.step(outcome(Reply::Data {
                conn: 7,
                token: 0,
                length: 0
            })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn a_bad_connection_ends_the_drain() {
        let mut drain = Drain::new(true);
        assert!(matches!(
            drain.step(outcome(Reply::Err {
                conn: 7,
                code: ErrCode::BadConnection
            })),
            DrainAction::Finish
        ));
    }
}
