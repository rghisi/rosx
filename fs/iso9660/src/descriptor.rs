use crate::record::{self, DirRecord};
use fs_core::error::FsError;

pub const BLOCK_BYTES: usize = 2048;
pub const PVD_BLOCK: u64 = 16;

const ROOT_RECORD_OFFSET: usize = 0x9C;
const ROOT_RECORD_BYTES: usize = 34;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryVolumeDescriptor {
    pub root: DirRecord,
}

pub fn parse(block: &[u8]) -> Result<PrimaryVolumeDescriptor, FsError> {
    if block.len() < ROOT_RECORD_OFFSET + ROOT_RECORD_BYTES {
        return Err(FsError::Corrupt);
    }
    if block[0] != 1 || block[1..6] != *b"CD001" || block[6] != 1 {
        return Err(FsError::Corrupt);
    }
    if u16::from_le_bytes([block[0x80], block[0x81]]) != BLOCK_BYTES as u16 {
        return Err(FsError::Unsupported);
    }
    let root = record::record_at(block, ROOT_RECORD_OFFSET)?
        .filter(|found| found.is_directory())
        .ok_or(FsError::Corrupt)?;
    Ok(PrimaryVolumeDescriptor { root })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn descriptor(root_extent: u32, root_size: u32) -> Vec<u8> {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 1;
        block[1..6].copy_from_slice(b"CD001");
        block[6] = 1;
        block[0x80..0x82].copy_from_slice(&(BLOCK_BYTES as u16).to_le_bytes());
        block[0x82..0x84].copy_from_slice(&(BLOCK_BYTES as u16).to_be_bytes());
        block[ROOT_RECORD_OFFSET] = ROOT_RECORD_BYTES as u8;
        block[ROOT_RECORD_OFFSET + 2..ROOT_RECORD_OFFSET + 6]
            .copy_from_slice(&root_extent.to_le_bytes());
        block[ROOT_RECORD_OFFSET + 10..ROOT_RECORD_OFFSET + 14]
            .copy_from_slice(&root_size.to_le_bytes());
        block[ROOT_RECORD_OFFSET + 25] = 0x02;
        block
    }

    #[test]
    fn a_primary_descriptor_yields_its_root_record() {
        let parsed = parse(&descriptor(17, BLOCK_BYTES as u32)).expect("accepts");
        assert_eq!(parsed.root.extent, 17);
        assert_eq!(parsed.root.data_length, BLOCK_BYTES as u64);
        assert!(parsed.root.is_directory());
        assert!(parsed.root.name.is_empty());
    }

    #[test]
    fn a_short_block_is_corrupt() {
        assert_eq!(parse(&[]).expect_err("empty"), FsError::Corrupt);
        assert_eq!(parse(&[0u8; 32]).expect_err("short"), FsError::Corrupt);
    }

    #[test]
    fn a_wrong_descriptor_type_is_corrupt() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[0] = 2;
        assert_eq!(parse(&block).expect_err("type"), FsError::Corrupt);
    }

    #[test]
    fn a_wrong_standard_identifier_is_corrupt() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[1..6].copy_from_slice(b"CD002");
        assert_eq!(parse(&block).expect_err("identifier"), FsError::Corrupt);
    }

    #[test]
    fn a_wrong_version_is_corrupt() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[6] = 2;
        assert_eq!(parse(&block).expect_err("version"), FsError::Corrupt);
    }

    #[test]
    fn another_logical_block_size_is_unsupported() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[0x80..0x82].copy_from_slice(&1024u16.to_le_bytes());
        assert_eq!(parse(&block).expect_err("block size"), FsError::Unsupported);
    }

    #[test]
    fn a_root_record_that_is_not_a_directory_is_corrupt() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[ROOT_RECORD_OFFSET + 25] = 0x00;
        assert_eq!(parse(&block).expect_err("not a directory"), FsError::Corrupt);
    }

    #[test]
    fn a_root_record_that_is_not_there_is_corrupt() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[ROOT_RECORD_OFFSET] = 0;
        assert_eq!(parse(&block).expect_err("no root"), FsError::Corrupt);
    }

    #[test]
    fn a_root_record_shorter_than_the_fixed_fields_is_corrupt() {
        let mut block = descriptor(17, BLOCK_BYTES as u32);
        block[ROOT_RECORD_OFFSET] = 10;
        assert_eq!(parse(&block).expect_err("truncated"), FsError::Corrupt);
    }
}
