use crate::wire::{self, IPV4_BYTES, IpError, Neighbour, Reply, Request, Status};
use alloc::format;
use alloc::vec::Vec;
use usrlib::error::DataError;
use usrlib::handle::{UserConnectionHandle, UserDataHandle, UserFutureHandle};
use usrlib::ipc::ipc_connect_class;
use usrlib::syscall::Syscall;

const CONNECT_ATTEMPTS: usize = 50;
const CONNECT_RETRY_DELAY_MS: u64 = 100;
const DATA_READ_CHUNK_BYTES: usize = 4096;

#[derive(Debug)]
pub enum ClientError {
    Ip(IpError),
    Transport,
    NoConnection,
    Data(DataError),
    Protocol,
}

fn data_token(handle: &UserDataHandle) -> u32 {
    u32::from_str_radix(&format!("{}", handle), 16).expect("canonical data token")
}

fn drain_data_object(token: u32) -> Result<Vec<u8>, ClientError> {
    let mut payload = Vec::new();
    loop {
        let mut chunk = [0u8; DATA_READ_CHUNK_BYTES];
        let copied =
            Syscall::ipc_data_read(token as usize, &mut chunk).map_err(ClientError::Data)?;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpEvent {
    Datagram {
        source: [u8; IPV4_BYTES],
        protocol: u8,
        payload: Vec<u8>,
    },
    Unreachable {
        destination: [u8; IPV4_BYTES],
        reason: wire::UnreachableReason,
    },
    Ack,
    Status(Status),
    Error(IpError),
}

pub struct Ip {
    connection: UserConnectionHandle,
    outbound: Vec<UserDataHandle>,
}

impl Ip {
    pub fn connect() -> Result<Ip, ClientError> {
        for _ in 0..CONNECT_ATTEMPTS {
            if let Ok(connection) = ipc_connect_class(wire::SERVICE_NAME) {
                return Ok(Ip {
                    connection,
                    outbound: Vec::new(),
                });
            }
            Syscall::sleep(CONNECT_RETRY_DELAY_MS);
        }
        Err(ClientError::NoConnection)
    }

    pub fn connection(&self) -> UserConnectionHandle {
        self.connection
    }

    pub fn status(&mut self) -> Result<Status, ClientError> {
        let frame = self.transact(Request::Status)?;
        match Reply::decode(&frame).map_err(ClientError::Ip)? {
            Reply::Status(status) => Ok(status),
            Reply::Err { error } => Err(ClientError::Ip(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn configure(
        &mut self,
        address: [u8; IPV4_BYTES],
        prefix_len: u8,
        gateway: Option<[u8; IPV4_BYTES]>,
    ) -> Result<(), ClientError> {
        let frame = self.transact(Request::Config {
            address,
            prefix_len,
            gateway,
        })?;
        match Reply::decode(&frame).map_err(ClientError::Ip)? {
            Reply::Ack => Ok(()),
            Reply::Err { error } => Err(ClientError::Ip(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn neighbours(&mut self) -> Result<Vec<Neighbour>, ClientError> {
        let frame = self.transact(Request::Neigh)?;
        match Reply::decode(&frame).map_err(ClientError::Ip)? {
            Reply::Neigh { token, entries } => {
                let blob = drain_data_object(token)?;
                let neighbours = wire::decode_neighbours_table(&blob).map_err(ClientError::Ip)?;
                if neighbours.len() != entries as usize {
                    return Err(ClientError::Protocol);
                }
                Ok(neighbours)
            }
            Reply::Err { error } => Err(ClientError::Ip(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn subscribe(&mut self, icmp_kind: u8) -> Result<(), ClientError> {
        let frame = self.transact(Request::Subscribe { icmp_kind })?;
        match Reply::decode(&frame).map_err(ClientError::Ip)? {
            Reply::Ack => Ok(()),
            Reply::Err { error } => Err(ClientError::Ip(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn request_claim(&mut self, protocol: u8) -> Result<(), ClientError> {
        send_request(Request::SubscribeProtocol { protocol }, |frame| {
            Syscall::ipc_send(self.connection, frame).map_err(|_| ())
        })
    }

    pub fn request_status(&mut self) -> Result<(), ClientError> {
        send_request(Request::Status, |frame| {
            Syscall::ipc_send(self.connection, frame).map_err(|_| ())
        })
    }

    pub fn send_ip(
        &mut self,
        destination: [u8; IPV4_BYTES],
        protocol: u8,
        payload: &[u8],
    ) -> Result<(), ClientError> {
        if payload.is_empty() || payload.len() > wire::MAX_IP_PAYLOAD_BYTES {
            return Err(ClientError::Ip(IpError::Oversize));
        }
        let object =
            Syscall::ipc_data_write(self.connection, payload).map_err(ClientError::Data)?;
        let frame = Request::SendIp {
            destination,
            protocol,
            token: data_token(&object),
            length: payload.len() as u16,
        }
        .encode()
        .map_err(ClientError::Ip)?;
        Syscall::ipc_send(self.connection, &frame).map_err(|_| ClientError::Transport)?;
        self.outbound.push(object);
        Ok(())
    }

    pub fn receive_future(&self) -> Result<UserFutureHandle, ClientError> {
        Syscall::ipc_receive_message(self.connection).ok_or(ClientError::Transport)
    }

    pub fn consume_receive(&mut self, future: UserFutureHandle) -> Result<IpEvent, ClientError> {
        let received = Syscall::wait_for_message(future).map_err(|_| ClientError::Transport)?;
        if received.connection().is_none() {
            return Err(ClientError::NoConnection);
        }
        self.release_outbound();
        dispatch_push(received.data())
    }

    pub fn receive(&mut self) -> Result<IpEvent, ClientError> {
        let future = self.receive_future()?;
        self.consume_receive(future)
    }

    pub fn disconnect(mut self) {
        for object in self.outbound.iter_mut() {
            let _ = object.release();
        }
        Syscall::ipc_disconnect(self.connection);
    }

    fn transact(&mut self, request: Request) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let frame = request.encode().map_err(ClientError::Ip)?;
        Syscall::ipc_send(self.connection, &frame).map_err(|_| ClientError::Transport)?;
        let future = Syscall::ipc_receive_message(self.connection).ok_or(ClientError::Transport)?;
        let received = Syscall::wait_for_message(future).map_err(|_| ClientError::Transport)?;
        if received.connection().is_none() {
            return Err(ClientError::NoConnection);
        }
        self.release_outbound();
        Ok(*received.data())
    }

    fn release_outbound(&mut self) {
        for object in self.outbound.iter_mut() {
            let _ = object.release();
        }
        self.outbound.clear();
    }
}

fn send_request(
    request: Request,
    mut send: impl FnMut(&[u8; wire::FRAME_BYTES]) -> Result<(), ()>,
) -> Result<(), ClientError> {
    let frame = request.encode().map_err(ClientError::Ip)?;
    send(&frame).map_err(|_| ClientError::Transport)
}

fn dispatch_push(frame: &[u8; wire::FRAME_BYTES]) -> Result<IpEvent, ClientError> {
    match Reply::decode(frame).map_err(ClientError::Ip)? {
        Reply::PushDatagram {
            source,
            protocol,
            token,
            length,
        } => {
            let payload = drain_data_object(token)?;
            if payload.len() != length as usize {
                return Err(ClientError::Protocol);
            }
            Ok(IpEvent::Datagram {
                source,
                protocol,
                payload,
            })
        }
        Reply::PushUnreachable {
            destination,
            reason,
        } => Ok(IpEvent::Unreachable {
            destination,
            reason,
        }),
        Reply::Ack => Ok(IpEvent::Ack),
        Reply::Status(status) => Ok(IpEvent::Status(status)),
        Reply::Err { error } => Ok(IpEvent::Error(error)),
        Reply::Neigh { .. } => Err(ClientError::Protocol),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;

    const ADDR: [u8; IPV4_BYTES] = [10, 0, 2, 15];

    fn frame_of(reply: Reply) -> [u8; wire::FRAME_BYTES] {
        reply.encode().expect("reply encodes")
    }

    #[test]
    fn dispatch_returns_ack_status_and_error_replies_as_events() {
        assert_eq!(
            dispatch_push(&frame_of(Reply::Ack)).expect("ack"),
            IpEvent::Ack
        );
        let status = wire::Status {
            link: true,
            configured: false,
            address: ADDR,
            prefix_len: 0,
            gateway: None,
            mac: [0; 6],
            counters: wire::StatusCounters::default(),
        };
        assert_eq!(
            dispatch_push(&frame_of(Reply::Status(status))).expect("status"),
            IpEvent::Status(status)
        );
        assert_eq!(
            dispatch_push(&frame_of(Reply::Err {
                error: IpError::Claimed
            }))
            .expect("error reply is an event"),
            IpEvent::Error(IpError::Claimed)
        );
    }

    #[test]
    fn dispatch_still_returns_unreachable_pushes() {
        assert_eq!(
            dispatch_push(&frame_of(Reply::PushUnreachable {
                destination: ADDR,
                reason: wire::UnreachableReason::NoRoute,
            }))
            .expect("unreachable"),
            IpEvent::Unreachable {
                destination: ADDR,
                reason: wire::UnreachableReason::NoRoute,
            }
        );
    }

    #[test]
    fn send_only_requests_post_exactly_one_frame_and_nothing_else() {
        let sent: RefCell<Vec<[u8; wire::FRAME_BYTES]>> = RefCell::new(Vec::new());
        send_request(Request::SubscribeProtocol { protocol: 6 }, |frame| {
            sent.borrow_mut().push(*frame);
            Ok(())
        })
        .expect("send");
        send_request(Request::Status, |frame| {
            sent.borrow_mut().push(*frame);
            Ok(())
        })
        .expect("send");
        let frames = sent.into_inner();
        assert_eq!(frames.len(), 2);
        assert_eq!(
            Request::decode(&frames[0]),
            Ok(Request::SubscribeProtocol { protocol: 6 })
        );
        assert_eq!(Request::decode(&frames[1]), Ok(Request::Status));
    }

    #[test]
    fn send_only_reports_a_transport_failure() {
        let result = send_request(Request::Status, |_| Err(()));
        assert!(matches!(result, Err(ClientError::Transport)));
    }
}
