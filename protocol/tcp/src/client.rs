use alloc::format;
use alloc::vec::Vec;
use crate::wire::{
    Reply, Request, ErrCode, Reason, MAX_PAYLOAD_BYTES, SERVICE_NAME,
};
use usrlib::error::CancelError;
use usrlib::handle::{UserConnectionHandle, UserDataHandle, UserFutureHandle};
use usrlib::ipc::ipc_connect_class;
use usrlib::syscall::Syscall;

const CONNECT_ATTEMPTS: usize = 50;
const CONNECT_RETRY_DELAY_MS: u64 = 100;
const DATA_READ_CHUNK_BYTES: usize = 4096;
const RECV_TAG: u32 = 1;
const TIMER_TAG: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TcpClientError {
    NoService,
    NotConfigured,
    TooManyConnections,
    BadConnection,
    Busy,
    Oversize,
    Protocol,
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
        } => Outcome::Eof,        Reply::Data { token, length, .. } => Outcome::Data { token, length },
        Reply::Closed { reason, .. } => Outcome::Failed(reason.into()),
        Reply::Ack { .. } => Outcome::Ack,
        Reply::Err { code, .. } => Outcome::Failed(code.into()),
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

fn data_token(handle: &UserDataHandle) -> u32 {
    u32::from_str_radix(&format!("{}", handle), 16).expect("canonical data token")
}

fn drain_data_object(token: u32) -> Result<Vec<u8>, TcpClientError> {
    let mut payload = Vec::new();
    loop {
        let mut chunk = [0u8; DATA_READ_CHUNK_BYTES];
        let copied =
            Syscall::ipc_data_read(token as usize, &mut chunk).map_err(|_| TcpClientError::Transport)?;
        if copied == 0 {
            break;
        }
        payload.extend_from_slice(&chunk[..copied]);
    }
    if let Some(mut object) = UserDataHandle::from_token(token as usize) {
        let _ = object.release();
    }
    Ok(payload)
}

pub struct Tcp {
    connection: UserConnectionHandle,
}

impl Tcp {
    pub fn connect_service() -> Result<Tcp, TcpClientError> {
        for _ in 0..CONNECT_ATTEMPTS {
            if let Ok(connection) = ipc_connect_class(SERVICE_NAME) {
                return Ok(Tcp { connection });
            }
            Syscall::sleep(CONNECT_RETRY_DELAY_MS);
        }
        Err(TcpClientError::NoService)
    }
}

pub struct TcpStream {
    tcp: Tcp,
    conn: u32,
    read: ReadState,
}

#[derive(Copy, Clone)]
enum ReadState {
    Idle,
    Waiting(UserFutureHandle),
    Arrived(Reply),
}

enum SendStep {
    Done {
        accepted: usize,
        rearm_read: bool,
    },
    Deferred(Reply),
    Closed {
        reply: Reply,
        error: TcpClientError,
    },
    Failed(TcpClientError),
}

fn send_step(reply: Reply, read_outstanding: bool) -> SendStep {
    match reply {
        Reply::Sent { accepted, .. } => SendStep::Done {
            accepted: accepted as usize,
            rearm_read: read_outstanding,
        },
        Reply::Data { .. } => SendStep::Deferred(reply),
        Reply::Closed { reason, .. } => SendStep::Closed {
            reply,
            error: reason.into(),
        },
        Reply::Err { code, .. } => SendStep::Failed(code.into()),
        Reply::Ack { .. } | Reply::Connected { .. } => SendStep::Failed(TcpClientError::Protocol),
    }
}

impl TcpStream {
    pub fn connect(address: [u8; 4], port: u16) -> Result<TcpStream, TcpClientError> {
        let tcp = Tcp::connect_service()?;
        let frame = Request::Connect { address, port }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        Syscall::ipc_send(tcp.connection, &frame).map_err(|_| TcpClientError::Transport)?;
        let future =
            Syscall::ipc_receive_message(tcp.connection).ok_or(TcpClientError::Transport)?;
        let received =
            Syscall::wait_for_message(future).map_err(|_| TcpClientError::Transport)?;
        if received.connection().is_none() {
            return Err(TcpClientError::Transport);
        }
        let reply = Reply::decode(received.data()).map_err(|_| TcpClientError::Protocol)?;
        match outcome(reply) {
            Outcome::Connected(conn) => Ok(TcpStream {
                tcp,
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
        let future = self.recv_future(out.len())?;
        Ok(self.recv_reply(future, out)?.unwrap_or(0))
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
        let future = self.recv_future(out.len())?;
        let Some(timer) = Syscall::timer_start(ms) else {
            return Ok(self.recv_reply(future, out)?.map_or(Some(0), Some));
        };
        let Ok(set) = Syscall::waitset_create() else {
            Syscall::wait_future(timer);
            return Ok(self.recv_reply(future, out)?.map_or(Some(0), Some));
        };
        if Syscall::waitset_attach(set, future, RECV_TAG).is_err() {
            Syscall::waitset_drop(set);
            Syscall::wait_future(timer);
            return Ok(self.recv_reply(future, out)?.map_or(Some(0), Some));
        }
        if Syscall::waitset_attach(set, timer, TIMER_TAG).is_err() {
            Syscall::waitset_drop(set);
            return Ok(self.recv_reply(future, out)?.map_or(Some(0), Some));
        }
        match Syscall::waitset_wait(set) {
            Ok((child, RECV_TAG)) => {
                Syscall::waitset_drop(set);
                Ok(self.recv_reply(child, out)?.map_or(Some(0), Some))
            }
            Ok((child, TIMER_TAG)) => {
                Syscall::waitset_drop(set);
                Syscall::wait_future(child);
                self.read = ReadState::Waiting(future);
                Ok(None)
            }
            _ => {
                Syscall::waitset_drop(set);
                self.read = ReadState::Waiting(future);
                Ok(None)
            }
        }
    }

    pub fn close(&mut self) -> Result<(), TcpClientError> {
        self.finish(Request::Close { conn: self.conn })
    }

    pub fn abort(&mut self) -> Result<(), TcpClientError> {
        self.finish(Request::Abort { conn: self.conn })
    }

    fn send_chunk(&mut self, chunk: &[u8]) -> Result<usize, TcpClientError> {
        let object = Syscall::ipc_data_write(self.tcp.connection, chunk)
            .map_err(|_| TcpClientError::Transport)?;
        let frame = Request::Send {
            conn: self.conn,
            token: data_token(&object),
            length: chunk.len() as u16,
        }
        .encode()
        .map_err(|_| TcpClientError::Protocol)?;
        Syscall::ipc_send(self.tcp.connection, &frame).map_err(|_| TcpClientError::Transport)?;
        let mut waiter = match self.read {
            ReadState::Waiting(future) => Some(future),
            _ => None,
        };
        if waiter.is_some() {
            self.read = ReadState::Idle;
        }
        let object = Some(object);
        let mut outstanding = waiter.is_some();
        loop {
            let received = match waiter {
                Some(future) => {
                    Syscall::wait_for_message(future).map_err(|_| TcpClientError::Transport)?
                }
                None => {
                    let future = Syscall::ipc_receive_message(self.tcp.connection)
                        .ok_or(TcpClientError::Transport)?;
                    Syscall::wait_for_message(future).map_err(|_| TcpClientError::Transport)?
                }
            };
            if received.connection().is_none() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(received.data()).map_err(|_| TcpClientError::Protocol)?;
            match send_step(reply, outstanding) {
                SendStep::Done {
                    accepted,
                    rearm_read,
                } => {
                    drop(object);
                    if rearm_read {
                        let future = Syscall::ipc_receive_message(self.tcp.connection)
                            .ok_or(TcpClientError::Transport)?;
                        self.read = ReadState::Waiting(future);
                    }
                    return Ok(accepted);
                }
                SendStep::Deferred(stored) => {
                    outstanding = false;
                    if !matches!(self.read, ReadState::Arrived(_)) {
                        self.read = ReadState::Arrived(stored);
                    }
                    let future = Syscall::ipc_receive_message(self.tcp.connection)
                        .ok_or(TcpClientError::Transport)?;
                    waiter = Some(future);
                }
                SendStep::Closed { reply: stored, error } => {
                    drop(object);
                    if !matches!(self.read, ReadState::Arrived(_)) {
                        self.read = ReadState::Arrived(stored);
                    }
                    return Err(error);
                }
                SendStep::Failed(error) => {
                    drop(object);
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

    fn recv_future(&mut self, capacity: usize) -> Result<UserFutureHandle, TcpClientError> {
        if let ReadState::Waiting(future) = self.read {
            self.read = ReadState::Idle;
            return Ok(future);
        }
        let frame = Request::Recv {
            conn: self.conn,
            max: capacity.min(MAX_PAYLOAD_BYTES) as u16,
        }
        .encode()
        .map_err(|_| TcpClientError::Protocol)?;
        Syscall::ipc_send(self.tcp.connection, &frame).map_err(|_| TcpClientError::Transport)?;
        Syscall::ipc_receive_message(self.tcp.connection).ok_or(TcpClientError::Transport)
    }

    fn recv_reply(
        &mut self,
        future: UserFutureHandle,
        out: &mut [u8],
    ) -> Result<Option<usize>, TcpClientError> {
        let received =
            Syscall::wait_for_message(future).map_err(|_| TcpClientError::Transport)?;
        if received.connection().is_none() {
            return Err(TcpClientError::Transport);
        }
        let reply = Reply::decode(received.data()).map_err(|_| TcpClientError::Protocol)?;
        self.reply_outcome(reply, out)
    }

    fn reply_outcome(
        &mut self,
        reply: Reply,
        out: &mut [u8],
    ) -> Result<Option<usize>, TcpClientError> {
        match outcome(reply) {
            Outcome::Data { token, length } => {
                let bytes = drain_data_object(token)?;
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
        Syscall::ipc_send(self.tcp.connection, &frame).map_err(|_| TcpClientError::Transport)?;
        match self.read {
            ReadState::Arrived(reply) => {
                self.read = ReadState::Idle;
                if let Outcome::Data { token, .. } = outcome(reply) {
                    drain_data_object(token)?;
                }
            }
            ReadState::Waiting(future) => {
                self.read = ReadState::Idle;
                match Syscall::future_cancel(future) {
                    Ok(()) => {}
                    Err(CancelError::AlreadyCompleted) => {
                        let received = Syscall::wait_for_message(future)
                            .map_err(|_| TcpClientError::Transport)?;
                        if received.connection().is_none() {
                            return Err(TcpClientError::Transport);
                        }
                        let reply =
                            Reply::decode(received.data()).map_err(|_| TcpClientError::Protocol)?;
                        if let Outcome::Data { token, .. } = outcome(reply) {
                            drain_data_object(token)?;
                        }
                    }
                    Err(CancelError::Consumed | CancelError::NotCancellable) => {
                        return Err(TcpClientError::Transport);
                    }
                }
            }
            ReadState::Idle => {}
        }
        loop {
            let future = Syscall::ipc_receive_message(self.tcp.connection)
                .ok_or(TcpClientError::Transport)?;
            let received =
                Syscall::wait_for_message(future).map_err(|_| TcpClientError::Transport)?;
            if received.connection().is_none() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(received.data()).map_err(|_| TcpClientError::Protocol)?;
            match outcome(reply) {
                Outcome::Ack => return Ok(()),
                Outcome::Failed(TcpClientError::BadConnection) => return Ok(()),
                Outcome::Data { token, .. } => {
                    drain_data_object(token)?;
                }
                Outcome::Connected(_) | Outcome::Sent(_) | Outcome::Eof | Outcome::Failed(_) => {}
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
            write_chunks(&data, |_| Ok(0)).err(),
            Some(TcpClientError::Protocol)
        );
        assert_eq!(
            write_chunks(&data, |_| Err(TcpClientError::Reset)).err(),
            Some(TcpClientError::Reset)
        );
        assert_eq!(write_chunks(&[], |_| panic!("empty data sends nothing")).expect("zero"), 0);
    }

    #[test]
    fn a_sent_reply_finishes_the_write_and_rearms_an_outstanding_read() {
        let reply = Reply::Sent {
            conn: 7,
            accepted: 12,
        };
        assert!(matches!(
            send_step(reply, true),
            SendStep::Done {
                accepted: 12,
                rearm_read: true
            }
        ));
        assert!(matches!(
            send_step(reply, false),
            SendStep::Done {
                accepted: 12,
                rearm_read: false
            }
        ));
    }

    #[test]
    fn a_data_reply_is_deferred_to_the_read_whatever_the_read_state() {
        let reply = Reply::Data {
            conn: 7,
            token: 3,
            length: 9,
        };
        assert!(matches!(send_step(reply, true), SendStep::Deferred(_)));
        assert!(matches!(send_step(reply, false), SendStep::Deferred(_)));
    }

    #[test]
    fn an_eof_reply_is_deferred_like_data() {
        let reply = Reply::Data {
            conn: 7,
            token: 0,
            length: 0,
        };
        assert!(matches!(send_step(reply, true), SendStep::Deferred(_)));
    }

    #[test]
    fn a_closed_reply_answers_the_write_and_keeps_its_reply_for_the_read() {
        let reply = Reply::Closed {
            conn: 7,
            reason: Reason::Reset,
        };
        match send_step(reply, true) {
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
            send_step(reply, true),
            SendStep::Failed(TcpClientError::Busy)
        ));
    }

    #[test]
    fn a_stray_ack_or_connected_reply_is_a_protocol_error() {
        assert!(matches!(
            send_step(Reply::Ack { conn: 7 }, false),
            SendStep::Failed(TcpClientError::Protocol)
        ));
        assert!(matches!(
            send_step(Reply::Connected { conn: 7 }, false),
            SendStep::Failed(TcpClientError::Protocol)
        ));
    }
}
