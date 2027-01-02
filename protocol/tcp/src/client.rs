use crate::wire::{
    Reply, Request, ErrCode, Reason, MAX_PAYLOAD_BYTES, SERVICE_NAME,
};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::time::Duration;
use usrlib::ipc::Channel;
use usrlib::ipc::Connection;
use usrlib::ipc::IpcError;
use usrlib::ipc::KernelTransport;
use usrlib::ipc::Retry;
use usrlib::ipc::read_data;
use usrlib::syscall::Syscall;

const CONNECT_ATTEMPTS: u32 = 50;
const REPLY_QUEUE_LIMIT: usize = 32;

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

#[derive(Copy, Clone)]
enum ReceiveKind {
    Read,
    Write,
    Any,
    Share,
    Adopt,
    Accept,
    Connect,
    Bind,
    Listener,
}

#[derive(Default)]
struct TcpState {
    replies: VecDeque<Reply>,
    reads: Vec<u32>,
    writes: Vec<(u32, u32)>,
    retired: Vec<u32>,
}

enum RetireAction {
    Mark,
    Purge(Vec<Reply>, Vec<(u32, u32)>),
}

impl TcpState {
    fn has_read(&self, conn: u32) -> bool {
        self.reads.contains(&conn)
    }

    fn has_write(&self, conn: u32) -> bool {
        self.writes.iter().any(|(pending, _)| *pending == conn)
    }

    fn take(&mut self, kind: ReceiveKind, conn: u32) -> Option<Reply> {
        let index = self.replies.iter().position(|reply| {
            let id = reply_conn(reply);
            match kind {
                ReceiveKind::Any => id == conn,
                ReceiveKind::Read => {
                    id == conn
                        && self.has_read(conn)
                        && match reply {
                            Reply::Data { .. } => true,
                            Reply::Closed { .. } | Reply::Err { .. } => !self.has_write(conn),
                            _ => false,
                        }
                }
                ReceiveKind::Write => {
                    id == conn
                        && self.has_write(conn)
                        && matches!(
                            reply,
                            Reply::Sent { .. } | Reply::Closed { .. } | Reply::Err { .. }
                        )
                }
                ReceiveKind::Share => {
                    id == conn
                        && (matches!(reply, Reply::Shared { .. })
                            || (matches!(reply, Reply::Err { .. })
                                && !self.has_read(conn)
                                && !self.has_write(conn)))
                }
                ReceiveKind::Adopt => {
                    id == conn
                        && (matches!(reply, Reply::Ack { .. })
                            || (matches!(reply, Reply::Err { .. })
                                && !self.has_read(conn)
                                && !self.has_write(conn)))
                }
                ReceiveKind::Accept => matches!(
                    reply,
                    Reply::Accepted { .. } | Reply::Err { conn: 0, .. }
                ),
                ReceiveKind::Connect => matches!(
                    reply,
                    Reply::Connected { .. }
                        | Reply::Closed { .. }
                        | Reply::Err { conn: 0, .. }
                ),
                ReceiveKind::Bind => matches!(
                    reply,
                    Reply::Listening { .. } | Reply::Err { conn: 0, .. }
                ),
                ReceiveKind::Listener => {
                    id == conn && matches!(reply, Reply::Ack { .. })
                        || matches!(reply, Reply::Err { conn: 0, .. })
                }
            }
        })?;
        self.replies.remove(index)
    }

    fn retire_or_take(&mut self, conn: u32) -> RetireAction {
        if self.has_read(conn) || self.has_write(conn) {
            if !self.retired.contains(&conn) {
                self.retired.push(conn);
            }
            RetireAction::Mark
        } else {
            let (replies, writes) = self.take_connection(conn);
            RetireAction::Purge(replies, writes)
        }
    }

    fn take_connection(&mut self, conn: u32) -> (Vec<Reply>, Vec<(u32, u32)>) {
        let mut replies = Vec::new();
        let mut index = 0;
        while index < self.replies.len() {
            if reply_conn(&self.replies[index]) == conn {
                if let Some(reply) = self.replies.remove(index) {
                    replies.push(reply);
                }
            } else {
                index += 1;
            }
        }
        self.reads.retain(|pending| *pending != conn);
        let mut writes = Vec::new();
        let mut index = 0;
        while index < self.writes.len() {
            if self.writes[index].0 == conn {
                writes.push(self.writes.remove(index));
            } else {
                index += 1;
            }
        }
        self.retired.retain(|pending| *pending != conn);
        (replies, writes)
    }
}

fn reply_conn(reply: &Reply) -> u32 {
    match reply {
        Reply::Connected { conn }
        | Reply::Sent { conn, .. }
        | Reply::Data { conn, .. }
        | Reply::Closed { conn, .. }
        | Reply::Ack { conn }
        | Reply::Err { conn, .. }
        | Reply::Accepted { conn, .. }
        | Reply::Shared { conn, .. } => *conn,
        Reply::Listening { listener } => *listener,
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

fn write_chunks_timeout(
    data: &[u8],
    ms: u64,
    mut send_chunk: impl FnMut(&[u8], u64) -> Result<Option<usize>, TcpClientError>,
) -> Result<Option<usize>, TcpClientError> {
    let mut total = 0;
    let mut rest = data;
    while !rest.is_empty() {
        let take = rest.len().min(MAX_PAYLOAD_BYTES);
        let Some(accepted) = send_chunk(&rest[..take], ms)? else {
            return Ok(None);
        };
        if accepted == 0 {
            return Err(TcpClientError::Protocol);
        }
        total += accepted;
        rest = &rest[accepted..];
    }
    Ok(Some(total))
}

pub struct Tcp {
    channel: Channel,
    state: RefCell<TcpState>,
}

impl Tcp {
    pub fn connect_service() -> Result<Tcp, TcpClientError> {
        let channel = Connection::<KernelTransport>::connect_with(
            SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .map_err(|_| TcpClientError::NoService)?
        .into_channel();
        Ok(Tcp {
            channel,
            state: RefCell::new(TcpState::default()),
        })
    }

    pub fn adopt(&self, conn: u32, ticket: u32) -> Result<TcpStream<'_>, TcpClientError> {
        let frame = Request::Adopt { conn, ticket }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        self.channel.send(&frame).map_err(|_| TcpClientError::Transport)?;
        let reply = self
            .receive_for(ReceiveKind::Adopt, conn, None)?
            .ok_or(TcpClientError::Transport)?;
        match reply {
            Reply::Ack { conn: acknowledged } if acknowledged == conn => {
                self.purge_connection(conn);
                Ok(TcpStream {
                    source: TcpSource::Borrowed(self),
                    conn,
                    read: ReadState::Idle,
                })
            }
            Reply::Err { code, .. } => Err(code.into()),
            _ => Err(TcpClientError::Protocol),
        }
    }

    fn receive_for(
        &self,
        kind: ReceiveKind,
        conn: u32,
        timeout: Option<Duration>,
    ) -> Result<Option<Reply>, TcpClientError> {
        let deadline = timeout.map(|limit| {
            let ms = limit.as_millis().min(u64::MAX as u128) as u64;
            Syscall::now().saturating_add(ms)
        });
        loop {
            self.drain_retired();
            if let Some(reply) = self.state.borrow_mut().take(kind, conn) {
                return Ok(Some(reply));
            }
            if self.state.borrow().replies.len() >= REPLY_QUEUE_LIMIT {
                return Err(TcpClientError::Busy);
            }
            let wait = match deadline {
                Some(deadline) => {
                    let now = Syscall::now();
                    if now >= deadline {
                        return Ok(None);
                    }
                    Some(Duration::from_millis((deadline - now).max(1)))
                }
                None => None,
            };
            let message = match wait {
                Some(limit) => self.channel.receive_timeout(limit).map_err(TcpClientError::from)?,
                None => Some(self.channel.receive().map_err(TcpClientError::from)?),
            };
            let Some(message) = message else {
                return Ok(None);
            };
            if !message.has_connection() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
            if self.handle_retired(&reply) {
                continue;
            }
            self.state.borrow_mut().replies.push_back(reply);
        }
    }

    fn complete_read(&self, conn: u32) {
        let mut state = self.state.borrow_mut();
        if let Some(index) = state.reads.iter().position(|pending| *pending == conn) {
            state.reads.remove(index);
        }
    }

    fn complete_write(&self, conn: u32) {
        let token = {
            let mut state = self.state.borrow_mut();
            let Some(index) = state
                .writes
                .iter()
                .position(|(pending, _)| *pending == conn)
            else {
                return;
            };
            state.writes.remove(index).1
        };
        let _ = self.channel.release(token);
    }

    fn handle_retired(&self, reply: &Reply) -> bool {
        let conn = reply_conn(reply);
        if !self.state.borrow().retired.contains(&conn) {
            return false;
        }
        match *reply {
            Reply::Data { token, length, .. } => {
                if length > 0 {
                    let _ = read_data(token);
                }
                self.complete_read(conn);
            }
            Reply::Sent { .. } => self.complete_write(conn),
            Reply::Closed { .. } | Reply::Err { .. } => {
                if self.state.borrow().has_write(conn) {
                    self.complete_write(conn);
                } else {
                    self.complete_read(conn);
                }
            }
            _ => {}
        }
        if !self.state.borrow().has_read(conn) && !self.state.borrow().has_write(conn) {
            self.purge_connection(conn);
        }
        true
    }

    fn drain_retired(&self) {
        loop {
            let reply = {
                let mut state = self.state.borrow_mut();
                let index = state
                    .replies
                    .iter()
                    .position(|reply| state.retired.contains(&reply_conn(reply)));
                index.and_then(|index| state.replies.remove(index))
            };
            let Some(reply) = reply else {
                return;
            };
            self.handle_retired(&reply);
        }
    }

    fn retire_or_purge(&self, conn: u32) {
        let action = {
            let mut state = self.state.borrow_mut();
            state.retire_or_take(conn)
        };
        match action {
            RetireAction::Mark => {}
            RetireAction::Purge(replies, writes) => self.release_connection(replies, writes),
        }
    }

    fn purge_connection(&self, conn: u32) {
        let (replies, writes) = self.state.borrow_mut().take_connection(conn);
        self.release_connection(replies, writes);
    }

    fn release_connection(&self, replies: Vec<Reply>, writes: Vec<(u32, u32)>) {
        for reply in replies {
            if let Reply::Data { token, length, .. } = reply {
                if length > 0 {
                    let _ = read_data(token);
                }
            }
        }
        for (_, token) in writes {
            let _ = self.channel.release(token);
        }
    }
}

impl Drop for Tcp {
    fn drop(&mut self) {
        let state = self.state.replace(TcpState::default());
        for reply in state.replies {
            if let Reply::Data { token, length, .. } = reply {
                if length > 0 {
                    let _ = read_data(token);
                }
            }
        }
        for (_, token) in state.writes {
            let _ = self.channel.release(token);
        }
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
        let reply = tcp
            .receive_for(ReceiveKind::Bind, 0, None)?
            .ok_or(TcpClientError::Transport)?;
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
            let reply = match self.tcp.receive_for(
                ReceiveKind::Accept,
                self.listener,
                Some(Duration::from_millis(ACCEPT_WAIT_MS)),
            ) {
                Ok(Some(reply)) => reply,
                Ok(None) => continue,
                Err(_) => self
                    .tcp
                    .receive_for(ReceiveKind::Accept, self.listener, None)?
                    .ok_or(TcpClientError::Transport)?,
            };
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
            let reply = self
                .tcp
                .receive_for(ReceiveKind::Listener, self.listener, None)?
                .ok_or(TcpClientError::Transport)?;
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
    fn tcp(&self) -> &Tcp {
        match self {
            TcpSource::Owned(tcp) => tcp,
            TcpSource::Borrowed(tcp) => tcp,
        }
    }

    fn channel(&self) -> &Channel {
        &self.tcp().channel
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
    writes: usize,
}

impl Drain {
    fn with_writes(armed: bool, writes: usize) -> Self {
        Self {
            armed,
            answered: false,
            saw_ack: false,
            writes,
        }
    }

    fn done(&self) -> bool {
        self.saw_ack && self.writes == 0 && (!self.armed || self.answered)
    }

    fn step(&mut self, event: Outcome) -> DrainAction {
        match event {
            Outcome::Ack => {
                self.saw_ack = true;
                if self.done() {
                    DrainAction::Finish
                } else {
                    DrainAction::Continue
                }
            }
            Outcome::Failed(TcpClientError::BadConnection) => DrainAction::Finish,
            Outcome::Data { token, .. } => {
                self.answered = true;
                DrainAction::ConsumeData { token }
            }
            Outcome::Eof => {
                self.answered = true;
                if self.done() {
                    DrainAction::Finish
                } else {
                    DrainAction::Continue
                }
            }
            Outcome::Failed(_) => {
                if self.writes > 0 {
                    self.writes -= 1;
                } else {
                    self.answered = true;
                }
                if self.done() {
                    DrainAction::Finish
                } else {
                    DrainAction::Continue
                }
            }
            Outcome::Sent(_) => {
                self.writes = self.writes.saturating_sub(1);
                if self.done() {
                    DrainAction::Finish
                } else {
                    DrainAction::Continue
                }
            }
            Outcome::Connected(_) => DrainAction::Continue,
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
        let reply = tcp
            .receive_for(ReceiveKind::Connect, 0, None)?
            .ok_or(TcpClientError::Transport)?;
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

    pub fn write_timeout(
        &mut self,
        data: &[u8],
        ms: u64,
    ) -> Result<Option<usize>, TcpClientError> {
        write_chunks_timeout(data, ms, |chunk, ms| {
            self.send_chunk_timeout(chunk, Some(Duration::from_millis(ms)))
        })
    }

    pub fn share(mut self) -> Result<(u32, u32), TcpClientError> {
        if let Some(reply) = self.take_arrived() {
            self.source.tcp().state.borrow_mut().replies.push_back(reply);
        }
        let frame = Request::Share { conn: self.conn }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        self.source
            .channel()
            .send(&frame)
            .map_err(|_| TcpClientError::Transport)?;
        let reply = self
            .source
            .tcp()
            .receive_for(ReceiveKind::Share, self.conn, None)
            .map_err(|_| TcpClientError::Transport)?
            .ok_or(TcpClientError::Transport)?;
        match reply {
            Reply::Shared {
                conn: shared,
                ticket,
            } if shared == self.conn => {
                self.source.tcp().retire_or_purge(self.conn);
                Ok((self.conn, ticket))
            }
            Reply::Err { code, .. } => Err(code.into()),
            _ => Err(TcpClientError::Protocol),
        }
    }

    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, TcpClientError> {
        if out.is_empty() {
            return Ok(0);
        }
        if let Some(reply) = self.take_arrived() {
            return Ok(self.reply_outcome(reply, out)?.unwrap_or(0));
        }
        self.ensure_arm(out.len())?;
        let reply = self
            .source
            .tcp()
            .receive_for(ReceiveKind::Read, self.conn, None)?
            .ok_or(TcpClientError::Transport)?;
        Ok(self.reply_outcome(reply, out)?.unwrap_or(0))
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
        match self.source.tcp().receive_for(
            ReceiveKind::Read,
            self.conn,
            Some(Duration::from_millis(ms)),
        ) {
            Ok(Some(reply)) => Ok(self.reply_outcome(reply, out)?.map_or(Some(0), Some)),
            Ok(None) => Ok(None),
            Err(_) => {
                let reply = self
                    .source
                    .tcp()
                    .receive_for(ReceiveKind::Read, self.conn, None)?
                    .ok_or(TcpClientError::Transport)?;
                Ok(self.reply_outcome(reply, out)?.map_or(Some(0), Some))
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
            if self.source.tcp().state.borrow().has_read(self.conn) {
                return Err(TcpClientError::Busy);
            }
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
            let mut state = self.source.tcp().state.borrow_mut();
            if !state.reads.contains(&self.conn) {
                state.reads.push(self.conn);
            }
            drop(state);
            self.read = ReadState::Armed;
        }
        Ok(())
    }

    fn send_chunk(&mut self, chunk: &[u8]) -> Result<usize, TcpClientError> {
        self.send_chunk_timeout(chunk, None)?
            .ok_or(TcpClientError::Protocol)
    }

    fn send_chunk_timeout(
        &mut self,
        chunk: &[u8],
        timeout: Option<Duration>,
    ) -> Result<Option<usize>, TcpClientError> {
        if self.source.tcp().state.borrow().has_write(self.conn) {
            return Err(TcpClientError::Busy);
        }
        let object = self
            .source
            .channel()
            .attach(chunk)
            .map_err(|_| TcpClientError::Transport)?;
        let token = object.token();
        let frame = Request::Send {
            conn: self.conn,
            token,
            length: chunk.len() as u16,
        }
        .encode()
        .map_err(|_| TcpClientError::Protocol)?;
        self.source
            .channel()
            .send_holding(&frame, object)
            .map_err(|_| TcpClientError::Transport)?;
        self.source
            .tcp()
            .state
            .borrow_mut()
            .writes
            .push((self.conn, token));
        loop {
            let Some(reply) = self.source.tcp().receive_for(
                ReceiveKind::Write,
                self.conn,
                timeout,
            )? else {
                return Ok(None);
            };
            match send_step(reply) {
                SendStep::Done { accepted } => {
                    self.source.tcp().complete_write(self.conn);
                    return Ok(Some(accepted));
                }
                SendStep::Deferred(stored) => {
                    if !matches!(self.read, ReadState::Arrived(_)) {
                        self.read = ReadState::Arrived(stored);
                    }
                }
                SendStep::Closed { reply: stored, error } => {
                    self.source.tcp().complete_write(self.conn);
                    if !matches!(self.read, ReadState::Arrived(_)) {
                        self.read = ReadState::Arrived(stored);
                    }
                    return Err(error);
                }
                SendStep::Failed(error) => {
                    self.source.tcp().complete_write(self.conn);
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

    fn reply_outcome(
        &mut self,
        reply: Reply,
        out: &mut [u8],
    ) -> Result<Option<usize>, TcpClientError> {
        let completes_read = matches!(
            reply,
            Reply::Data { .. } | Reply::Closed { .. } | Reply::Err { .. }
        );
        self.read = ReadState::Idle;
        if completes_read {
            self.source.tcp().complete_read(self.conn);
        }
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
            match reply {
                Reply::Data { token, length, .. } => {
                    if length > 0 {
                        read_data(token)?;
                    }
                    self.source.tcp().complete_read(self.conn);
                }
                Reply::Closed { .. } | Reply::Err { .. } => {
                    self.source.tcp().complete_read(self.conn);
                }
                _ => {}
            }
        }
        let writes = self
            .source
            .tcp()
            .state
            .borrow()
            .writes
            .iter()
            .filter(|(conn, _)| *conn == self.conn)
            .count();
        let mut drain = Drain::with_writes(matches!(self.read, ReadState::Armed), writes);
        self.read = ReadState::Idle;
        loop {
            let reply = self
                .source
                .tcp()
                .receive_for(ReceiveKind::Any, self.conn, None)?
                .ok_or(TcpClientError::Transport)?;
            match drain.step(outcome(reply)) {
                DrainAction::Finish => {
                    self.source.tcp().purge_connection(self.conn);
                    return Ok(());
                }
                DrainAction::ConsumeData { token } => {
                    read_data(token)?;
                    self.source.tcp().complete_read(self.conn);
                    if drain.done() {
                        self.source.tcp().purge_connection(self.conn);
                        return Ok(());
                    }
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
    fn write_timeout_stops_at_the_first_unanswered_chunk() {
        let mut calls = 0;
        let result = write_chunks_timeout(&[1, 2, 3], 25, |_, _| {
            calls += 1;
            if calls == 1 {
                Ok(Some(1))
            } else {
                Ok(None)
            }
        });
        assert_eq!(result, Ok(None));
        assert_eq!(calls, 2);
        assert_eq!(
            write_chunks_timeout(&[], 25, |_, _| panic!("empty data sends nothing")),
            Ok(Some(0))
        );
    }

    #[test]
    fn reply_queue_routes_reads_writes_and_other_connections() {
        let mut state = TcpState::default();
        state.reads.push(1);
        state.writes.push((1, 50));
        state.replies.extend([
            Reply::Data {
                conn: 1,
                token: 3,
                length: 1,
            },
            Reply::Closed {
                conn: 1,
                reason: Reason::Local,
            },
            Reply::Closed {
                conn: 1,
                reason: Reason::Local,
            },
            Reply::Sent {
                conn: 2,
                accepted: 1,
            },
        ]);
        assert!(matches!(
            state.take(ReceiveKind::Read, 1),
            Some(Reply::Data { conn: 1, .. })
        ));
        assert!(state.take(ReceiveKind::Read, 1).is_none());
        assert!(matches!(
            state.take(ReceiveKind::Write, 1),
            Some(Reply::Closed { conn: 1, .. })
        ));
        state.writes.clear();
        assert!(matches!(
            state.take(ReceiveKind::Read, 1),
            Some(Reply::Closed { conn: 1, .. })
        ));
        assert!(matches!(
            state.take(ReceiveKind::Any, 2),
            Some(Reply::Sent { conn: 2, .. })
        ));
    }

    #[test]
    fn connect_accepts_a_closed_refusal_on_its_fresh_channel() {
        let mut state = TcpState::default();
        state.replies.push_back(Reply::Closed {
            conn: 7,
            reason: Reason::Refused,
        });
        let reply = state
            .take(ReceiveKind::Connect, 0)
            .expect("a refused active open must answer the connect");
        assert_eq!(
            outcome(reply),
            Outcome::Failed(TcpClientError::Refused)
        );
    }

    #[test]
    fn share_does_not_consume_an_old_pending_error() {
        let mut state = TcpState::default();
        state.reads.push(1);
        state.replies.extend([
            Reply::Err {
                code: ErrCode::Busy,
                conn: 1,
            },
            Reply::Shared {
                conn: 1,
                ticket: 7,
            },
        ]);
        assert!(matches!(
            state.take(ReceiveKind::Share, 1),
            Some(Reply::Shared { ticket: 7, .. })
        ));
        assert!(matches!(
            state.take(ReceiveKind::Read, 1),
            Some(Reply::Err { conn: 1, .. })
        ));
    }

    #[test]
    fn timed_out_operations_keep_their_pending_request_and_other_replies() {
        let mut state = TcpState::default();
        state.reads.push(1);
        state.writes.push((1, 50));
        state.replies.push_back(Reply::Sent {
            conn: 2,
            accepted: 1,
        });
        assert!(state.take(ReceiveKind::Read, 1).is_none());
        assert!(state.take(ReceiveKind::Write, 1).is_none());
        assert!(matches!(
            state.take(ReceiveKind::Any, 2),
            Some(Reply::Sent { conn: 2, .. })
        ));
        state.replies.extend([
            Reply::Data {
                conn: 1,
                token: 3,
                length: 1,
            },
            Reply::Sent {
                conn: 1,
                accepted: 1,
            },
        ]);
        assert!(matches!(
            state.take(ReceiveKind::Write, 1),
            Some(Reply::Sent { conn: 1, .. })
        ));
        state.writes.clear();
        assert!(matches!(
            state.take(ReceiveKind::Read, 1),
            Some(Reply::Data { conn: 1, .. })
        ));
    }

    #[test]
    fn purging_one_connection_preserves_the_next_connections_state() {
        let mut state = TcpState::default();
        state.replies.extend([
            Reply::Data {
                conn: 1,
                token: 3,
                length: 1,
            },
            Reply::Sent {
                conn: 2,
                accepted: 1,
            },
        ]);
        state.reads.extend([1, 2]);
        state.writes.extend([(1, 10), (2, 20)]);
        state.retired.extend([1, 2]);
        let (replies, writes) = state.take_connection(1);
        assert_eq!(replies.len(), 1);
        assert_eq!(writes, [(1, 10)]);
        assert!(matches!(
            state.replies.front(),
            Some(Reply::Sent { conn: 2, .. })
        ));
        assert_eq!(state.reads, [2]);
        assert_eq!(state.writes, [(2, 20)]);
        assert_eq!(state.retired, [2]);
    }

    #[test]
    fn share_retirement_purges_idle_connections_and_marks_pending_ones() {
        let mut state = TcpState::default();
        state.replies.push_back(Reply::Data {
            conn: 1,
            token: 3,
            length: 1,
        });
        match state.retire_or_take(1) {
            RetireAction::Purge(replies, writes) => {
                assert_eq!(replies.len(), 1);
                assert!(writes.is_empty());
            }
            RetireAction::Mark => panic!("an idle connection must be purged"),
        }
        assert!(state.replies.is_empty());
        assert!(state.retired.is_empty());

        state.reads.push(2);
        state.writes.push((3, 50));
        assert!(matches!(state.retire_or_take(2), RetireAction::Mark));
        assert!(matches!(state.retire_or_take(3), RetireAction::Mark));
        assert_eq!(state.retired, [2, 3]);
    }

    #[test]
    fn drain_waits_for_a_pending_write_after_the_ack() {
        let mut drain = Drain::with_writes(false, 1);
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 1 })),
            DrainAction::Continue
        ));
        assert!(matches!(
            drain.step(outcome(Reply::Closed {
                conn: 1,
                reason: Reason::Local,
            })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn data_after_the_ack_completes_the_drain_after_its_release() {
        let mut drain = Drain::with_writes(true, 0);
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 1 })),
            DrainAction::Continue
        ));
        assert!(matches!(
            drain.step(outcome(Reply::Data {
                conn: 1,
                token: 3,
                length: 1,
            })),
            DrainAction::ConsumeData { token: 3 }
        ));
        assert!(drain.done());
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
        let mut drain = Drain::with_writes(true, 0);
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
        let mut drain = Drain::with_writes(true, 0);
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
        let mut drain = Drain::with_writes(false, 0);
        assert!(matches!(
            drain.step(outcome(Reply::Ack { conn: 7 })),
            DrainAction::Finish
        ));
    }

    #[test]
    fn a_failed_frame_before_the_ack_keeps_the_drain_reading() {
        let mut drain = Drain::with_writes(true, 0);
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
        let mut drain = Drain::with_writes(true, 0);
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
        let mut drain = Drain::with_writes(true, 0);
        assert!(matches!(
            drain.step(outcome(Reply::Err {
                conn: 7,
                code: ErrCode::BadConnection
            })),
            DrainAction::Finish
        ));
    }
}
