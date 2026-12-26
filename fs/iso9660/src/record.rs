use crate::descriptor::BLOCK_BYTES;
use alloc::vec::Vec;
use fs_core::error::FsError;

pub const FLAG_DIRECTORY: u8 = 0x02;
pub const FLAG_ASSOCIATED: u8 = 0x04;
pub const FLAG_MULTI_EXTENT: u8 = 0x80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirRecord {
    pub length: usize,
    pub ext_attr_length: u64,
    pub extent: u64,
    pub data_length: u64,
    pub flags: u8,
    pub interleaved: bool,
    pub name: Vec<u8>,
}

impl DirRecord {
    pub fn is_directory(&self) -> bool {
        self.flags & FLAG_DIRECTORY != 0
    }

    pub fn is_associated(&self) -> bool {
        self.flags & FLAG_ASSOCIATED != 0
    }

    pub fn is_multi_extent(&self) -> bool {
        self.flags & FLAG_MULTI_EXTENT != 0
    }

    pub fn is_self_or_parent(&self) -> bool {
        self.name.len() == 1 && (self.name[0] == 0x00 || self.name[0] == 0x01)
    }

    pub fn data_extent(&self) -> u64 {
        self.extent + (self.ext_attr_length + BLOCK_BYTES as u64 - 1) / BLOCK_BYTES as u64
    }
}

pub fn record_at(block: &[u8], pos: usize) -> Result<Option<DirRecord>, FsError> {
    if pos >= block.len() {
        return Ok(None);
    }
    let length = block[pos] as usize;
    if length == 0 {
        return Ok(None);
    }
    let Some(record) = block.get(pos..).and_then(|rest| rest.get(..length)) else {
        return Err(FsError::Corrupt);
    };
    if record.len() < 33 {
        return Err(FsError::Corrupt);
    }
    let name_length = record[32] as usize;
    let Some(name) = record.get(33..33 + name_length) else {
        return Err(FsError::Corrupt);
    };
    Ok(Some(DirRecord {
        length,
        ext_attr_length: record[1] as u64,
        extent: read_u32_le(&record[2..6]) as u64,
        data_length: read_u32_le(&record[10..14]) as u64,
        flags: record[25],
        interleaved: record[27] != 0,
        name: name.to_vec(),
    }))
}

pub fn display_name(raw: &[u8]) -> Vec<u8> {
    let cut = raw.iter().position(|byte| *byte == b';').unwrap_or(raw.len());
    let mut name: Vec<u8> = raw[..cut].iter().map(|byte| byte.to_ascii_lowercase()).collect();
    if name.last() == Some(&b'.') {
        name.pop();
    }
    name
}

fn read_u32_le(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn record(name: &[u8], extent: u32, size: u32, flags: u8) -> Vec<u8> {
        let mut block = vec![0u8; BLOCK_BYTES];
        let length = 33 + name.len() + (33 + name.len()) % 2;
        block[0] = length as u8;
        block[2..6].copy_from_slice(&extent.to_le_bytes());
        block[10..14].copy_from_slice(&size.to_le_bytes());
        block[25] = flags;
        block[32] = name.len() as u8;
        block[33..33 + name.len()].copy_from_slice(name);
        block
    }

    #[test]
    fn a_zero_length_byte_ends_the_records_of_a_block() {
        let block = [0u8; BLOCK_BYTES];
        assert_eq!(record_at(&block, 0).expect("parses"), None);
    }

    #[test]
    fn a_position_past_the_block_has_no_record() {
        let block = [0u8; BLOCK_BYTES];
        assert_eq!(record_at(&block, BLOCK_BYTES).expect("parses"), None);
    }

    #[test]
    fn a_record_beyond_the_block_end_is_corrupt() {
        let mut block = [0u8; BLOCK_BYTES];
        block[BLOCK_BYTES - 4] = 44;
        assert_eq!(
            record_at(&block, BLOCK_BYTES - 4).expect_err("crosses"),
            FsError::Corrupt
        );
    }

    #[test]
    fn a_record_shorter_than_the_fixed_fields_is_corrupt() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 10;
        assert_eq!(record_at(&block, 0).expect_err("truncated"), FsError::Corrupt);
    }

    #[test]
    fn an_identifier_that_overruns_its_record_is_corrupt() {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 40;
        block[32] = 20;
        assert_eq!(
            record_at(&block, 0).expect_err("overruns"),
            FsError::Corrupt
        );
    }

    #[test]
    fn a_record_reads_its_fields_and_ignores_its_tail() {
        let mut block = vec![0u8; 120];
        block[0] = 120;
        block[1] = 7;
        block[2..6].copy_from_slice(&30u32.to_le_bytes());
        block[10..14].copy_from_slice(&4096u32.to_le_bytes());
        block[25] = FLAG_MULTI_EXTENT;
        block[26] = 0;
        block[27] = 8;
        block[32] = 10;
        block[33..43].copy_from_slice(b"DATA.BIN;1");
        for (index, byte) in block[43..].iter_mut().enumerate() {
            *byte = index as u8;
        }
        let found = record_at(&block, 0).expect("parses").expect("a record");
        assert_eq!(found.length, 120);
        assert_eq!(found.ext_attr_length, 7);
        assert_eq!(found.extent, 30);
        assert_eq!(found.data_length, 4096);
        assert!(found.is_multi_extent());
        assert!(!found.is_directory());
        assert!(found.interleaved);
        assert_eq!(found.name, b"DATA.BIN;1");
    }

    #[test]
    fn the_self_and_parent_records_are_one_byte_dots() {
        let block = record(b"\x00", 17, 2048, FLAG_DIRECTORY);
        let found = record_at(&block, 0).expect("parses").expect("a record");
        assert!(found.is_self_or_parent());
        assert!(found.is_directory());
    }

    #[test]
    fn the_data_extent_skips_whole_extended_attribute_blocks() {
        let block = record(b"A.TXT;1", 30, 5, 0);
        let mut found = record_at(&block, 0).expect("parses").expect("a record");
        assert_eq!(found.data_extent(), 30);
        found.ext_attr_length = 1;
        assert_eq!(found.data_extent(), 31);
        found.ext_attr_length = BLOCK_BYTES as u64;
        assert_eq!(found.data_extent(), 31);
        found.ext_attr_length = BLOCK_BYTES as u64 + 1;
        assert_eq!(found.data_extent(), 32);
    }

    #[test]
    fn display_names_drop_versions_and_the_trailing_dot_and_fold() {
        assert_eq!(display_name(b"HELLO.TXT;1"), b"hello.txt");
        assert_eq!(display_name(b"SHELL.;1"), b"shell");
        assert_eq!(display_name(b"MiXeD_CasE;2"), b"mixed_case");
        assert_eq!(display_name(b"SUB"), b"sub");
        assert_eq!(display_name(b"TRAILING."), b"trailing");
        assert_eq!(display_name(b";1"), b"");
    }

    #[test]
    fn names_match_without_case() {
        let stored = display_name(b"HELLO.TXT;1");
        assert!(stored.eq_ignore_ascii_case(b"Hello.TxT"));
        assert!(!stored.eq_ignore_ascii_case(b"world"));
    }
}
