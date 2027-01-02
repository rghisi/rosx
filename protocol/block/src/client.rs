use crate::wire::{self, BlockError, Reply, Request, MAX_BLOCKS_PER_REQUEST};
use alloc::string::String;
use core::cmp::min;
use usrlib::error::DataError;
use usrlib::ipc::{Connection, IpcError, KernelTransport, Retry, read_data_into};

const CONNECT_ATTEMPTS: u32 = 50;

#[derive(Debug)]
pub enum ClientError {
    Block(BlockError),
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

pub struct Geometry {
    pub block_count: u64,
    pub block_size: u32,
    pub description: String,
}

pub struct Block {
    connection: Connection,
}

impl Block {
    pub fn connect(class: &str) -> Result<Block, ClientError> {
        let connection = Connection::<KernelTransport>::connect_with(class, Retry::Attempts(CONNECT_ATTEMPTS))
            .map_err(|_| ClientError::NoConnection)?;
        Ok(Block { connection })
    }

    fn transact(&self, request: Request) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let frame = request.encode().map_err(ClientError::Block)?;
        self.transact_frame(&frame)
    }

    fn transact_frame(&self, frame: &[u8; wire::FRAME_BYTES]) -> Result<[u8; wire::FRAME_BYTES], ClientError> {
        let reply = self.connection.call(frame).map_err(ClientError::from)?;
        if !reply.has_connection() {
            return Err(ClientError::NoConnection);
        }
        Ok(*reply.data())
    }

    pub fn probe(&self, device: u32) -> Result<Geometry, ClientError> {
        let frame = self.transact(Request::Probe { device })?;
        match Reply::decode(&frame).map_err(ClientError::Block)? {
            Reply::Probe {
                block_count,
                block_size,
                description,
            } => Ok(Geometry {
                block_count,
                block_size,
                description: String::from(description),
            }),
            Reply::Err(error) => Err(ClientError::Block(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn read_blocks_into(
        &self,
        device: u32,
        block: u64,
        blocks: usize,
        destination: &mut [u8],
    ) -> Result<(), ClientError> {
        if blocks == 0 || destination.is_empty() || destination.len() % blocks != 0 {
            return Err(ClientError::Protocol);
        }
        let bytes_per_block = destination.len() / blocks;
        let mut requested = 0usize;
        let mut requested_bytes = 0usize;
        while requested < blocks {
            let chunk_blocks = min(blocks - requested, MAX_BLOCKS_PER_REQUEST) as u16;
            let chunk_bytes = chunk_blocks as usize * bytes_per_block;
            let chunk_end = requested_bytes + chunk_bytes;
            let request = Request::Read {
                device,
                block: block + requested as u64,
                count: chunk_blocks,
            };
            let frame = self.transact(request)?;
            match Reply::decode(&frame).map_err(ClientError::Block)? {
                Reply::Data { token } => {
                    let copied = read_data_into(token, &mut destination[requested_bytes..chunk_end])
                        .map_err(|error| match error {
                            IpcError::Data(DataError::TooLarge) => ClientError::Protocol,
                            error => ClientError::from(error),
                        })?;
                    if copied != chunk_bytes {
                        return Err(ClientError::Protocol);
                    }
                }
                Reply::Err(error) => return Err(ClientError::Block(error)),
                _ => return Err(ClientError::Protocol),
            }
            requested += chunk_blocks as usize;
            requested_bytes = chunk_end;
        }
        Ok(())
    }

    pub fn write_blocks(
        &self,
        device: u32,
        block: u64,
        blocks: usize,
        data: &[u8],
    ) -> Result<(), ClientError> {
        if blocks == 0 || data.is_empty() || data.len() % blocks != 0 {
            return Err(ClientError::Protocol);
        }
        let bytes_per_block = data.len() / blocks;
        let mut written_blocks = 0usize;
        let mut written_bytes = 0usize;
        while written_blocks < blocks {
            let chunk_blocks = min(blocks - written_blocks, MAX_BLOCKS_PER_REQUEST);
            let chunk_end = min(written_bytes + chunk_blocks * bytes_per_block, data.len());
            let chunk = &data[written_bytes..chunk_end];
            let object = self
                .connection
                .attach(chunk)
                .map_err(ClientError::from)?;
            let request = Request::Write {
                device,
                block: block + written_blocks as u64,
                count: chunk_blocks as u16,
                token: object.token(),
            };
            let encoded = request.encode().map_err(ClientError::Block)?;
            let reply = self.transact_frame(&encoded);
            drop(object);
            match Reply::decode(&reply?).map_err(ClientError::Block)? {
                Reply::Ack => {
                    written_blocks += chunk_blocks;
                    written_bytes = chunk_end;
                }
                Reply::Err(error) => return Err(ClientError::Block(error)),
                _ => return Err(ClientError::Protocol),
            }
        }
        Ok(())
    }

    pub fn flush(&self, device: u32) -> Result<(), ClientError> {
        let frame = self.transact(Request::Flush { device })?;
        match Reply::decode(&frame).map_err(ClientError::Block)? {
            Reply::Ack => Ok(()),
            Reply::Err(error) => Err(ClientError::Block(error)),
            _ => Err(ClientError::Protocol),
        }
    }

    pub fn disconnect(self) {
        drop(self.connection);
    }
}
