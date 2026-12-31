use crate::client::TcpClientError;
use crate::event::{EventState, Outbound};
use crate::wire::{Reply, Request, SERVICE_NAME};
use alloc::vec::Vec;
use core::time::Duration;
use usrlib::ipc::{Channel, Connection, IpcError, KernelTransport, Retry, read_data};
use usrlib::syscall::Syscall;

pub use crate::event::Event;

const CONNECT_ATTEMPTS: u32 = 50;

enum OutboundError {
    Ipc(IpcError),
    Protocol,
}

impl From<IpcError> for OutboundError {
    fn from(error: IpcError) -> Self {
        Self::Ipc(error)
    }
}

pub struct EventListener {
    channel: Channel,
    state: EventState,
    held: Vec<(u64, u32)>,
    progress: Vec<(u32, u64)>,
}

impl EventListener {
    pub fn bind(port: u16) -> Result<EventListener, TcpClientError> {
        let channel = Connection::<KernelTransport>::connect_with(
            SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .map_err(|_| TcpClientError::NoService)?
        .into_channel();
        let frame = Request::Listen { port }
            .encode()
            .map_err(|_| TcpClientError::Protocol)?;
        channel.send(&frame).map_err(TcpClientError::from)?;
        let message = channel.receive().map_err(TcpClientError::from)?;
        if !message.has_connection() {
            return Err(TcpClientError::Transport);
        }
        let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
        let listener = match reply {
            Reply::Listening { listener } => listener,
            Reply::Err { code, .. } => return Err(code.into()),
            _ => return Err(TcpClientError::Protocol),
        };
        Ok(Self {
            channel,
            state: EventState::new(listener, Syscall::now()),
            held: Vec::new(),
            progress: Vec::new(),
        })
    }

    pub fn wait(&mut self, timeout: Duration) -> Result<Option<Event>, TcpClientError> {
        let start = Syscall::now();
        let limit = timeout.as_millis().min(u64::MAX as u128) as u64;
        let deadline = start.saturating_add(limit);
        loop {
            let now = Syscall::now();
            self.pump(now)?;
            if let Some(event) = self.state.pop_event() {
                let terminal = match &event {
                    Event::Written { conn } | Event::Failed { conn, .. } => Some(*conn),
                    _ => None,
                };
                if let Some(conn) = terminal {
                    self.clear_progress(conn);
                }
                return Ok(Some(event));
            }
            let now = Syscall::now();
            if now >= deadline {
                return Ok(None);
            }
            let remaining = deadline - now;
            let wait_ms = self
                .state
                .next_timeout(now)
                .map_or(remaining, |next| remaining.min(next))
                .max(1);
            let message = self
                .channel
                .receive_timeout(Duration::from_millis(wait_ms))
                .map_err(TcpClientError::from)?;
            let Some(message) = message else {
                continue;
            };
            if !message.has_connection() {
                return Err(TcpClientError::Transport);
            }
            let reply = Reply::decode(message.data()).map_err(|_| TcpClientError::Protocol)?;
            let sent = matches!(&reply, Reply::Sent { .. });
            let data = match reply {
                Reply::Data { token, length, .. } if length > 0 => {
                    let bytes = read_data(token).map_err(TcpClientError::from)?;
                    if bytes.len() != length as usize {
                        return Err(TcpClientError::Protocol);
                    }
                    bytes
                }
                _ => Vec::new(),
            };
            if let Reply::Sent { conn, .. } = reply {
                let at = Syscall::now();
                self.progress.retain(|(id, _)| *id != conn);
                self.progress.push((conn, at));
            }
            let result = self.state.reply(reply, data);
            self.release_completed()?;
            result?;
            if sent {
                return Ok(None);
            }
        }
    }

    pub fn recv(&mut self, conn: u32) -> Result<(), TcpClientError> {
        self.state.recv(conn)
    }

    pub fn send(&mut self, conn: u32, bytes: &[u8]) -> Result<(), TcpClientError> {
        let result = self.state.send(conn, bytes);
        if result.is_ok() {
            self.clear_progress(conn);
        }
        result
    }

    pub fn close(&mut self, conn: u32) -> Result<(), TcpClientError> {
        let result = self.state.close(conn, false);
        self.clear_progress(conn);
        result
    }

    pub fn abort(&mut self, conn: u32) -> Result<(), TcpClientError> {
        let result = self.state.close(conn, true);
        self.clear_progress(conn);
        result
    }

    fn clear_progress(&mut self, conn: u32) {
        self.progress.retain(|(id, _)| *id != conn);
    }

    pub fn write_progress(&self, conn: u32) -> Option<u64> {
        self.progress
            .iter()
            .find(|(id, _)| *id == conn)
            .map(|(_, at)| *at)
    }

    fn pump(&mut self, now_ms: u64) -> Result<(), TcpClientError> {
        while let Some(outbound) = self.state.dispatch(now_ms) {
            let id = outbound.id();
            let renewal = outbound.renewal();
            let result = self.send_outbound(outbound);
            match result {
                Ok(()) => self.state.sent(id, now_ms, renewal),
                Err(OutboundError::Ipc(IpcError::Congested)) => {
                    self.state.congested(id, now_ms, renewal);
                    return Ok(());
                }
                Err(OutboundError::Ipc(error)) => return Err(error.into()),
                Err(OutboundError::Protocol) => return Err(TcpClientError::Protocol),
            }
        }
        Ok(())
    }

    fn send_outbound(&mut self, outbound: Outbound) -> Result<(), OutboundError> {
        match outbound {
            Outbound::Accept { listener, .. } => {
                let frame = Request::Accept { listener }
                    .encode()
                    .map_err(|_| OutboundError::Protocol)?;
                self.channel.send(&frame).map_err(OutboundError::Ipc)
            }
            Outbound::Recv { conn, max, .. } => {
                let frame = Request::Recv { conn, max }
                    .encode()
                    .map_err(|_| OutboundError::Protocol)?;
                self.channel.send(&frame).map_err(OutboundError::Ipc)
            }
            Outbound::Send {
                id, conn, bytes, ..
            } => {
                let object = self.channel.attach(&bytes)?;
                let frame = Request::Send {
                    conn,
                    token: object.token(),
                    length: bytes.len() as u16,
                }
                .encode()
                .map_err(|_| OutboundError::Protocol)?;
                let token = object.token();
                let result = self.channel.send_holding(&frame, object);
                if result.is_ok() {
                    self.held.push((id, token));
                }
                result.map_err(OutboundError::Ipc)
            }
            Outbound::Close { conn, .. } => {
                let frame = Request::Close { conn }
                    .encode()
                    .map_err(|_| OutboundError::Protocol)?;
                self.channel.send(&frame).map_err(OutboundError::Ipc)
            }
            Outbound::Abort { conn, .. } => {
                let frame = Request::Abort { conn }
                    .encode()
                    .map_err(|_| OutboundError::Protocol)?;
                self.channel.send(&frame).map_err(OutboundError::Ipc)
            }
        }
    }

    fn release_completed(&mut self) -> Result<(), TcpClientError> {
        for id in self.state.take_completed() {
            if let Some(index) = self.held.iter().position(|(request, _)| *request == id) {
                let (_, token) = self.held.remove(index);
                self.channel.release(token).map_err(TcpClientError::from)?;
            }
        }
        Ok(())
    }
}

impl Drop for EventListener {
    fn drop(&mut self) {
        for (_, token) in self.held.drain(..) {
            let _ = self.channel.release(token);
        }
    }
}
