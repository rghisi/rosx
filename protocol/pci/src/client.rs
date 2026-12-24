use crate::wire::{self, PciError, Reply, Request, Slot};
use alloc::string::String;
use alloc::vec::Vec;
use usrlib::error::DataError;
use usrlib::ipc::{Connection, IpcError, KernelTransport, Retry, read_data};

const CONNECT_ATTEMPTS: u32 = 50;

#[derive(Debug)]
pub enum ClientError {
    Pci(PciError),
    Transport,
    NoConnection,
    NoDevice(String),
    Data(DataError),
    Protocol,
}

impl From<IpcError> for ClientError {
    fn from(error: IpcError) -> Self {
        match error {
            IpcError::ServiceNotFound => ClientError::NoConnection,
            IpcError::Data(data) => ClientError::Data(data),
            _ => ClientError::Transport,
        }
    }
}

pub struct Pci {
    connection: Connection,
}

impl Pci {
    pub fn connect() -> Result<Pci, ClientError> {
        let connection = Connection::<KernelTransport>::connect_with(
            wire::SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .map_err(|_| ClientError::NoConnection)?;
        Ok(Pci { connection })
    }

    fn transact(&self, request: Request) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let frame = request.encode().map_err(ClientError::Pci)?;
        let reply = self.connection.call(&frame).map_err(ClientError::from)?;
        if reply.connection().is_none() {
            return Err(ClientError::NoConnection);
        }
        Ok(*reply.data())
    }

    pub fn find(&self, vendor_id: u16, device_id: u16) -> Result<Option<Slot>, ClientError> {
        let frame = self.transact(Request::Find { vendor_id, device_id })?;
        match Reply::decode(&frame).map_err(ClientError::Pci)? {
            Reply::Slot(slot) => Ok(Some(slot)),
            Reply::Missing => Ok(None),
            Reply::Err { error } => Err(ClientError::Pci(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn enable(&self, slot: &Slot) -> Result<Slot, ClientError> {
        let request = Request::Enable {
            bus: slot.bus,
            device: slot.device,
            function: slot.function,
        };
        let frame = self.transact(request)?;
        match Reply::decode(&frame).map_err(ClientError::Pci)? {
            Reply::Slot(updated) => Ok(updated),
            Reply::Missing => Err(ClientError::NoDevice(slot.location().unwrap_or_default())),
            Reply::Err { error } => Err(ClientError::Pci(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn list(&self, bus: u8) -> Result<Vec<Slot>, ClientError> {
        let frame = self.transact(Request::List { bus })?;
        match Reply::decode(&frame).map_err(ClientError::Pci)? {
            Reply::List { token, entries } => {
                let slots = wire::decode_slots_table(&read_data(token).map_err(ClientError::from)?)
                    .map_err(ClientError::Pci)?;
                if slots.len() != entries as usize {
                    return Err(ClientError::Protocol);
                }
                Ok(slots)
            }
            Reply::Err { error } => Err(ClientError::Pci(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn disconnect(self) {
        drop(self.connection);
    }
}
