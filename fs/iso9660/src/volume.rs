use crate::descriptor::{self, BLOCK_BYTES, PVD_BLOCK};
use crate::record::{self, DirRecord};
use alloc::vec::Vec;
use fs_core::device::BlockDevice;
use fs_core::engine::{DirItem, Engine, Kind, MetadataView};
use fs_core::error::FsError;

const MAX_NAME_BYTES: usize = 255;
const MAX_PATH_BYTES: usize = 4096;
const MAX_DEPTH: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsoHandle {
    slot: u32,
    generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IsoMetadata {
    kind: Kind,
    size: u64,
}

impl MetadataView for IsoMetadata {
    fn kind(&self) -> Kind {
        self.kind
    }

    fn size(&self) -> u64 {
        self.size
    }
}

#[derive(Debug, Clone, Copy)]
struct OpenEntry {
    generation: u32,
    extent: u64,
    size: u64,
}

#[derive(Debug)]
pub struct FileSystem<D: BlockDevice> {
    root: DirRecord,
    device: D,
    opens: Vec<Option<OpenEntry>>,
    next_generation: u32,
}

impl<D: BlockDevice> FileSystem<D> {
    pub fn new(mut device: D) -> Result<FileSystem<D>, FsError> {
        if device.block_count() <= PVD_BLOCK {
            return Err(FsError::DeviceTooSmall);
        }
        let mut pvd_block = [0u8; BLOCK_BYTES];
        device
            .read_block(PVD_BLOCK, &mut pvd_block)
            .map_err(FsError::Io)?;
        let root = descriptor::parse(&pvd_block)?.root;
        let engine = FileSystem {
            root,
            device,
            opens: Vec::new(),
            next_generation: 1,
        };
        engine.check_extent(engine.root.data_extent(), engine.root.data_length)?;
        Ok(engine)
    }

    pub fn lookup(&mut self, path_bytes: &[u8]) -> Result<IsoMetadata, FsError> {
        let parts = split_path(path_bytes)?;
        if parts.is_empty() {
            return Ok(IsoMetadata {
                kind: Kind::Directory,
                size: self.root.data_length,
            });
        }
        let found = self.resolve(&parts)?;
        Ok(IsoMetadata {
            kind: if found.is_directory() {
                Kind::Directory
            } else {
                Kind::Regular
            },
            size: found.data_length,
        })
    }

    pub fn open(&mut self, path_bytes: &[u8]) -> Result<IsoHandle, FsError> {
        let parts = split_path(path_bytes)?;
        if parts.is_empty() {
            return Err(FsError::IsADirectory);
        }
        let found = self.resolve(&parts)?;
        if found.is_directory() {
            return Err(FsError::IsADirectory);
        }
        if found.is_multi_extent() || found.interleaved {
            return Err(FsError::Unsupported);
        }
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1);
        let slot = self.reserve_open_slot();
        self.opens[slot] = Some(OpenEntry {
            generation,
            extent: found.data_extent(),
            size: found.data_length,
        });
        Ok(IsoHandle {
            slot: slot as u32,
            generation,
        })
    }

    pub fn read(
        &mut self,
        handle: IsoHandle,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        let OpenEntry { extent, size, .. } = self.live_entry(handle)?;
        if offset >= size || buf.is_empty() {
            return Ok(0);
        }
        let available = core::cmp::min(buf.len() as u64, size - offset) as usize;
        let first = extent + offset / BLOCK_BYTES as u64;
        let last = extent + (offset + available as u64 - 1) / BLOCK_BYTES as u64;
        let head = (offset % BLOCK_BYTES as u64) as usize;
        let mut scratch = [0u8; BLOCK_BYTES];
        if first == last {
            self.device
                .read_block(first, &mut scratch)
                .map_err(FsError::Io)?;
            buf[..available].copy_from_slice(&scratch[head..head + available]);
            return Ok(available);
        }
        let head_len = BLOCK_BYTES - head;
        let tail_used = ((offset + available as u64) % BLOCK_BYTES as u64) as usize;
        let mut at = 0;
        if head > 0 {
            self.device
                .read_block(first, &mut scratch)
                .map_err(FsError::Io)?;
            buf[..head_len].copy_from_slice(&scratch[head..]);
            at = head_len;
        }
        let run_first = if head > 0 { first + 1 } else { first };
        let run_last = if tail_used == 0 { last } else { last - 1 };
        let run_count = if run_last >= run_first {
            (run_last - run_first + 1) as usize
        } else {
            0
        };
        if run_count > 0 {
            let run = &mut buf[at..at + run_count * BLOCK_BYTES];
            self.device
                .read_blocks(run_first, run_count, run)
                .map_err(FsError::Io)?;
            at += run_count * BLOCK_BYTES;
        }
        if tail_used > 0 {
            self.device
                .read_block(last, &mut scratch)
                .map_err(FsError::Io)?;
            buf[at..at + tail_used].copy_from_slice(&scratch[..tail_used]);
        }
        Ok(available)
    }

    pub fn stat(&mut self, handle: IsoHandle) -> Result<IsoMetadata, FsError> {
        let entry = self.live_entry(handle)?;
        Ok(IsoMetadata {
            kind: Kind::Regular,
            size: entry.size,
        })
    }

    pub fn close(&mut self, handle: IsoHandle) -> Result<(), FsError> {
        self.live_entry(handle)?;
        self.opens[handle.slot as usize] = None;
        Ok(())
    }

    pub fn readdir(&mut self, path_bytes: &[u8]) -> Result<Vec<DirItem>, FsError> {
        let parts = split_path(path_bytes)?;
        let (extent, size) = if parts.is_empty() {
            (self.root.data_extent(), self.root.data_length)
        } else {
            let found = self.resolve(&parts)?;
            if !found.is_directory() {
                return Err(FsError::NotADirectory);
            }
            (found.data_extent(), found.data_length)
        };
        let records = self.directory_records(extent, size)?;
        let mut items = Vec::new();
        let mut previous: Option<&DirRecord> = None;
        for found in &records {
            if let Some(previous) = previous {
                if previous.is_multi_extent() && previous.name == found.name {
                    continue;
                }
            }
            previous = Some(found);
            items.push(DirItem {
                kind: if found.is_directory() {
                    Kind::Directory
                } else {
                    Kind::Regular
                },
                name: record::display_name(&found.name),
            });
        }
        Ok(items)
    }

    pub fn create(&mut self, _path_bytes: &[u8]) -> Result<IsoHandle, FsError> {
        Err(FsError::Unsupported)
    }

    pub fn mkdir(&mut self, _path_bytes: &[u8]) -> Result<(), FsError> {
        Err(FsError::Unsupported)
    }

    pub fn rmdir(&mut self, _path_bytes: &[u8]) -> Result<(), FsError> {
        Err(FsError::Unsupported)
    }

    pub fn remove(&mut self, _path_bytes: &[u8]) -> Result<(), FsError> {
        Err(FsError::Unsupported)
    }

    pub fn write(
        &mut self,
        _handle: IsoHandle,
        _offset: u64,
        _data: &[u8],
    ) -> Result<usize, FsError> {
        Err(FsError::Unsupported)
    }

    fn resolve(&mut self, parts: &[&[u8]]) -> Result<DirRecord, FsError> {
        let mut extent = self.root.data_extent();
        let mut size = self.root.data_length;
        for (index, part) in parts.iter().enumerate() {
            let records = self.directory_records(extent, size)?;
            let at = records
                .iter()
                .position(|candidate| {
                    record::display_name(&candidate.name).eq_ignore_ascii_case(part)
                })
                .ok_or(FsError::NotFound)?;
            let found = &records[at];
            if index + 1 == parts.len() {
                self.check_extent(found.data_extent(), found.data_length)?;
                return Ok(self.chain_total(found, &records[at + 1..])?);
            }
            if !found.is_directory() {
                return Err(FsError::NotADirectory);
            }
            extent = found.data_extent();
            size = found.data_length;
        }
        Err(FsError::NotFound)
    }

    fn chain_total(&self, first: &DirRecord, rest: &[DirRecord]) -> Result<DirRecord, FsError> {
        let mut total = first.clone();
        let mut previous = first;
        for record in rest {
            if !previous.is_multi_extent() || previous.name != record.name {
                break;
            }
            self.check_extent(record.data_extent(), record.data_length)?;
            total.data_length = total
                .data_length
                .checked_add(record.data_length)
                .ok_or(FsError::Corrupt)?;
            previous = record;
        }
        Ok(total)
    }

    fn directory_records(&mut self, extent: u64, size: u64) -> Result<Vec<DirRecord>, FsError> {
        self.check_extent(extent, size)?;
        let blocks = ((size + BLOCK_BYTES as u64 - 1) / BLOCK_BYTES as u64) as usize;
        let mut records = Vec::new();
        let mut block = [0u8; BLOCK_BYTES];
        for index in 0..blocks {
            let at = extent + index as u64;
            self.device
                .read_block(at, &mut block)
                .map_err(FsError::Io)?;
            let mut pos = 0;
            while pos < BLOCK_BYTES {
                let Some(found) = record::record_at(&block, pos)? else {
                    break;
                };
                pos += found.length;
                if found.is_associated() || found.is_self_or_parent() {
                    continue;
                }
                records.push(found);
            }
        }
        Ok(records)
    }

    fn check_extent(&self, extent: u64, size: u64) -> Result<(), FsError> {
        let blocks = (size + BLOCK_BYTES as u64 - 1) / BLOCK_BYTES as u64;
        let end = extent.checked_add(blocks).ok_or(FsError::Corrupt)?;
        if end > self.device.block_count() {
            return Err(FsError::Corrupt);
        }
        Ok(())
    }

    fn live_entry(&self, handle: IsoHandle) -> Result<OpenEntry, FsError> {
        self.opens
            .get(handle.slot as usize)
            .and_then(Option::as_ref)
            .filter(|entry| entry.generation == handle.generation)
            .copied()
            .ok_or(FsError::BadHandle)
    }

    fn reserve_open_slot(&mut self) -> usize {
        match self.opens.iter().position(|slot| slot.is_none()) {
            Some(slot) => slot,
            None => {
                self.opens.push(None);
                self.opens.len() - 1
            }
        }
    }
}

impl<D: BlockDevice> Engine for FileSystem<D> {
    type Handle = IsoHandle;
    type Metadata = IsoMetadata;

    fn lookup(&mut self, path_bytes: &[u8]) -> Result<Self::Metadata, FsError> {
        FileSystem::lookup(self, path_bytes)
    }

    fn open(&mut self, path_bytes: &[u8]) -> Result<Self::Handle, FsError> {
        FileSystem::open(self, path_bytes)
    }

    fn create(&mut self, path_bytes: &[u8]) -> Result<Self::Handle, FsError> {
        FileSystem::create(self, path_bytes)
    }

    fn mkdir(&mut self, path_bytes: &[u8]) -> Result<(), FsError> {
        FileSystem::mkdir(self, path_bytes)
    }

    fn rmdir(&mut self, path_bytes: &[u8]) -> Result<(), FsError> {
        FileSystem::rmdir(self, path_bytes)
    }

    fn read(
        &mut self,
        handle: Self::Handle,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        FileSystem::read(self, handle, offset, buf)
    }

    fn write(
        &mut self,
        handle: Self::Handle,
        offset: u64,
        data: &[u8],
    ) -> Result<usize, FsError> {
        FileSystem::write(self, handle, offset, data)
    }

    fn stat(&mut self, handle: Self::Handle) -> Result<Self::Metadata, FsError> {
        FileSystem::stat(self, handle)
    }

    fn close(&mut self, handle: Self::Handle) -> Result<(), FsError> {
        FileSystem::close(self, handle)
    }

    fn remove(&mut self, path_bytes: &[u8]) -> Result<(), FsError> {
        FileSystem::remove(self, path_bytes)
    }

    fn readdir(&mut self, path_bytes: &[u8]) -> Result<Vec<DirItem>, FsError> {
        FileSystem::readdir(self, path_bytes)
    }

    fn sync(&mut self) -> Result<(), FsError> {
        Ok(())
    }
}

fn split_path(path: &[u8]) -> Result<Vec<&[u8]>, FsError> {
    if path.len() > MAX_PATH_BYTES {
        return Err(FsError::PathTooLong);
    }
    if path.is_empty() || path[0] != b'/' {
        return Err(FsError::InvalidPath);
    }
    let body = &path[1..];
    let mut components: Vec<&[u8]> = Vec::new();
    if !body.is_empty() {
        let body = if body[body.len() - 1] == b'/' {
            &body[..body.len() - 1]
        } else {
            body
        };
        for raw in body.split(|byte| *byte == b'/') {
            if raw.is_empty() || raw.contains(&0) {
                return Err(FsError::InvalidPath);
            }
            if raw.len() > MAX_NAME_BYTES {
                return Err(FsError::NameTooLong);
            }
            components.push(raw);
        }
    }
    if components.len() > MAX_DEPTH {
        return Err(FsError::DepthExceeded);
    }
    Ok(components)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{FLAG_ASSOCIATED, FLAG_DIRECTORY, FLAG_MULTI_EXTENT};
    use alloc::vec;
    use fs_core::error::IoError;

    struct TestDevice {
        bytes: Vec<u8>,
        writes: usize,
        flushes: usize,
        runs: Vec<(u64, usize)>,
    }

    impl TestDevice {
        fn new(blocks: u64) -> TestDevice {
            TestDevice {
                bytes: vec![0u8; blocks as usize * BLOCK_BYTES],
                writes: 0,
                flushes: 0,
                runs: Vec::new(),
            }
        }

        fn put(&mut self, block: u64, data: &[u8]) {
            let at = block as usize * BLOCK_BYTES;
            self.bytes[at..at + data.len()].copy_from_slice(data);
        }

        fn put_record(&mut self, block: u64, pos: usize, record: &[u8]) {
            let at = block as usize * BLOCK_BYTES + pos;
            self.bytes[at..at + record.len()].copy_from_slice(record);
        }

        fn copy_block(&mut self, block: u64, buf: &mut [u8]) -> Result<(), IoError> {
            if buf.len() != BLOCK_BYTES {
                return Err(IoError::Device);
            }
            let at = block as usize * BLOCK_BYTES;
            let Some(region) = self.bytes.get(at..at + BLOCK_BYTES) else {
                return Err(IoError::Device);
            };
            buf.copy_from_slice(region);
            Ok(())
        }
    }

    impl BlockDevice for TestDevice {
        fn block_count(&self) -> u64 {
            (self.bytes.len() / BLOCK_BYTES) as u64
        }

        fn read_block(&mut self, block: u64, buf: &mut [u8]) -> Result<(), IoError> {
            self.runs.push((block, 1));
            self.copy_block(block, buf)
        }

        fn write_block(&mut self, block: u64, buf: &[u8]) -> Result<(), IoError> {
            self.writes += 1;
            if buf.len() != BLOCK_BYTES {
                return Err(IoError::Device);
            }
            let at = block as usize * BLOCK_BYTES;
            let Some(region) = self.bytes.get_mut(at..at + BLOCK_BYTES) else {
                return Err(IoError::Device);
            };
            region.copy_from_slice(buf);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), IoError> {
            self.flushes += 1;
            Ok(())
        }

        fn read_blocks(&mut self, first: u64, count: usize, dest: &mut [u8]) -> Result<(), IoError> {
            self.runs.push((first, count));
            let unit = fs_core::device::run_unit(count, dest.len()).ok_or(IoError::Device)?;
            for (index, chunk) in dest.chunks_exact_mut(unit).enumerate() {
                let block = first.checked_add(index as u64).ok_or(IoError::Device)?;
                self.copy_block(block, chunk)?;
            }
            Ok(())
        }
    }

    fn record_bytes(name: &[u8], extent: u64, size: u64, flags: u8, ext_attr: u8, gap: u8) -> Vec<u8> {
        let length = 33 + name.len() + (33 + name.len()) % 2;
        assert!(length <= 255);
        let mut record = vec![0u8; length];
        record[0] = length as u8;
        record[1] = ext_attr;
        record[2..6].copy_from_slice(&(extent as u32).to_le_bytes());
        record[10..14].copy_from_slice(&(size as u32).to_le_bytes());
        record[25] = flags;
        record[27] = gap;
        record[32] = name.len() as u8;
        record[33..33 + name.len()].copy_from_slice(name);
        record
    }

    fn put_directory(device: &mut TestDevice, block: u64, records: &[Vec<u8>]) -> usize {
        let mut pos = 0;
        for record in records {
            device.put_record(block, pos, record);
            pos += record.len();
        }
        pos
    }

    fn descriptor_bytes(root_extent: u64, root_size: u64) -> Vec<u8> {
        let mut block = vec![0u8; BLOCK_BYTES];
        block[0] = 1;
        block[1..6].copy_from_slice(b"CD001");
        block[6] = 1;
        block[0x80..0x82].copy_from_slice(&(BLOCK_BYTES as u16).to_le_bytes());
        block[0x82..0x84].copy_from_slice(&(BLOCK_BYTES as u16).to_be_bytes());
        block[0x9C] = 34;
        block[0x9E..0xA2].copy_from_slice(&(root_extent as u32).to_le_bytes());
        block[0xA6..0xAA].copy_from_slice(&(root_size as u32).to_le_bytes());
        block[0x9C + 25] = FLAG_DIRECTORY;
        block
    }

    fn mastered_volume() -> TestDevice {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![
            record_bytes(b"\x00", 17, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
            record_bytes(b"\x01", 17, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
            record_bytes(b"HELLO.TXT;1", 18, 5, 0, 0, 0),
            record_bytes(b"SHELL.;1", 19, 6, 0, 0, 0),
            record_bytes(b"SUB", 20, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
        ];
        put_directory(&mut device, 17, &root);
        device.put(18, b"hello");
        device.put(19, b"shell!");
        let sub = vec![
            record_bytes(b"\x00", 20, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
            record_bytes(b"\x01", 17, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
            record_bytes(b"DEEP.TXT;1", 21, 4, 0, 0, 0),
        ];
        put_directory(&mut device, 20, &sub);
        device.put(21, b"deep");
        device
    }

    fn engine() -> FileSystem<TestDevice> {
        FileSystem::new(mastered_volume()).expect("volume opens")
    }

    fn volume_with_pvd_mutated(offset: usize, value: u8) -> TestDevice {
        let mut device = mastered_volume();
        device.bytes[16 * BLOCK_BYTES + offset] = value;
        device
    }

    fn names_of(items: &[DirItem]) -> Vec<&[u8]> {
        items.iter().map(|item| item.name.as_slice()).collect()
    }

    #[test]
    fn lookup_readdir_and_read_read_the_mastered_shapes() {
        let mut fs = engine();
        let root = Engine::lookup(&mut fs, b"/").expect("root");
        assert_eq!(root.kind(), Kind::Directory);
        let hello = Engine::lookup(&mut fs, b"/hello.txt").expect("hello");
        assert_eq!((hello.kind(), hello.size()), (Kind::Regular, 5));
        let sub = Engine::lookup(&mut fs, b"/sub").expect("sub");
        assert_eq!(sub.kind(), Kind::Directory);
        let deep = Engine::lookup(&mut fs, b"/sub/deep.txt").expect("deep");
        assert_eq!((deep.kind(), deep.size()), (Kind::Regular, 4));

        let items = Engine::readdir(&mut fs, b"/").expect("root listing");
        assert_eq!(
            names_of(&items),
            vec![b"hello.txt".as_slice(), b"shell", b"sub"]
        );
        assert_eq!(
            items.iter().map(|item| item.kind).collect::<Vec<_>>(),
            vec![Kind::Regular, Kind::Regular, Kind::Directory]
        );
        let sub_items = Engine::readdir(&mut fs, b"/sub").expect("sub listing");
        assert_eq!(names_of(&sub_items), vec![b"deep.txt".as_slice()]);

        let handle = Engine::open(&mut fs, b"/hello.txt").expect("open");
        let stat = Engine::stat(&mut fs, handle).expect("stat");
        assert_eq!((stat.kind(), stat.size()), (Kind::Regular, 5));
        let mut buf = [0u8; 5];
        assert_eq!(Engine::read(&mut fs, handle, 0, &mut buf).expect("read"), 5);
        assert_eq!(&buf, b"hello");
        assert_eq!(Engine::read(&mut fs, handle, 5, &mut buf).expect("past end"), 0);
        assert_eq!(Engine::read(&mut fs, handle, 99, &mut buf).expect("far past"), 0);
        assert_eq!(Engine::close(&mut fs, handle), Ok(()));
        assert_eq!(fs.device.writes, 0);
        assert_eq!(fs.device.flushes, 0);
    }

    #[test]
    fn names_match_without_case_and_without_versions() {
        let mut fs = engine();
        for path in ["/hello.txt", "/HELLO.TXT", "/HeLLo.TxT"] {
            let meta = Engine::lookup(&mut fs, path.as_bytes()).expect("found");
            assert_eq!(meta.size(), 5, "{path}");
        }
        let shell = Engine::lookup(&mut fs, b"/SHELL").expect("shell");
        assert_eq!(shell.size(), 6);
    }

    #[test]
    fn a_device_that_cannot_hold_the_descriptor_block_is_too_small() {
        assert!(matches!(
            FileSystem::new(TestDevice::new(16)),
            Err(FsError::DeviceTooSmall)
        ));
    }

    #[test]
    fn a_volume_without_a_descriptor_is_corrupt() {
        assert!(matches!(
            FileSystem::new(TestDevice::new(32)),
            Err(FsError::Corrupt)
        ));
    }

    #[test]
    fn each_refused_descriptor_field_is_refused() {
        assert!(matches!(
            FileSystem::new(volume_with_pvd_mutated(0, 2)),
            Err(FsError::Corrupt)
        ));
        assert!(matches!(
            FileSystem::new(volume_with_pvd_mutated(1, b'X')),
            Err(FsError::Corrupt)
        ));
        assert!(matches!(
            FileSystem::new(volume_with_pvd_mutated(6, 2)),
            Err(FsError::Corrupt)
        ));
        assert!(matches!(
            FileSystem::new(volume_with_pvd_mutated(0x81, 4)),
            Err(FsError::Unsupported)
        ));
        assert!(matches!(
            FileSystem::new(volume_with_pvd_mutated(0x9C + 25, 0)),
            Err(FsError::Corrupt)
        ));
    }

    #[test]
    fn a_root_extent_or_size_past_the_device_is_corrupt() {
        let mut device = mastered_volume();
        device.put(16, &descriptor_bytes(100, BLOCK_BYTES as u64));
        assert!(matches!(FileSystem::new(device), Err(FsError::Corrupt)));
        let mut device = mastered_volume();
        device.put(16, &descriptor_bytes(17, 100 * BLOCK_BYTES as u64));
        assert!(matches!(FileSystem::new(device), Err(FsError::Corrupt)));
    }

    #[test]
    fn a_file_extent_past_the_device_is_corrupt() {
        let mut device = mastered_volume();
        let root = vec![
            record_bytes(b"\x00", 17, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
            record_bytes(b"\x01", 17, BLOCK_BYTES as u64, FLAG_DIRECTORY, 0, 0),
            record_bytes(b"HELLO.TXT;1", 100, 5, 0, 0, 0),
        ];
        put_directory(&mut device, 17, &root);
        let mut fs = FileSystem::new(device).expect("volume opens");
        assert!(matches!(
            Engine::lookup(&mut fs, b"/hello.txt"),
            Err(FsError::Corrupt)
        ));
        assert!(matches!(
            Engine::open(&mut fs, b"/hello.txt"),
            Err(FsError::Corrupt)
        ));
    }

    #[test]
    fn a_zero_length_byte_ends_a_block_and_the_walk_moves_on() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, 2 * BLOCK_BYTES as u64));
        let first = vec![
            record_bytes(b"A.TXT;1", 18, 1, 0, 0, 0),
            record_bytes(b"B.TXT;1", 19, 1, 0, 0, 0),
        ];
        let end = put_directory(&mut device, 17, &first);
        device.put_record(17, end + 8, &record_bytes(b"GHOST.TXT;1", 20, 1, 0, 0, 0));
        put_directory(&mut device, 18, &[record_bytes(b"C.TXT;1", 21, 1, 0, 0, 0)]);
        let mut fs = FileSystem::new(device).expect("volume opens");
        let items = Engine::readdir(&mut fs, b"/").expect("lists");
        assert_eq!(
            names_of(&items),
            vec![b"a.txt".as_slice(), b"b.txt", b"c.txt"]
        );
    }

    #[test]
    fn a_record_longer_than_the_rest_of_its_block_is_corrupt() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let filler = record_bytes(b"F.TXT;1", 18, 1, 0, 0, 0);
        for index in 0..51 {
            device.put_record(17, index * filler.len(), &filler);
        }
        let mut tail = [0u8; 20];
        tail[0] = 20;
        device.put_record(17, 51 * filler.len(), &tail);
        let mut fs = FileSystem::new(device).expect("volume opens");
        assert!(matches!(
            Engine::readdir(&mut fs, b"/"),
            Err(FsError::Corrupt)
        ));
    }

    #[test]
    fn a_multi_extent_chain_lists_once_and_resolves_to_its_total_size() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![
            record_bytes(b"F.BIN;1", 18, 2048, FLAG_MULTI_EXTENT, 0, 0),
            record_bytes(b"F.BIN;1", 19, 2048, FLAG_MULTI_EXTENT, 0, 0),
            record_bytes(b"F.BIN;1", 20, 1000, 0, 0, 0),
            record_bytes(b"GHOST.TXT;1", 21, 7, FLAG_ASSOCIATED, 0, 0),
        ];
        put_directory(&mut device, 17, &root);
        let mut fs = FileSystem::new(device).expect("volume opens");
        let items = Engine::readdir(&mut fs, b"/").expect("lists");
        assert_eq!(names_of(&items), vec![b"f.bin".as_slice()]);
        let meta = Engine::lookup(&mut fs, b"/f.bin").expect("found");
        assert_eq!(meta.size(), 5096);
        assert!(matches!(
            Engine::open(&mut fs, b"/f.bin"),
            Err(FsError::Unsupported)
        ));
    }

    #[test]
    fn a_chain_member_past_the_device_is_corrupt() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![
            record_bytes(b"F.BIN;1", 18, 2048, FLAG_MULTI_EXTENT, 0, 0),
            record_bytes(b"F.BIN;1", 100, 2048, 0, 0, 0),
        ];
        put_directory(&mut device, 17, &root);
        let mut fs = FileSystem::new(device).expect("volume opens");
        let items = Engine::readdir(&mut fs, b"/").expect("lists");
        assert_eq!(names_of(&items), vec![b"f.bin".as_slice()]);
        assert!(matches!(
            Engine::lookup(&mut fs, b"/f.bin"),
            Err(FsError::Corrupt)
        ));
        assert!(matches!(
            Engine::open(&mut fs, b"/f.bin"),
            Err(FsError::Corrupt)
        ));
    }

    #[test]
    fn an_interleaved_file_is_listed_and_open_is_unsupported() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![record_bytes(b"IX.TXT;1", 18, 4096, 0, 0, 8)];
        put_directory(&mut device, 17, &root);
        let mut fs = FileSystem::new(device).expect("volume opens");
        let items = Engine::readdir(&mut fs, b"/").expect("lists");
        assert_eq!(names_of(&items), vec![b"ix.txt".as_slice()]);
        let meta = Engine::lookup(&mut fs, b"/ix.txt").expect("found");
        assert_eq!(meta.size(), 4096);
        assert!(matches!(
            Engine::open(&mut fs, b"/ix.txt"),
            Err(FsError::Unsupported)
        ));
    }

    #[test]
    fn extended_attribute_blocks_are_skipped_before_the_data() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![record_bytes(b"ATTR.TXT;1", 18, 5, 0, 2, 0)];
        put_directory(&mut device, 17, &root);
        device.put(18, &vec![b'j'; BLOCK_BYTES]);
        device.put(19, &vec![b'k'; BLOCK_BYTES]);
        device.put(20, b"hello");
        let mut fs = FileSystem::new(device).expect("volume opens");
        let handle = Engine::open(&mut fs, b"/attr.txt").expect("open");
        let mut buf = [0u8; 5];
        assert_eq!(Engine::read(&mut fs, handle, 0, &mut buf).expect("read"), 5);
        assert_eq!(&buf, b"hello");
    }

    #[test]
    fn the_system_use_tail_after_a_name_is_ignored() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let mut record = vec![0u8; 120];
        record[0] = 120;
        record[2..6].copy_from_slice(&18u32.to_le_bytes());
        record[10..14].copy_from_slice(&5u32.to_le_bytes());
        record[32] = 11;
        record[33..44].copy_from_slice(b"HELLO.TXT;1");
        record[44..].fill(b'X');
        device.put_record(17, 0, &record);
        device.put(18, b"hello");
        let mut fs = FileSystem::new(device).expect("volume opens");
        let meta = Engine::lookup(&mut fs, b"/hello.txt").expect("found");
        assert_eq!(meta.size(), 5);
        let handle = Engine::open(&mut fs, b"/hello.txt").expect("open");
        let mut buf = [0u8; 5];
        assert_eq!(Engine::read(&mut fs, handle, 0, &mut buf).expect("read"), 5);
        assert_eq!(&buf, b"hello");
    }

    #[test]
    fn a_closed_handle_is_bad_and_a_live_one_survives() {
        let mut fs = engine();
        let first = Engine::open(&mut fs, b"/hello.txt").expect("first");
        let second = Engine::open(&mut fs, b"/hello.txt").expect("second");
        Engine::close(&mut fs, first).expect("close first");
        assert!(matches!(
            Engine::read(&mut fs, first, 0, &mut [0u8; 1]),
            Err(FsError::BadHandle)
        ));
        assert!(matches!(Engine::stat(&mut fs, first), Err(FsError::BadHandle)));
        assert!(matches!(Engine::close(&mut fs, first), Err(FsError::BadHandle)));
        let mut buf = [0u8; 5];
        assert_eq!(Engine::read(&mut fs, second, 0, &mut buf).expect("second reads"), 5);
        assert_eq!(&buf, b"hello");
        Engine::close(&mut fs, second).expect("close second");
    }

    #[test]
    fn opening_a_directory_or_the_root_is_refused() {
        let mut fs = engine();
        assert!(matches!(Engine::open(&mut fs, b"/"), Err(FsError::IsADirectory)));
        assert!(matches!(
            Engine::open(&mut fs, b"/sub"),
            Err(FsError::IsADirectory)
        ));
    }

    #[test]
    fn missing_names_and_a_file_as_parent_are_reported() {
        let mut fs = engine();
        assert!(matches!(
            Engine::lookup(&mut fs, b"/nope"),
            Err(FsError::NotFound)
        ));
        assert!(matches!(
            Engine::lookup(&mut fs, b"/hello.txt/inner"),
            Err(FsError::NotADirectory)
        ));
        assert!(matches!(
            Engine::readdir(&mut fs, b"/hello.txt"),
            Err(FsError::NotADirectory)
        ));
    }

    #[test]
    fn a_read_spans_blocks_and_sends_the_middle_as_one_run() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![record_bytes(b"BIG.BIN;1", 18, 5 * BLOCK_BYTES as u64, 0, 0, 0)];
        put_directory(&mut device, 17, &root);
        for index in 0..5u64 {
            let at = (18 + index) as usize * BLOCK_BYTES;
            let byte = (index * 37 + 11) as u8;
            device.bytes[at..at + BLOCK_BYTES].fill(byte);
        }
        let mut fs = FileSystem::new(device).expect("volume opens");
        let handle = Engine::open(&mut fs, b"/big.bin").expect("open");
        fs.device.runs.clear();
        let mut buf = vec![0u8; 4 * BLOCK_BYTES + 100];
        let read = Engine::read(&mut fs, handle, 100, &mut buf).expect("read");
        assert_eq!(read, 4 * BLOCK_BYTES + 100);
        for (index, byte) in buf.iter().enumerate() {
            let source = 100 + index;
            let expected = ((source / BLOCK_BYTES) as u64 * 37 + 11) as u8;
            assert_eq!(*byte, expected, "byte {index}");
        }
        assert_eq!(fs.device.runs, vec![(18, 1), (19, 3), (22, 1)]);
        assert_eq!(fs.device.writes, 0);
        assert_eq!(fs.device.flushes, 0);
    }

    #[test]
    fn an_aligned_read_is_one_run_of_whole_blocks() {
        let mut device = TestDevice::new(32);
        device.put(16, &descriptor_bytes(17, BLOCK_BYTES as u64));
        let root = vec![record_bytes(b"WIDE.BIN;1", 18, 6 * BLOCK_BYTES as u64, 0, 0, 0)];
        put_directory(&mut device, 17, &root);
        for index in 0..6u64 {
            let at = (18 + index) as usize * BLOCK_BYTES;
            let byte = (index * 37 + 11) as u8;
            device.bytes[at..at + BLOCK_BYTES].fill(byte);
        }
        let mut fs = FileSystem::new(device).expect("volume opens");
        let handle = Engine::open(&mut fs, b"/wide.bin").expect("open");
        fs.device.runs.clear();
        let mut buf = vec![0u8; 4 * BLOCK_BYTES];
        assert_eq!(
            Engine::read(&mut fs, handle, 0, &mut buf).expect("read"),
            4 * BLOCK_BYTES
        );
        for (index, byte) in buf.iter().enumerate() {
            let expected = ((index / BLOCK_BYTES) as u64 * 37 + 11) as u8;
            assert_eq!(*byte, expected, "byte {index}");
        }
        assert_eq!(fs.device.runs, vec![(18, 4)]);
    }

    #[test]
    fn every_write_operation_is_unsupported_and_the_device_stays_untouched() {
        let mut fs = engine();
        let handle = Engine::open(&mut fs, b"/hello.txt").expect("open");
        assert!(matches!(
            Engine::create(&mut fs, b"/new.txt"),
            Err(FsError::Unsupported)
        ));
        assert!(matches!(
            Engine::mkdir(&mut fs, b"/newdir"),
            Err(FsError::Unsupported)
        ));
        assert!(matches!(
            Engine::rmdir(&mut fs, b"/sub"),
            Err(FsError::Unsupported)
        ));
        assert!(matches!(
            Engine::remove(&mut fs, b"/hello.txt"),
            Err(FsError::Unsupported)
        ));
        assert!(matches!(
            Engine::write(&mut fs, handle, 0, b"nope"),
            Err(FsError::Unsupported)
        ));
        assert_eq!(Engine::sync(&mut fs), Ok(()));
        assert_eq!(fs.device.writes, 0);
        assert_eq!(fs.device.flushes, 0);
    }

    #[test]
    fn paths_parse_like_the_other_engines() {
        let mut fs = engine();
        assert!(matches!(
            Engine::lookup(&mut fs, b""),
            Err(FsError::InvalidPath)
        ));
        assert!(matches!(
            Engine::lookup(&mut fs, b"hello"),
            Err(FsError::InvalidPath)
        ));
        assert!(matches!(
            Engine::lookup(&mut fs, b"//hello.txt"),
            Err(FsError::InvalidPath)
        ));
        assert!(matches!(
            Engine::lookup(&mut fs, b"/sub//deep.txt"),
            Err(FsError::InvalidPath)
        ));
        let deep = Engine::lookup(&mut fs, b"/sub/deep.txt").expect("found");
        assert_eq!(deep.size(), 4);
    }
}
