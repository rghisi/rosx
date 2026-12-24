use crate::wire::{
    self, AtaError, Reply, Request, LBA28_MAX, MAX_SECTORS_PER_REQUEST, SECTOR_BYTES,
};
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::min;
use usrlib::error::DataError;
use usrlib::ipc::{Connection, IpcError, KernelTransport, Retry, read_data};

const CONNECT_ATTEMPTS: u32 = 50;

#[derive(Debug)]
pub enum ClientError {
    Ata(AtaError),
    Transport,
    NoConnection,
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

pub struct DriveIdentity {
    pub model: String,
    pub firmware_rev: String,
    pub sectors: u64,
}

fn lba28(lba: u64) -> Result<u32, ClientError> {
    if lba > LBA28_MAX as u64 {
        return Err(ClientError::Ata(AtaError::BadAddress));
    }
    Ok(lba as u32)
}

pub struct Ata {
    connection: Connection,
}

impl Ata {
    pub fn connect() -> Result<Ata, ClientError> {
        let connection = Connection::<KernelTransport>::connect_with(
            wire::SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .map_err(|_| ClientError::NoConnection)?;
        Ok(Ata { connection })
    }

    fn transact(&self, request: Request) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let frame = request.encode().map_err(ClientError::Ata)?;
        let reply = self.connection.call(&frame).map_err(ClientError::from)?;
        if reply.connection().is_none() {
            return Err(ClientError::NoConnection);
        }
        Ok(*reply.data())
    }

    pub fn identify(&self, drive: u8) -> Result<DriveIdentity, ClientError> {
        let frame = self.transact(Request::Identify { drive })?;
        match Reply::decode(&frame).map_err(ClientError::Ata)? {
            Reply::Ident {
                sectors,
                firmware_rev,
                model,
            } => Ok(DriveIdentity {
                model: String::from(model),
                firmware_rev: String::from(firmware_rev),
                sectors,
            }),
            Reply::Err { error, .. } => Err(ClientError::Ata(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn read(&self, drive: u8, lba: u64, sector_count: usize) -> Result<Vec<u8>, ClientError> {
        let mut payload = Vec::with_capacity(sector_count * SECTOR_BYTES);
        while payload.len() < sector_count * SECTOR_BYTES {
            let sectors_done = payload.len() / SECTOR_BYTES;
            let remaining = sector_count - sectors_done;
            let chunk_sectors = min(remaining, MAX_SECTORS_PER_REQUEST) as u8;
            let request = Request::Read {
                drive,
                lba: lba28(lba + sectors_done as u64)?,
                count: chunk_sectors,
            };
            let frame = self.transact(request)?;
            match Reply::decode(&frame).map_err(ClientError::Ata)? {
                Reply::Data { token, sectors } => {
                    let chunk = read_data(token).map_err(ClientError::from)?;
                    if chunk.len() != sectors as usize * SECTOR_BYTES {
                        return Err(ClientError::Protocol);
                    }
                    payload.extend_from_slice(&chunk);
                }
                Reply::Err { error, .. } => return Err(ClientError::Ata(error)),
                _ => return Err(ClientError::Protocol),
            }
        }
        Ok(payload)
    }

    pub fn write(&self, drive: u8, lba: u64, data: &[u8]) -> Result<(), ClientError> {
        if data.len() % SECTOR_BYTES != 0 {
            return Err(ClientError::Protocol);
        }
        let mut written = 0usize;
        while written < data.len() {
            let sectors_done = written / SECTOR_BYTES;
            let chunk_end = min(
                written + MAX_SECTORS_PER_REQUEST * SECTOR_BYTES,
                data.len(),
            );
            let chunk = &data[written..chunk_end];
            let object = self
                .connection
                .attach(chunk)
                .map_err(ClientError::from)?;
            let request = Request::Write {
                drive,
                lba: lba28(lba + sectors_done as u64)?,
                count: (chunk.len() / SECTOR_BYTES) as u8,
                token: object.token(),
            };
            let reply = self.transact(request);
            drop(object);
            match Reply::decode(&reply?).map_err(ClientError::Ata)? {
                Reply::Ack => written = chunk_end,
                Reply::Err { error, .. } => return Err(ClientError::Ata(error)),
                _ => return Err(ClientError::Protocol),
            }
        }
        Ok(())
    }

    pub fn flush(&self, drive: u8) -> Result<(), ClientError> {
        let frame = self.transact(Request::Flush { drive })?;
        match Reply::decode(&frame).map_err(ClientError::Ata)? {
            Reply::Ack => Ok(()),
            Reply::Err { error, .. } => Err(ClientError::Ata(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn disconnect(self) {
        drop(self.connection);
    }
}
