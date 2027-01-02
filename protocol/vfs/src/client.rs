use crate::wire::{self, Reply, Request, VfsError};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::min;
use usrlib::error::DataError;
use usrlib::ipc::{Connection, IpcError, KernelTransport, Retry, read_data, read_data_into};

pub use crate::wire::{EntityKind, MODE_CREATE, MODE_WRITE};

const CONNECT_ATTEMPTS: u32 = 50;
const DATA_READ_CHUNK_BYTES: usize = 4096;

#[derive(Debug)]
pub enum ClientError {
    Vfs(VfsError),
    Transport,
    NoConnection,
    Data(DataError),
    Protocol,
    Truncated,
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

fn listed_names(reply: Reply) -> Result<Vec<String>, ClientError> {
    match reply {
        Reply::Eof => Ok(Vec::new()),
        Reply::Listed { token, total } => {
            let payload = read_data(token).map_err(ClientError::from)?;
            if payload.len() as u32 != total {
                return Err(ClientError::Protocol);
            }
            let text = core::str::from_utf8(&payload).map_err(|_| ClientError::Protocol)?;
            Ok(text.split('\n').map(String::from).collect())
        }
        Reply::Err(error) => Err(ClientError::Vfs(error)),
        _ => Err(ClientError::Protocol),
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Entity {
    pub kind: EntityKind,
    pub size: u64,
}

pub struct Vfs {
    connection: Connection,
}

impl Vfs {
    pub fn connect() -> Result<Vfs, ClientError> {
        let connection = Connection::<KernelTransport>::connect_with(
            wire::SERVICE_NAME,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .map_err(|_| ClientError::NoConnection)?;
        Ok(Vfs { connection })
    }

    fn transact(&self, request: Request<'_>) -> Result<Reply, ClientError> {
        let frame = request.encode().map_err(ClientError::Vfs)?;
        let reply = self.connection.call(&frame).map_err(ClientError::from)?;
        if !reply.has_connection() {
            return Err(ClientError::NoConnection);
        }
        Reply::decode(reply.data()).map_err(|_| ClientError::Protocol)
    }

    pub fn open(&self, name: &str, mode: u8) -> Result<VfsFile<'_>, ClientError> {
        let request = wire::Request::Open { mode, name };
        match self.transact(request)? {
            Reply::Opened { handle } => Ok(VfsFile {
                vfs: self,
                handle,
                offset: 0,
            }),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn delete(&self, name: &str) -> Result<(), ClientError> {
        let request = wire::Request::Delete { name };
        match self.transact(request)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn stat(&self, name: &str) -> Result<Entity, ClientError> {
        let request = wire::Request::Stat { name };
        match self.transact(request)? {
            Reply::Stat { kind, size } => Ok(Entity { kind, size }),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn read_whole(&self, name: &str) -> Result<Vec<u8>, ClientError> {
        let entity = self.stat(name)?;
        let image_len = usize::try_from(entity.size).map_err(|_| ClientError::Protocol)?;
        let mut image = vec![0u8; image_len];
        let mut file = self.open(name, 0)?;
        let mut filled = 0usize;
        while filled < image.len() {
            let wanted = min(image.len() - filled, DATA_READ_CHUNK_BYTES);
            match file.read(&mut image[filled..filled + wanted]) {
                Ok(0) => {
                    let _ = file.close();
                    return Err(ClientError::Truncated);
                }
                Ok(count) => filled += count,
                Err(error) => {
                    let _ = file.close();
                    return Err(error);
                }
            }
        }
        file.close()?;
        Ok(image)
    }

    pub fn list(&self, path: &str) -> Result<Vec<String>, ClientError> {
        let request = wire::Request::List { path };
        listed_names(self.transact(request)?)
    }

    pub fn format(&self, device: &str) -> Result<(), ClientError> {
        let request = wire::Request::Format { device };
        match self.transact(request)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn mount(&self, device: &str, dir: &str) -> Result<(), ClientError> {
        let request = wire::Request::Mount { device, dir };
        match self.transact(request)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn mkdir(&self, path: &str) -> Result<(), ClientError> {
        let request = wire::Request::MkDir { path };
        match self.transact(request)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn rmdir(&self, path: &str) -> Result<(), ClientError> {
        let request = wire::Request::RmDir { path };
        match self.transact(request)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn disconnect(self) {
        drop(self.connection);
    }
}

pub struct VfsFile<'a> {
    vfs: &'a Vfs,
    handle: u32,
    offset: u64,
}

impl<'a> VfsFile<'a> {
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, ClientError> {
        let mut total = 0usize;
        while total < buf.len() {
            let requested = min(buf.len() - total, wire::RPC_MAX_DATA_BYTES) as u32;
            let request = wire::Request::Read {
                handle: self.handle,
                offset: self.offset,
                count: requested,
            };
            match self.vfs.transact(request)? {
                Reply::Eof => break,
                Reply::ReadData { token, count } => {
                    let space_left = buf.len() - total;
                    if count as usize > space_left {
                        let chunk = read_data(token).map_err(ClientError::from)?;
                        if chunk.len() as u32 != count {
                            return Err(ClientError::Protocol);
                        }
                        return Err(ClientError::Data(DataError::TooLarge));
                    }
                    let copied = read_data_into(token, &mut buf[total..total + count as usize])
                        .map_err(|error| match error {
                            IpcError::Data(DataError::TooLarge) => ClientError::Protocol,
                            error => ClientError::from(error),
                        })?;
                    if copied as u32 != count {
                        return Err(ClientError::Protocol);
                    }
                    total += copied;
                    self.offset += copied as u64;
                }
                Reply::Err(error) => return Err(ClientError::Vfs(error)),
                _ => return Err(ClientError::Protocol),
            }
        }
        Ok(total)
    }

    pub fn write(&mut self, data: &[u8]) -> Result<(), ClientError> {
        let mut written = 0usize;
        loop {
            let end = min(written + wire::RPC_MAX_DATA_BYTES, data.len());
            let chunk = &data[written..end];
            let object = self
                .vfs
                .connection
                .attach(chunk)
                .map_err(ClientError::from)?;
            let request = wire::Request::Write {
                handle: self.handle,
                offset: self.offset,
                token: object.token(),
            };
            let reply = self.vfs.transact(request);
            drop(object);
            match reply? {
                Reply::Written { bytes } => {
                    if bytes as usize != chunk.len() {
                        return Err(ClientError::Protocol);
                    }
                    self.offset += bytes as u64;
                    written = end;
                }
                Reply::Err(error) => return Err(ClientError::Vfs(error)),
                _ => return Err(ClientError::Protocol),
            }
            if written >= data.len() {
                return Ok(());
            }
        }
    }

    pub fn seek(&mut self, offset: u64) {
        self.offset = offset;
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn close(self) -> Result<(), ClientError> {
        let request = wire::Request::Close { handle: self.handle };
        match self.vfs.transact(request)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Vfs(error)),
            _ => Err(ClientError::Protocol),
        }
    }
}
