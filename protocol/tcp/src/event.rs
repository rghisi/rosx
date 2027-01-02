use crate::client::TcpClientError;
use crate::wire::{MAX_PAYLOAD_BYTES, Reply};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

pub(crate) const MAX_IN_FLIGHT: usize = 32;
pub(crate) const MAX_OPEN_CONNECTIONS: usize = 24;
pub(crate) const ACCEPT_RENEW_MS: u64 = 10_000;
const RETRY_DELAY_MS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Accepted { conn: u32 },
    Data { conn: u32, bytes: Vec<u8> },
    Written { conn: u32 },
    Failed { conn: u32, error: TcpClientError },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum RequestKind {
    Accept,
    Recv,
    Send,
    Close,
    Abort,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum RequestState {
    Queued,
    Sending,
    InFlight,
}

#[derive(Debug)]
struct Request {
    id: u64,
    conn: u32,
    kind: RequestKind,
    state: RequestState,
    retry_at: u64,
    payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outbound {
    Accept {
        id: u64,
        listener: u32,
        renewal: bool,
    },
    Recv {
        id: u64,
        conn: u32,
        max: u16,
    },
    Send {
        id: u64,
        conn: u32,
        bytes: Vec<u8>,
    },
    Close {
        id: u64,
        conn: u32,
    },
    Abort {
        id: u64,
        conn: u32,
    },
}

impl Outbound {
    pub(crate) fn id(&self) -> u64 {
        match self {
            Outbound::Accept { id, .. }
            | Outbound::Recv { id, .. }
            | Outbound::Send { id, .. }
            | Outbound::Close { id, .. }
            | Outbound::Abort { id, .. } => *id,
        }
    }

    pub(crate) fn renewal(&self) -> bool {
        matches!(self, Outbound::Accept { renewal: true, .. })
    }
}

#[derive(Debug)]
struct SendOperation {
    bytes: Vec<u8>,
    offset: usize,
    request: Option<u64>,
}

#[derive(Debug)]
struct ConnectionState {
    id: u32,
    recv: Option<u64>,
    send: Option<SendOperation>,
    close: Option<u64>,
    closing: bool,
    peer_closed: bool,
    failed: bool,
    retired: bool,
}

impl ConnectionState {
    fn new(id: u32) -> Self {
        Self {
            id,
            recv: None,
            send: None,
            close: None,
            closing: false,
            peer_closed: false,
            failed: false,
            retired: false,
        }
    }

    fn inactive(&self) -> bool {
        self.closing || self.peer_closed || self.failed || self.retired
    }
}

#[derive(Debug)]
pub(crate) struct EventState {
    listener: u32,
    requests: Vec<Request>,
    queue: VecDeque<u64>,
    connections: Vec<ConnectionState>,
    events: VecDeque<Event>,
    completed: Vec<u64>,
    accept: Option<u64>,
    accept_last_sent: u64,
    accept_retry_at: u64,
    next_id: u64,
}

impl EventState {
    pub(crate) fn new(listener: u32, now_ms: u64) -> Self {
        let mut state = Self {
            listener,
            requests: Vec::new(),
            queue: VecDeque::new(),
            connections: Vec::new(),
            events: VecDeque::new(),
            completed: Vec::new(),
            accept: None,
            accept_last_sent: now_ms,
            accept_retry_at: 0,
            next_id: 1,
        };
        state.ensure_accept();
        state
    }

    pub(crate) fn recv(&mut self, conn: u32) -> Result<(), TcpClientError> {
        let Some(index) = self.connection_index(conn) else {
            return Err(TcpClientError::BadConnection);
        };
        if self.connections[index].inactive() {
            return Err(TcpClientError::BadConnection);
        }
        if self.connections[index].recv.is_some() {
            return Ok(());
        }
        let id = self.new_request(RequestKind::Recv, conn, Vec::new());
        self.connections[index].recv = Some(id);
        Ok(())
    }

    pub(crate) fn send(&mut self, conn: u32, bytes: &[u8]) -> Result<(), TcpClientError> {
        let Some(index) = self.connection_index(conn) else {
            return Err(TcpClientError::BadConnection);
        };
        if self.connections[index].inactive() {
            return Err(TcpClientError::BadConnection);
        }
        if self.connections[index].send.is_some() {
            return Err(TcpClientError::Busy);
        }
        if bytes.is_empty() {
            self.events.push_back(Event::Written { conn });
            return Ok(());
        }
        self.connections[index].send = Some(SendOperation {
            bytes: bytes.to_vec(),
            offset: 0,
            request: None,
        });
        self.queue_send_chunk(conn);
        Ok(())
    }

    pub(crate) fn close(&mut self, conn: u32, abort: bool) -> Result<(), TcpClientError> {
        let Some(index) = self.connection_index(conn) else {
            return Err(TcpClientError::BadConnection);
        };
        if self.connections[index].retired || self.connections[index].closing {
            return Ok(());
        }
        let deferred_accept = self.accept.filter(|id| {
            self.requests
                .iter()
                .any(|request| request.id == *id && request.state == RequestState::Queued)
        });
        if let Some(id) = deferred_accept {
            self.queue.retain(|queued| *queued != id);
        }
        self.connections[index].closing = true;
        self.cancel_queued(conn);
        if self.connections[index].close.is_none() {
            let kind = if abort {
                RequestKind::Abort
            } else {
                RequestKind::Close
            };
            let id = self.new_request(kind, conn, Vec::new());
            self.connections[index].close = Some(id);
        }
        if let Some(id) = deferred_accept {
            self.queue.push_back(id);
        }
        Ok(())
    }

    pub(crate) fn dispatch(&mut self, now_ms: u64) -> Option<Outbound> {
        if self.queue.front().is_some_and(|id| {
            self.requests
                .iter()
                .find(|request| request.id == *id)
                .is_some_and(|request| {
                    request.state == RequestState::Queued && request.retry_at > now_ms
                })
        }) {
            return None;
        }
        if self.accept_renewal_due(now_ms) {
            let id = self.accept.expect("renewal has an accept request");
            return Some(Outbound::Accept {
                id,
                listener: self.listener,
                renewal: true,
            });
        }
        if self.in_flight_count() >= MAX_IN_FLIGHT {
            return None;
        }
        let index = self.queue.iter().position(|id| {
            self.requests
                .iter()
                .find(|request| request.id == *id)
                .is_some_and(|request| {
                    request.state == RequestState::Queued && request.retry_at <= now_ms
                })
        })?;
        let id = self.queue.remove(index).expect("queued id was found");
        let request_index = self
            .requests
            .iter()
            .position(|request| request.id == id)
            .expect("queued request exists");
        self.requests[request_index].state = RequestState::Sending;
        Some(self.outbound(&self.requests[request_index]))
    }

    pub(crate) fn sent(&mut self, id: u64, now_ms: u64, renewal: bool) {
        if renewal {
            if self.accept == Some(id) {
                self.accept_last_sent = now_ms;
                self.accept_retry_at = 0;
            }
            return;
        }
        let Some(request) = self
            .requests
            .iter_mut()
            .find(|request| request.id == id && request.state == RequestState::Sending)
        else {
            return;
        };
        request.state = RequestState::InFlight;
        request.retry_at = 0;
        if request.kind == RequestKind::Accept {
            self.accept_last_sent = now_ms;
            self.accept_retry_at = 0;
        }
    }

    pub(crate) fn congested(&mut self, id: u64, now_ms: u64, renewal: bool) {
        if renewal {
            if self.accept == Some(id) {
                self.accept_retry_at = now_ms.saturating_add(RETRY_DELAY_MS);
            }
            return;
        }
        let Some(request) = self
            .requests
            .iter_mut()
            .find(|request| request.id == id && request.state == RequestState::Sending)
        else {
            return;
        };
        request.state = RequestState::Queued;
        request.retry_at = now_ms.saturating_add(RETRY_DELAY_MS);
        self.queue.push_front(id);
    }

    pub(crate) fn next_timeout(&self, now_ms: u64) -> Option<u64> {
        let mut deadline = None;
        if let Some(id) = self.accept {
            if self
                .requests
                .iter()
                .any(|request| request.id == id && request.state == RequestState::InFlight)
                && self.open_count() < MAX_OPEN_CONNECTIONS
            {
                deadline = Some(self.accept_last_sent.saturating_add(ACCEPT_RENEW_MS));
            }
            if self.accept_retry_at > now_ms {
                deadline = Some(deadline.map_or(self.accept_retry_at, |current| {
                    current.min(self.accept_retry_at)
                }));
            }
        }
        for request in &self.requests {
            if request.state == RequestState::Queued && request.retry_at > now_ms {
                deadline = Some(
                    deadline.map_or(request.retry_at, |current| current.min(request.retry_at)),
                );
            }
        }
        deadline.map(|deadline| deadline.saturating_sub(now_ms))
    }

    pub(crate) fn reply(&mut self, reply: Reply, data: Vec<u8>) -> Result<(), TcpClientError> {
        match reply {
            Reply::Accepted { conn, .. } => self.on_accepted(conn),
            Reply::Sent { conn, accepted } => self.on_sent(conn, accepted as usize),
            Reply::Data { conn, length, .. } => self.on_data(conn, length as usize, data),
            Reply::Closed { conn, reason } => self.on_closed(conn, reason.into()),
            Reply::Ack { conn } => self.on_ack(conn),
            Reply::Err { code, conn } => self.on_err(conn, code.into()),
            Reply::Connected { .. } | Reply::Listening { .. } | Reply::Shared { .. } => {
                Err(TcpClientError::Protocol)
            }
        }
    }

    pub(crate) fn pop_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub(crate) fn take_completed(&mut self) -> Vec<u64> {
        core::mem::take(&mut self.completed)
    }

    fn on_accepted(&mut self, conn: u32) -> Result<(), TcpClientError> {
        let Some(request_index) = self.accept.and_then(|id| self.request_index(id)) else {
            return Err(TcpClientError::Protocol);
        };
        if self.requests[request_index].state != RequestState::InFlight {
            return Err(TcpClientError::Protocol);
        }
        self.complete_request(request_index);
        if self.open_count() >= MAX_OPEN_CONNECTIONS {
            self.connections.push(ConnectionState::new(conn));
            let index = self.connections.len() - 1;
            self.connections[index].peer_closed = true;
            self.ensure_close(conn);
            self.events.push_back(Event::Failed {
                conn,
                error: TcpClientError::TooManyConnections,
            });
            return Ok(());
        }
        self.connections.push(ConnectionState::new(conn));
        let index = self.connections.len() - 1;
        let recv = self.new_request(RequestKind::Recv, conn, Vec::new());
        self.connections[index].recv = Some(recv);
        self.events.push_back(Event::Accepted { conn });
        self.ensure_accept();
        Ok(())
    }

    fn on_sent(&mut self, conn: u32, accepted: usize) -> Result<(), TcpClientError> {
        let Some(index) = self.find_in_flight(conn, RequestKind::Send) else {
            if self.connection_inactive(conn) {
                return Ok(());
            }
            return Err(TcpClientError::Protocol);
        };
        let expected = self.requests[index].payload.len();
        self.complete_request(index);
        let Some(connection_index) = self.connection_index(conn) else {
            return Err(TcpClientError::Protocol);
        };
        let Some(operation) = self.connections[connection_index].send.as_mut() else {
            return Err(TcpClientError::Protocol);
        };
        if accepted == 0 || accepted > expected {
            self.connections[connection_index].send = None;
            return Err(TcpClientError::Protocol);
        }
        operation.offset += accepted;
        let finished = operation.offset == operation.bytes.len();
        let inactive = self.connections[connection_index].inactive();
        if finished || inactive {
            self.connections[connection_index].send = None;
        }
        if finished && !inactive {
            self.events.push_back(Event::Written { conn });
        } else if !finished && !inactive {
            self.queue_send_chunk(conn);
        }
        self.maybe_remove_connection(conn);
        Ok(())
    }

    fn on_data(&mut self, conn: u32, length: usize, data: Vec<u8>) -> Result<(), TcpClientError> {
        let Some(index) = self.find_in_flight(conn, RequestKind::Recv) else {
            if self.connection_inactive(conn) {
                return Ok(());
            }
            return Err(TcpClientError::Protocol);
        };
        if data.len() != length {
            return Err(TcpClientError::Protocol);
        }
        self.complete_request(index);
        if !self.connection_inactive(conn) {
            self.events.push_back(Event::Data { conn, bytes: data });
        }
        self.maybe_remove_connection(conn);
        Ok(())
    }

    fn on_closed(&mut self, conn: u32, error: TcpClientError) -> Result<(), TcpClientError> {
        let kind = if self.find_in_flight(conn, RequestKind::Send).is_some() {
            Some(RequestKind::Send)
        } else if self.find_in_flight(conn, RequestKind::Recv).is_some() {
            Some(RequestKind::Recv)
        } else {
            None
        };
        if let Some(kind) = kind {
            let index = self
                .find_in_flight(conn, kind)
                .expect("the selected request is pending");
            self.complete_request(index);
            if let Some(connection_index) = self.connection_index(conn) {
                match kind {
                    RequestKind::Send => self.connections[connection_index].send = None,
                    RequestKind::Recv => self.connections[connection_index].recv = None,
                    _ => {}
                }
                if !self.connections[connection_index].inactive() {
                    self.connections[connection_index].failed = true;
                    self.events.push_back(Event::Failed { conn, error });
                }
            }
        } else if !self.connection_inactive(conn) {
            return Err(TcpClientError::Protocol);
        }
        if let Some(index) = self.connection_index(conn) {
            self.connections[index].peer_closed = true;
        }
        self.cancel_queued(conn);
        self.ensure_close(conn);
        self.maybe_remove_connection(conn);
        self.ensure_accept();
        Ok(())
    }

    fn on_ack(&mut self, conn: u32) -> Result<(), TcpClientError> {
        let index = self
            .find_in_flight(conn, RequestKind::Close)
            .or_else(|| self.find_in_flight(conn, RequestKind::Abort));
        let Some(index) = index else {
            if self.connection_inactive(conn) {
                return Ok(());
            }
            return Err(TcpClientError::Protocol);
        };
        self.complete_request(index);
        if let Some(connection_index) = self.connection_index(conn) {
            self.connections[connection_index].retired = true;
        }
        self.maybe_remove_connection(conn);
        self.ensure_accept();
        Ok(())
    }

    fn on_err(&mut self, conn: u32, error: TcpClientError) -> Result<(), TcpClientError> {
        if conn == 0 || conn == self.listener {
            if let Some(id) = self.accept {
                if let Some(index) = self.request_index(id) {
                    if self.requests[index].state == RequestState::InFlight {
                        self.complete_request(index);
                        self.events.push_back(Event::Failed { conn: 0, error });
                        return Ok(());
                    }
                }
            }
        }
        let Some(index) = self.oldest_in_flight(conn) else {
            if self.connection_inactive(conn) {
                return Ok(());
            }
            return Err(TcpClientError::Protocol);
        };
        let kind = self.requests[index].kind;
        self.complete_request(index);
        let Some(connection_index) = self.connection_index(conn) else {
            return Err(TcpClientError::Protocol);
        };
        let already_failed = self.connections[connection_index].failed
            || self.connections[connection_index].peer_closed
            || self.connections[connection_index].retired;
        match kind {
            RequestKind::Send => self.connections[connection_index].send = None,
            RequestKind::Recv => self.connections[connection_index].recv = None,
            RequestKind::Close | RequestKind::Abort => {
                self.connections[connection_index].closing = false;
            }
            RequestKind::Accept => {}
        }
        let bad_connection = error == TcpClientError::BadConnection;
        if bad_connection {
            self.connections[connection_index].peer_closed = true;
            self.connections[connection_index].retired = true;
            self.cancel_queued(conn);
        }
        let suppress = already_failed
            || (self.connections[connection_index].closing
                && !(matches!(kind, RequestKind::Close | RequestKind::Abort)
                    && error != TcpClientError::BadConnection));
        if !suppress {
            self.connections[connection_index].failed = true;
            self.cancel_queued(conn);
            self.events.push_back(Event::Failed { conn, error });
        }
        self.maybe_remove_connection(conn);
        if bad_connection {
            self.ensure_accept();
        }
        Ok(())
    }

    fn ensure_accept(&mut self) {
        if self.accept.is_some() || self.open_count() >= MAX_OPEN_CONNECTIONS {
            return;
        }
        let id = self.new_request(RequestKind::Accept, self.listener, Vec::new());
        self.accept = Some(id);
    }

    fn ensure_close(&mut self, conn: u32) {
        let Some(index) = self.connection_index(conn) else {
            return;
        };
        if self.connections[index].close.is_some() || self.connections[index].retired {
            return;
        }
        let id = self.new_request(RequestKind::Close, conn, Vec::new());
        self.connections[index].close = Some(id);
    }

    fn queue_send_chunk(&mut self, conn: u32) {
        let Some(connection_index) = self.connection_index(conn) else {
            return;
        };
        if self.connections[connection_index].inactive() {
            return;
        }
        let Some(operation) = self.connections[connection_index].send.as_mut() else {
            return;
        };
        if operation.request.is_some() || operation.offset >= operation.bytes.len() {
            return;
        }
        let start = operation.offset;
        let end = (start + MAX_PAYLOAD_BYTES).min(operation.bytes.len());
        let payload = operation.bytes[start..end].to_vec();
        let id = self.new_request(RequestKind::Send, conn, payload);
        self.connections[connection_index]
            .send
            .as_mut()
            .expect("send operation remains")
            .request = Some(id);
    }

    fn cancel_queued(&mut self, conn: u32) {
        let canceled: Vec<u64> = self
            .requests
            .iter()
            .filter(|request| {
                request.conn == conn
                    && request.state == RequestState::Queued
                    && request.kind != RequestKind::Accept
            })
            .map(|request| request.id)
            .collect();
        for id in canceled {
            self.queue.retain(|queued| *queued != id);
            let Some(index) = self.request_index(id) else {
                continue;
            };
            let request = self.requests.remove(index);
            if let Some(connection_index) = self.connection_index(conn) {
                match request.kind {
                    RequestKind::Send => {
                        if self.connections[connection_index]
                            .send
                            .as_ref()
                            .is_some_and(|operation| operation.request == Some(id))
                        {
                            self.connections[connection_index].send = None;
                        }
                    }
                    RequestKind::Recv => {
                        if self.connections[connection_index].recv == Some(id) {
                            self.connections[connection_index].recv = None;
                        }
                    }
                    RequestKind::Close | RequestKind::Abort => {
                        if self.connections[connection_index].close == Some(id) {
                            self.connections[connection_index].close = None;
                        }
                    }
                    RequestKind::Accept => {}
                }
            }
        }
    }

    fn complete_request(&mut self, index: usize) -> Request {
        let request = self.requests.remove(index);
        self.queue.retain(|queued| *queued != request.id);
        self.completed.push(request.id);
        match request.kind {
            RequestKind::Accept => {
                if self.accept == Some(request.id) {
                    self.accept = None;
                    self.accept_retry_at = 0;
                }
            }
            RequestKind::Recv => {
                if let Some(connection) = self.connection_mut(request.conn) {
                    if connection.recv == Some(request.id) {
                        connection.recv = None;
                    }
                }
            }
            RequestKind::Send => {
                if let Some(connection) = self.connection_mut(request.conn) {
                    if connection
                        .send
                        .as_ref()
                        .is_some_and(|operation| operation.request == Some(request.id))
                    {
                        if let Some(operation) = connection.send.as_mut() {
                            operation.request = None;
                        }
                    }
                }
            }
            RequestKind::Close | RequestKind::Abort => {
                if let Some(connection) = self.connection_mut(request.conn) {
                    if connection.close == Some(request.id) {
                        connection.close = None;
                    }
                }
            }
        }
        request
    }

    fn maybe_remove_connection(&mut self, conn: u32) {
        let Some(index) = self.connection_index(conn) else {
            return;
        };
        if !self.connections[index].retired {
            return;
        }
        if self
            .requests
            .iter()
            .any(|request| request.conn == conn && request.state != RequestState::Queued)
        {
            return;
        }
        if self.requests.iter().any(|request| request.conn == conn) {
            return;
        }
        self.connections.remove(index);
    }

    fn outbound(&self, request: &Request) -> Outbound {
        match request.kind {
            RequestKind::Accept => Outbound::Accept {
                id: request.id,
                listener: request.conn,
                renewal: false,
            },
            RequestKind::Recv => Outbound::Recv {
                id: request.id,
                conn: request.conn,
                max: MAX_PAYLOAD_BYTES as u16,
            },
            RequestKind::Send => Outbound::Send {
                id: request.id,
                conn: request.conn,
                bytes: request.payload.clone(),
            },
            RequestKind::Close => Outbound::Close {
                id: request.id,
                conn: request.conn,
            },
            RequestKind::Abort => Outbound::Abort {
                id: request.id,
                conn: request.conn,
            },
        }
    }

    fn accept_renewal_due(&self, now_ms: u64) -> bool {
        let Some(id) = self.accept else {
            return false;
        };
        if self.open_count() >= MAX_OPEN_CONNECTIONS || now_ms < self.accept_retry_at {
            return false;
        }
        self.requests.iter().any(|request| {
            request.id == id
                && request.state == RequestState::InFlight
                && now_ms >= self.accept_last_sent.saturating_add(ACCEPT_RENEW_MS)
        })
    }

    fn new_request(&mut self, kind: RequestKind, conn: u32, payload: Vec<u8>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.requests.push(Request {
            id,
            conn,
            kind,
            state: RequestState::Queued,
            retry_at: 0,
            payload,
        });
        self.queue.push_back(id);
        id
    }

    fn request_index(&self, id: u64) -> Option<usize> {
        self.requests.iter().position(|request| request.id == id)
    }

    fn find_in_flight(&self, conn: u32, kind: RequestKind) -> Option<usize> {
        self.requests.iter().position(|request| {
            request.conn == conn && request.kind == kind && request.state == RequestState::InFlight
        })
    }

    fn oldest_in_flight(&self, conn: u32) -> Option<usize> {
        self.requests
            .iter()
            .enumerate()
            .filter(|(_, request)| {
                request.conn == conn
                    && request.kind != RequestKind::Accept
                    && request.state == RequestState::InFlight
            })
            .min_by_key(|(_, request)| request.id)
            .map(|(index, _)| index)
    }

    fn connection_index(&self, conn: u32) -> Option<usize> {
        self.connections
            .iter()
            .position(|connection| connection.id == conn)
    }

    fn connection_mut(&mut self, conn: u32) -> Option<&mut ConnectionState> {
        let index = self.connection_index(conn)?;
        Some(&mut self.connections[index])
    }

    fn connection_inactive(&self, conn: u32) -> bool {
        self.connection_index(conn)
            .is_some_and(|index| self.connections[index].inactive())
    }

    fn open_count(&self) -> usize {
        self.connections
            .iter()
            .filter(|connection| !connection.retired)
            .count()
    }

    fn in_flight_count(&self) -> usize {
        self.requests
            .iter()
            .filter(|request| request.state == RequestState::InFlight)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{ErrCode, Reason};
    use alloc::vec;

    const LISTENER: u32 = 0x8000_0001;

    fn state() -> EventState {
        EventState::new(LISTENER, 0)
    }

    fn dispatch_sent(state: &mut EventState, now_ms: u64) -> Outbound {
        let outbound = state.dispatch(now_ms).expect("an outbound request");
        state.sent(outbound.id(), now_ms, outbound.renewal());
        outbound
    }

    fn accept_connection(state: &mut EventState, conn: u32, now_ms: u64) -> Outbound {
        state
            .reply(
                Reply::Accepted {
                    conn,
                    address: [10, 0, 2, 2],
                    port: 1234,
                },
                Vec::new(),
            )
            .expect("accepted reply");
        assert_eq!(state.pop_event(), Some(Event::Accepted { conn }));
        state.take_completed();
        let recv = dispatch_sent(state, now_ms);
        if state.open_count() < MAX_OPEN_CONNECTIONS {
            let accept = dispatch_sent(state, now_ms);
            assert!(matches!(accept, Outbound::Accept { .. }));
        }
        recv
    }

    fn accept_all(state: &mut EventState, count: u32) {
        let accept = dispatch_sent(state, 0);
        assert!(matches!(accept, Outbound::Accept { .. }));
        for conn in 1..=count {
            let outbound = accept_connection(state, conn, 0);
            assert!(matches!(outbound, Outbound::Recv { conn: accepted, .. } if accepted == conn));
        }
    }

    #[test]
    fn accepted_queues_the_first_recv_before_the_next_accept() {
        let mut state = state();
        let accept = dispatch_sent(&mut state, 0);
        assert!(matches!(accept, Outbound::Accept { renewal: false, .. }));
        state
            .reply(
                Reply::Accepted {
                    conn: 7,
                    address: [10, 0, 2, 2],
                    port: 80,
                },
                Vec::new(),
            )
            .unwrap();
        assert_eq!(state.pop_event(), Some(Event::Accepted { conn: 7 }));
        assert!(matches!(
            dispatch_sent(&mut state, 0),
            Outbound::Recv {
                conn: 7,
                max: 4096,
                ..
            }
        ));
        assert!(matches!(
            dispatch_sent(&mut state, 0),
            Outbound::Accept { renewal: false, .. }
        ));
    }

    #[test]
    fn no_more_than_32_requests_are_in_flight() {
        let mut state = state();
        accept_all(&mut state, 24);
        for conn in 1..=8 {
            state.send(conn, &[conn as u8]).unwrap();
        }
        for _ in 0..8 {
            let outbound = dispatch_sent(&mut state, 0);
            assert!(matches!(outbound, Outbound::Send { .. }));
        }
        assert_eq!(state.in_flight_count(), MAX_IN_FLIGHT);
        state.send(9, &[9]).unwrap();
        assert!(state.dispatch(0).is_none());
        assert_eq!(state.in_flight_count(), MAX_IN_FLIGHT);
    }

    #[test]
    fn the_twenty_fourth_connection_stops_accept_and_a_close_restarts_it() {
        let mut state = state();
        accept_all(&mut state, 24);
        assert_eq!(state.open_count(), MAX_OPEN_CONNECTIONS);
        assert!(state.accept.is_none());
        state.close(1, false).unwrap();
        let close = dispatch_sent(&mut state, 0);
        assert!(matches!(close, Outbound::Close { conn: 1, .. }));
        state.reply(Reply::Ack { conn: 1 }, Vec::new()).unwrap();
        state.take_completed();
        assert!(state.accept.is_some());
        assert!(matches!(
            dispatch_sent(&mut state, 0),
            Outbound::Accept { .. }
        ));
    }

    #[test]
    fn close_before_pump_defers_accept_until_close_clears_the_handed_mark() {
        let mut state = state();
        let accept = dispatch_sent(&mut state, 0);
        assert!(matches!(accept, Outbound::Accept { .. }));
        state
            .reply(
                Reply::Accepted {
                    conn: 1,
                    address: [10, 0, 2, 2],
                    port: 80,
                },
                Vec::new(),
            )
            .unwrap();
        assert_eq!(state.pop_event(), Some(Event::Accepted { conn: 1 }));
        state.close(1, false).unwrap();
        assert!(matches!(
            dispatch_sent(&mut state, 0),
            Outbound::Close { conn: 1, .. }
        ));
        assert!(matches!(
            dispatch_sent(&mut state, 0),
            Outbound::Accept { renewal: false, .. }
        ));
    }

    #[test]
    fn partial_sent_replies_send_the_remainder_before_written() {
        let mut state = state();
        accept_all(&mut state, 1);
        state.send(1, &[9u8; 5000]).unwrap();
        let first = dispatch_sent(&mut state, 0);
        let Outbound::Send { bytes, .. } = first else {
            panic!("expected a send")
        };
        assert_eq!(bytes.len(), MAX_PAYLOAD_BYTES);
        state
            .reply(
                Reply::Sent {
                    conn: 1,
                    accepted: 100,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        assert_eq!(state.pop_event(), None);
        let second = dispatch_sent(&mut state, 0);
        let Outbound::Send { bytes, .. } = second else {
            panic!("expected the remainder")
        };
        assert_eq!(bytes.len(), MAX_PAYLOAD_BYTES);
        assert!(bytes.iter().all(|byte| *byte == 9));
        state
            .reply(
                Reply::Sent {
                    conn: 1,
                    accepted: MAX_PAYLOAD_BYTES as u16,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        let third = dispatch_sent(&mut state, 0);
        let Outbound::Send { bytes, .. } = third else {
            panic!("expected the final chunk")
        };
        assert_eq!(bytes.len(), 804);
        state
            .reply(
                Reply::Sent {
                    conn: 1,
                    accepted: 804,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        assert_eq!(state.pop_event(), Some(Event::Written { conn: 1 }));
    }

    #[test]
    fn a_sent_reply_cannot_accept_beyond_its_chunk() {
        let mut state = state();
        accept_all(&mut state, 1);
        state.send(1, &[9u8; 5000]).unwrap();
        let first = dispatch_sent(&mut state, 0);
        let Outbound::Send { .. } = first else {
            panic!("expected a send")
        };
        assert_eq!(
            state.reply(
                Reply::Sent {
                    conn: 1,
                    accepted: (MAX_PAYLOAD_BYTES + 1) as u16,
                },
                Vec::new(),
            ),
            Err(TcpClientError::Protocol)
        );
    }

    #[test]
    fn closed_answers_each_pending_request_and_is_dropped_after_local_close() {
        let mut state = state();
        accept_all(&mut state, 1);
        state.send(1, &[1, 2, 3]).unwrap();
        let send = dispatch_sent(&mut state, 0);
        assert!(matches!(send, Outbound::Send { .. }));
        state.close(1, false).unwrap();
        let close = dispatch_sent(&mut state, 0);
        assert!(matches!(close, Outbound::Close { conn: 1, .. }));
        state.reply(Reply::Ack { conn: 1 }, Vec::new()).unwrap();
        state.take_completed();
        for _ in 0..2 {
            state
                .reply(
                    Reply::Closed {
                        conn: 1,
                        reason: Reason::Reset,
                    },
                    Vec::new(),
                )
                .unwrap();
            state.take_completed();
        }
        assert_eq!(state.pop_event(), None);
        assert!(
            state.requests.is_empty()
                || state
                    .requests
                    .iter()
                    .all(|request| request.kind == RequestKind::Accept)
        );
        assert!(state.connections.is_empty());
    }

    #[test]
    fn a_peer_closed_reply_produces_failed_and_releases_the_connection() {
        let mut state = state();
        accept_all(&mut state, 1);
        state
            .reply(
                Reply::Closed {
                    conn: 1,
                    reason: Reason::Reset,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        assert_eq!(
            state.pop_event(),
            Some(Event::Failed {
                conn: 1,
                error: TcpClientError::Reset
            })
        );
        let close = dispatch_sent(&mut state, 0);
        assert!(matches!(close, Outbound::Close { conn: 1, .. }));
        state.reply(Reply::Ack { conn: 1 }, Vec::new()).unwrap();
        state.take_completed();
        assert!(state.connections.is_empty());
    }

    #[test]
    fn a_reset_reports_one_failure_and_drops_later_replies() {
        let mut state = state();
        accept_all(&mut state, 1);
        state.send(1, &[1, 2, 3]).unwrap();
        let send = dispatch_sent(&mut state, 0);
        assert!(matches!(send, Outbound::Send { .. }));
        for _ in 0..2 {
            state
                .reply(
                    Reply::Closed {
                        conn: 1,
                        reason: Reason::Reset,
                    },
                    Vec::new(),
                )
                .unwrap();
            state.take_completed();
        }
        assert_eq!(
            state.pop_event(),
            Some(Event::Failed {
                conn: 1,
                error: TcpClientError::Reset
            })
        );
        assert_eq!(state.pop_event(), None);
        let close = dispatch_sent(&mut state, 0);
        assert!(matches!(close, Outbound::Close { conn: 1, .. }));
        state
            .reply(
                Reply::Err {
                    code: ErrCode::BadConnection,
                    conn: 1,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        assert_eq!(state.pop_event(), None);
        assert!(state.connections.is_empty());
    }

    #[test]
    fn congested_requeues_without_consuming_an_in_flight_slot() {
        let mut state = state();
        let accept = state.dispatch(0).unwrap();
        state.congested(accept.id(), 0, accept.renewal());
        assert_eq!(state.in_flight_count(), 0);
        assert_eq!(state.next_timeout(0), Some(RETRY_DELAY_MS));
        assert!(state.dispatch(RETRY_DELAY_MS - 1).is_none());
        let retry = dispatch_sent(&mut state, RETRY_DELAY_MS);
        assert!(matches!(retry, Outbound::Accept { .. }));
        assert_eq!(state.in_flight_count(), 1);
    }

    #[test]
    fn a_delayed_retry_blocks_later_accepts() {
        let mut state = state();
        let accept = dispatch_sent(&mut state, 0);
        assert!(matches!(accept, Outbound::Accept { .. }));
        state
            .reply(
                Reply::Accepted {
                    conn: 1,
                    address: [10, 0, 2, 2],
                    port: 80,
                },
                Vec::new(),
            )
            .unwrap();
        assert_eq!(state.pop_event(), Some(Event::Accepted { conn: 1 }));
        state.take_completed();
        let recv = state.dispatch(0).expect("the first receive");
        assert!(matches!(recv, Outbound::Recv { conn: 1, .. }));
        state.congested(recv.id(), 1, recv.renewal());
        assert!(state.dispatch(2).is_none());
        assert_eq!(state.next_timeout(2), Some(RETRY_DELAY_MS - 1));
        let retry = dispatch_sent(&mut state, 1 + RETRY_DELAY_MS);
        assert!(matches!(retry, Outbound::Recv { conn: 1, .. }));
    }

    #[test]
    fn accept_renewal_reuses_its_request_and_updates_the_deadline() {
        let mut state = state();
        let accept = dispatch_sent(&mut state, 0);
        assert!(matches!(accept, Outbound::Accept { .. }));
        let renewal = state.dispatch(ACCEPT_RENEW_MS).unwrap();
        assert!(matches!(renewal, Outbound::Accept { renewal: true, .. }));
        state.sent(renewal.id(), ACCEPT_RENEW_MS, true);
        assert_eq!(state.in_flight_count(), 1);
        assert_eq!(state.next_timeout(ACCEPT_RENEW_MS), Some(ACCEPT_RENEW_MS));
        let next = state.dispatch(2 * ACCEPT_RENEW_MS).unwrap();
        assert!(matches!(next, Outbound::Accept { renewal: true, .. }));
    }

    #[test]
    fn data_is_an_event_and_an_empty_data_is_eof() {
        let mut state = state();
        accept_all(&mut state, 1);
        state
            .reply(
                Reply::Data {
                    conn: 1,
                    token: 4,
                    length: 3,
                },
                vec![4, 5, 6],
            )
            .unwrap();
        state.take_completed();
        assert_eq!(
            state.pop_event(),
            Some(Event::Data {
                conn: 1,
                bytes: vec![4, 5, 6]
            })
        );
        state.recv(1).unwrap();
        let recv = dispatch_sent(&mut state, 0);
        assert!(matches!(recv, Outbound::Recv { .. }));
        state
            .reply(
                Reply::Data {
                    conn: 1,
                    token: 0,
                    length: 0,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        assert_eq!(
            state.pop_event(),
            Some(Event::Data {
                conn: 1,
                bytes: Vec::new()
            })
        );
    }

    #[test]
    fn server_errors_name_the_failed_connection() {
        let mut state = state();
        accept_all(&mut state, 1);
        state
            .reply(
                Reply::Err {
                    code: ErrCode::Busy,
                    conn: 1,
                },
                Vec::new(),
            )
            .unwrap();
        state.take_completed();
        assert_eq!(
            state.pop_event(),
            Some(Event::Failed {
                conn: 1,
                error: TcpClientError::Busy
            })
        );
    }
}
