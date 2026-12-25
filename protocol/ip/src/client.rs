use crate::wire::{self, IPV4_BYTES, IpError, Neighbour, Reply, Request, Status};
use alloc::vec::Vec;
use core::time::Duration;
use usrlib::error::DataError;
use usrlib::ipc::{Channel, Connection, IpcError, KernelTransport, Retry, read_data};

const CONNECT_ATTEMPTS: u32 = 50;

#[derive(Debug)]
pub enum ClientError {
    Ip(IpError),
    Transport,
    NoConnection,
    Data(DataError),
    Protocol,
}

impl From<IpcError> for ClientError {
    fn from(error: IpcError) -> Self {
        match error {
            IpcError::Disconnected => Self::NoConnection,
            IpcError::ServiceNotFound => Self::NoConnection,
            IpcError::Data(error) => Self::Data(error),
            _ => Self::Transport,
        }
    }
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
    connection: Connection<KernelTransport>,
}

impl Ip {
    pub fn connect() -> Result<Ip, ClientError> {
        let connection = Connection::<KernelTransport>::connect_with(
            wire::SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )?;
        Ok(Ip { connection })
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
                let blob = read_data(token)?;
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

    pub fn subscribe(self, icmp_kind: u8) -> Result<IpStream, ClientError> {
        let frame = Request::Subscribe { icmp_kind }.encode().map_err(ClientError::Ip)?;
        let (channel, message) = self.connection.subscribe(&frame)?;
        match Reply::decode(message.data()).map_err(ClientError::Ip)? {
            Reply::Ack => Ok(IpStream { channel }),
            Reply::Err { error } => Err(ClientError::Ip(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn claim(self, protocol: u8) -> Result<IpStream, ClientError> {
        let frame = Request::SubscribeProtocol { protocol }.encode().map_err(ClientError::Ip)?;
        self.connection.notify(&frame)?;
        Ok(IpStream {
            channel: self.connection.into_channel(),
        })
    }

    fn transact(&mut self, request: Request) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let frame = request.encode().map_err(ClientError::Ip)?;
        let message = self.connection.call(&frame)?;
        Ok(*message.data())
    }
}

pub struct IpStream {
    channel: Channel<KernelTransport>,
}

impl IpStream {
    pub fn channel(&self) -> &Channel<KernelTransport> {
        &self.channel
    }

    pub fn send_ip(
        &self,
        destination: [u8; IPV4_BYTES],
        protocol: u8,
        payload: &[u8],
    ) -> Result<(), ClientError> {
        if payload.is_empty() || payload.len() > wire::MAX_IP_PAYLOAD_BYTES {
            return Err(ClientError::Ip(IpError::Oversize));
        }
        let object = self.channel.attach(payload)?;
        let frame = Request::SendIp {
            destination,
            protocol,
            token: object.token(),
            length: payload.len() as u16,
        }
        .encode()
        .map_err(ClientError::Ip)?;
        self.channel.send_holding(&frame, object)?;
        Ok(())
    }

    pub fn request_status(&self) -> Result<(), ClientError> {
        let frame = Request::Status.encode().map_err(ClientError::Ip)?;
        self.channel.send(&frame)?;
        Ok(())
    }

    pub fn receive(&self) -> Result<IpEvent, ClientError> {
        let message = self.channel.receive()?;
        dispatch_push(message.data())
    }

    pub fn receive_timeout(&self, limit: Duration) -> Result<Option<IpEvent>, ClientError> {
        let Some(message) = self.channel.receive_timeout(limit)? else {
            return Ok(None);
        };
        dispatch_push(message.data()).map(Some)
    }
}

fn dispatch_push(frame: &[u8; wire::FRAME_BYTES]) -> Result<IpEvent, ClientError> {
    match Reply::decode(frame).map_err(ClientError::Ip)? {
        Reply::PushDatagram {
            source,
            protocol,
            token,
            length,
        } => {
            let payload = read_data(token)?;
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
}
