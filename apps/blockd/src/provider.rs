use alloc::string::String;
use block_protocol::client::{Block, ClientError};
use block_protocol::wire::BlockError;

pub const ATA_SERVICE: &str = "ata";
pub const ATA_SOURCE: &str = "ata0";
pub const CD_SERVICE: &str = "cd";
pub const CD_SOURCE: &str = "cd0";

pub struct ProviderGeometry {
    pub block_count: u64,
    pub block_size: u32,
    pub description: String,
}

pub trait Provider {
    fn probe(&mut self, drive: u32) -> Result<ProviderGeometry, BlockError>;
    fn read(&mut self, drive: u32, block: u64, count: u16, destination: &mut [u8]) -> Result<(), BlockError>;
    fn write(&mut self, drive: u32, block: u64, count: u16, data: &[u8]) -> Result<(), BlockError>;
    fn flush(&mut self, drive: u32) -> Result<(), BlockError>;
}

pub struct BlockProvider {
    client: Block,
}

impl BlockProvider {
    pub fn dial(class: &str) -> Result<BlockProvider, BlockError> {
        Block::connect(class)
            .map(|client| BlockProvider { client })
            .map_err(provider_fault)
    }
}

fn provider_fault(error: ClientError) -> BlockError {
    match error {
        ClientError::Block(error) => error,
        _ => BlockError::Device,
    }
}

impl Provider for BlockProvider {
    fn probe(&mut self, drive: u32) -> Result<ProviderGeometry, BlockError> {
        self.client.probe(drive).map(|geometry| ProviderGeometry {
            block_count: geometry.block_count,
            block_size: geometry.block_size,
            description: geometry.description,
        }).map_err(provider_fault)
    }

    fn read(&mut self, drive: u32, block: u64, count: u16, destination: &mut [u8]) -> Result<(), BlockError> {
        self.client
            .read_blocks_into(drive, block, count as usize, destination)
            .map_err(provider_fault)
    }

    fn write(&mut self, drive: u32, block: u64, count: u16, data: &[u8]) -> Result<(), BlockError> {
        self.client.write_blocks(drive, block, count as usize, data).map_err(provider_fault)
    }

    fn flush(&mut self, drive: u32) -> Result<(), BlockError> {
        self.client.flush(drive).map_err(provider_fault)
    }
}
