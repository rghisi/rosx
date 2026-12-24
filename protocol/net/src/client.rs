use crate::wire::{
    self, MAC_BYTES, MAX_ETHERNET_BYTES, MIN_ETHERNET_BYTES, NetError, Reply, Request, Stats,
};
use alloc::vec::Vec;
use usrlib::error::DataError;
use usrlib::ipc::{Channel, Connection, IpcError, KernelTransport, Retry, read_data};

const CONNECT_ATTEMPTS: u32 = 50;

#[derive(Debug)]
pub enum ClientError {
    Net(NetError),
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

pub struct Ne2k {
    connection: Connection<KernelTransport>,
}

impl Ne2k {
    pub fn connect() -> Result<Ne2k, ClientError> {
        let connection = Connection::<KernelTransport>::connect_with(
            wire::SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )?;
        Ok(Ne2k { connection })
    }

    pub fn mac(&self) -> Result<[u8; MAC_BYTES], ClientError> {
        let frame = self.transact(Request::Mac)?;
        match Reply::decode(&frame).map_err(ClientError::Net)? {
            Reply::Mac(address) => Ok(address),
            Reply::Err { error } => Err(ClientError::Net(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn send(&self, frame: &[u8]) -> Result<(), ClientError> {
        if frame.len() > MAX_ETHERNET_BYTES {
            return Err(ClientError::Net(NetError::Oversize));
        }
        if frame.len() < MIN_ETHERNET_BYTES {
            return Err(ClientError::Net(NetError::Undersize));
        }
        let object = self.connection.attach(frame)?;
        let reply = self.transact(Request::Send {
            token: object.token(),
            length: frame.len() as u16,
        })?;
        drop(object);
        match Reply::decode(&reply).map_err(ClientError::Net)? {
            Reply::Ack => Ok(()),
            Reply::Err { error } => Err(ClientError::Net(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn poll(&self) -> Result<Option<Vec<u8>>, ClientError> {
        let frame = self.transact(Request::Poll)?;
        match Reply::decode(&frame).map_err(ClientError::Net)? {
            Reply::Data { token, length } => {
                let payload = read_data(token)?;
                if payload.len() != length as usize {
                    return Err(ClientError::Protocol);
                }
                Ok(Some(payload))
            }
            Reply::NoFrame => Ok(None),
            Reply::Err { error } => Err(ClientError::Net(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn stats(&self) -> Result<Stats, ClientError> {
        let frame = self.transact(Request::Stats)?;
        match Reply::decode(&frame).map_err(ClientError::Net)? {
            Reply::Stats(stats) => Ok(stats),
            Reply::Err { error } => Err(ClientError::Net(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn watch(self) -> Result<NicLink, ClientError> {
        let frame = Request::Watch.encode().map_err(ClientError::Net)?;
        let (channel, message) = self.connection.subscribe(&frame)?;
        match Reply::decode(message.data()).map_err(ClientError::Net)? {
            Reply::Ack => Ok(NicLink { channel }),
            Reply::Err { error } => Err(ClientError::Net(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    fn transact(&self, request: Request) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let frame = request.encode().map_err(ClientError::Net)?;
        let message = self.connection.call(&frame)?;
        Ok(*message.data())
    }
}

#[derive(Debug)]
pub enum NicEvent {
    Frame(Vec<u8>),
    Reply,
}

pub struct NicLink {
    channel: Channel<KernelTransport>,
}

impl NicLink {
    pub fn channel(&self) -> &Channel<KernelTransport> {
        &self.channel
    }

    pub fn transmit(&self, frame: &[u8]) -> Result<(), ClientError> {
        let object = self.channel.attach(frame)?;
        let notice = Request::Send {
            token: object.token(),
            length: frame.len() as u16,
        }
        .encode()
        .map_err(ClientError::Net)?;
        self.channel.send_holding(&notice, object)?;
        Ok(())
    }

    pub fn next_event(&self) -> Result<NicEvent, ClientError> {
        let message = self.channel.receive()?;
        match Reply::decode(message.data()).map_err(ClientError::Net)? {
            Reply::PushFrame { token, length } => {
                let payload = read_data(token)?;
                if payload.len() != length as usize {
                    return Err(ClientError::Protocol);
                }
                Ok(NicEvent::Frame(payload))
            }
            Reply::Ack | Reply::Err { .. } => Ok(NicEvent::Reply),
            _ => Err(ClientError::Protocol),
        }
    }
}
