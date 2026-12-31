use std::fmt;

pub const BLOCK_BYTES: usize = 2048;

const PVD_BLOCK: u64 = 16;
const TERMINATOR_BLOCK: u64 = 17;
const FIRST_DATA_BLOCK: u64 = 18;
const MAX_NAME_BYTES: usize = 8;
const FLAG_DIRECTORY: u8 = 0x02;
const EPOCH_DATE: [u8; 7] = [0x46, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00];
const VOLUME_ID: &[u8] = b"ROSXPSX";
const IDENTIFIER_FIELDS_END: usize = 1362;
const FILE_STRUCTURE_VERSION_OFFSET: usize = 881;

#[derive(Debug)]
pub enum DiscError {
    RootNotADirectory,
    EmptyName,
    NameTooLong { name: String, limit: usize },
}

impl fmt::Display for DiscError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RootNotADirectory => write!(f, "the disc root must be a directory"),
            Self::EmptyName => write!(f, "the disc carries an empty name"),
            Self::NameTooLong { name, limit } => write!(
                f,
                "the disc name {name:?} exceeds the ISO 9660 level 1 stem of {limit} bytes"
            ),
        }
    }
}

pub enum Entry {
    File { name: String, data: Vec<u8> },
    Dir { name: String, children: Vec<Entry> },
}

impl Entry {
    fn name(&self) -> &str {
        match self {
            Self::File { name, .. } => name,
            Self::Dir { name, .. } => name,
        }
    }
}

struct BuiltChild {
    ident: Vec<u8>,
    directory: bool,
    extent: u64,
    size: u64,
    data: Vec<u8>,
}

struct BuiltDir {
    number: u16,
    parent: u16,
    pt_ident: Vec<u8>,
    extent: u64,
    size: u64,
    children: Vec<BuiltChild>,
}

struct Builder {
    next_block: u64,
    number: u16,
    dirs: Vec<BuiltDir>,
    pt_size: usize,
    pt_l_extent: u64,
    pt_m_extent: u64,
}

pub fn write(root: &Entry) -> Result<Vec<u8>, DiscError> {
    if !matches!(root, Entry::Dir { .. }) {
        return Err(DiscError::RootNotADirectory);
    }
    let mut builder = Builder {
        next_block: FIRST_DATA_BLOCK,
        number: 0,
        dirs: Vec::new(),
        pt_size: 0,
        pt_l_extent: 0,
        pt_m_extent: 0,
    };
    builder.build(root, 1)?;
    builder.dirs.sort_by_key(|dir| dir.number);
    builder.allocate_rest();
    Ok(builder.emit())
}

impl Builder {
    fn build(&mut self, entry: &Entry, parent_number: u16) -> Result<usize, DiscError> {
        let children = match entry {
            Entry::Dir { children, .. } => children,
            Entry::File { .. } => return Err(DiscError::RootNotADirectory),
        };
        self.number += 1;
        let number = self.number;
        let mut ordered: Vec<&Entry> = children.iter().collect();
        ordered.sort_by_key(|entry| entry.name().to_ascii_uppercase());
        let mut prepared: Vec<(&Entry, Vec<u8>)> = Vec::with_capacity(ordered.len());
        let mut record_bytes = 34 + 34;
        for child in ordered {
            let name = child.name();
            if name.is_empty() {
                return Err(DiscError::EmptyName);
            }
            if name.len() > MAX_NAME_BYTES {
                return Err(DiscError::NameTooLong {
                    name: name.to_string(),
                    limit: MAX_NAME_BYTES,
                });
            }
            let ident = match child {
                Entry::Dir { .. } => name.to_ascii_uppercase().into_bytes(),
                Entry::File { .. } => file_identifier(name),
            };
            record_bytes = directory_record_at(record_bytes, ident.len()) + record_len(ident.len());
            prepared.push((child, ident));
        }
        let extent = self.next_block;
        let blocks = div_ceil(record_bytes, BLOCK_BYTES).max(1);
        self.next_block += blocks as u64;
        let size = blocks as u64 * BLOCK_BYTES as u64;
        let pt_ident = if number == 1 {
            vec![0]
        } else {
            entry.name().to_ascii_uppercase().into_bytes()
        };
        let mut built = Vec::with_capacity(prepared.len());
        for (child, ident) in prepared {
            match child {
                Entry::Dir { .. } => {
                    let index = self.build(child, number)?;
                    let dir = &self.dirs[index];
                    built.push(BuiltChild {
                        ident,
                        directory: true,
                        extent: dir.extent,
                        size: dir.size,
                        data: Vec::new(),
                    });
                }
                Entry::File { data, .. } => built.push(BuiltChild {
                    ident,
                    directory: false,
                    extent: 0,
                    size: data.len() as u64,
                    data: data.clone(),
                }),
            }
        }
        self.dirs.push(BuiltDir {
            number,
            parent: parent_number,
            pt_ident,
            extent,
            size,
            children: built,
        });
        Ok(self.dirs.len() - 1)
    }

    fn allocate_rest(&mut self) {
        self.pt_size = self
            .dirs
            .iter()
            .map(|dir| path_record_len(dir.pt_ident.len()))
            .sum();
        let pt_blocks = div_ceil(self.pt_size, BLOCK_BYTES).max(1) as u64;
        self.pt_l_extent = self.next_block;
        self.next_block += pt_blocks;
        self.pt_m_extent = self.next_block;
        self.next_block += pt_blocks;
        for dir in &mut self.dirs {
            for child in &mut dir.children {
                if !child.directory {
                    child.extent = self.next_block;
                    self.next_block += div_ceil(child.size as usize, BLOCK_BYTES) as u64;
                }
            }
        }
    }

    fn emit(&self) -> Vec<u8> {
        let mut buf = vec![0u8; (self.next_block * BLOCK_BYTES as u64) as usize];
        self.emit_pvd(&mut buf);
        self.emit_terminator(&mut buf);
        self.emit_directories(&mut buf);
        self.emit_path_tables(&mut buf);
        self.emit_files(&mut buf);
        buf
    }

    fn emit_pvd(&self, buf: &mut [u8]) {
        let pvd = PVD_BLOCK as usize * BLOCK_BYTES;
        buf[pvd] = 1;
        buf[pvd + 1..pvd + 6].copy_from_slice(b"CD001");
        buf[pvd + 6] = 1;
        fill(buf, pvd + 8, 32, b' ');
        buf[pvd + 40..pvd + 40 + VOLUME_ID.len()].copy_from_slice(VOLUME_ID);
        fill(buf, pvd + 40 + VOLUME_ID.len(), 72 - 40 - VOLUME_ID.len(), b' ');
        put_both_u32(buf, pvd + 80, self.next_block as u32);
        put_both_u16(buf, pvd + 128, BLOCK_BYTES as u16);
        put_both_u32(buf, pvd + 132, self.pt_size as u32);
        put_u32_le(buf, pvd + 140, self.pt_l_extent as u32);
        put_u32_be(buf, pvd + 148, self.pt_m_extent as u32);
        let root = &self.dirs[0];
        write_dir_record(buf, pvd + 156, &[0], root.extent, root.size, FLAG_DIRECTORY);
        fill(buf, pvd + 190, IDENTIFIER_FIELDS_END - 190, b' ');
        buf[pvd + FILE_STRUCTURE_VERSION_OFFSET] = 1;
    }

    fn emit_terminator(&self, buf: &mut [u8]) {
        let term = TERMINATOR_BLOCK as usize * BLOCK_BYTES;
        buf[term] = 0xff;
        buf[term + 1..term + 6].copy_from_slice(b"CD001");
        buf[term + 6] = 1;
    }

    fn emit_directories(&self, buf: &mut [u8]) {
        for dir in &self.dirs {
            let mut pos = dir.extent as usize * BLOCK_BYTES;
            pos = directory_record_at(pos, 1);
            pos = write_dir_record(buf, pos, &[0], dir.extent, dir.size, FLAG_DIRECTORY);
            let parent = &self.dirs[dir.parent as usize - 1];
            pos = directory_record_at(pos, 1);
            pos = write_dir_record(buf, pos, &[1], parent.extent, parent.size, FLAG_DIRECTORY);
            for child in &dir.children {
                let flags = if child.directory { FLAG_DIRECTORY } else { 0 };
                pos = directory_record_at(pos, child.ident.len());
                pos = write_dir_record(buf, pos, &child.ident, child.extent, child.size, flags);
            }
        }
    }

    fn emit_path_tables(&self, buf: &mut [u8]) {
        let mut pos = self.pt_l_extent as usize * BLOCK_BYTES;
        for dir in &self.dirs {
            pos = write_path_record(buf, pos, &dir.pt_ident, dir.extent, dir.parent, true);
        }
        let mut pos = self.pt_m_extent as usize * BLOCK_BYTES;
        for dir in &self.dirs {
            pos = write_path_record(buf, pos, &dir.pt_ident, dir.extent, dir.parent, false);
        }
    }

    fn emit_files(&self, buf: &mut [u8]) {
        for dir in &self.dirs {
            for child in &dir.children {
                if child.directory || child.data.is_empty() {
                    continue;
                }
                let at = child.extent as usize * BLOCK_BYTES;
                buf[at..at + child.data.len()].copy_from_slice(&child.data);
            }
        }
    }
}

fn file_identifier(name: &str) -> Vec<u8> {
    let upper = name.to_ascii_uppercase();
    if upper.contains('.') {
        format!("{upper};1").into_bytes()
    } else {
        format!("{upper}.;1").into_bytes()
    }
}

fn record_len(ident_len: usize) -> usize {
    even(33 + ident_len)
}

fn directory_record_at(at: usize, ident_len: usize) -> usize {
    let offset = at % BLOCK_BYTES;
    if offset + record_len(ident_len) > BLOCK_BYTES {
        at + BLOCK_BYTES - offset
    } else {
        at
    }
}

fn path_record_len(ident_len: usize) -> usize {
    even(8 + ident_len)
}

fn even(value: usize) -> usize {
    if value % 2 == 0 {
        value
    } else {
        value + 1
    }
}

fn div_ceil(value: usize, divisor: usize) -> usize {
    value.div_ceil(divisor)
}

fn fill(buf: &mut [u8], at: usize, len: usize, byte: u8) {
    for slot in &mut buf[at..at + len] {
        *slot = byte;
    }
}

fn put_u16_le(buf: &mut [u8], at: usize, value: u16) {
    buf[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u16_be(buf: &mut [u8], at: usize, value: u16) {
    buf[at..at + 2].copy_from_slice(&value.to_be_bytes());
}

fn put_u32_le(buf: &mut [u8], at: usize, value: u32) {
    buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u32_be(buf: &mut [u8], at: usize, value: u32) {
    buf[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn put_both_u16(buf: &mut [u8], at: usize, value: u16) {
    put_u16_le(buf, at, value);
    put_u16_be(buf, at + 2, value);
}

fn put_both_u32(buf: &mut [u8], at: usize, value: u32) {
    put_u32_le(buf, at, value);
    put_u32_be(buf, at + 4, value);
}

fn write_dir_record(
    buf: &mut [u8],
    at: usize,
    ident: &[u8],
    extent: u64,
    size: u64,
    flags: u8,
) -> usize {
    let ident_len = ident.len();
    let length = record_len(ident_len);
    buf[at] = length as u8;
    buf[at + 1] = 0;
    put_both_u32(buf, at + 2, extent as u32);
    put_both_u32(buf, at + 10, size as u32);
    buf[at + 18..at + 25].copy_from_slice(&EPOCH_DATE);
    buf[at + 25] = flags;
    buf[at + 26] = 0;
    buf[at + 27] = 0;
    put_both_u16(buf, at + 28, 1);
    buf[at + 32] = ident_len as u8;
    buf[at + 33..at + 33 + ident_len].copy_from_slice(ident);
    at + length
}

fn write_path_record(
    buf: &mut [u8],
    at: usize,
    ident: &[u8],
    extent: u64,
    parent: u16,
    little_endian: bool,
) -> usize {
    let ident_len = ident.len();
    let length = path_record_len(ident_len);
    buf[at] = ident_len as u8;
    buf[at + 1] = 0;
    if little_endian {
        put_u32_le(buf, at + 2, extent as u32);
        put_u16_le(buf, at + 6, parent);
    } else {
        put_u32_be(buf, at + 2, extent as u32);
        put_u16_be(buf, at + 6, parent);
    }
    buf[at + 8..at + 8 + ident_len].copy_from_slice(ident);
    at + length
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_core::device::BlockDevice;
    use fs_core::engine::{Engine, Kind, MetadataView};
    use fs_core::error::IoError;
    use rxiso::FileSystem;

    struct ImageDevice {
        bytes: Vec<u8>,
    }

    impl BlockDevice for ImageDevice {
        fn block_count(&self) -> u64 {
            (self.bytes.len() / BLOCK_BYTES) as u64
        }

        fn read_block(&mut self, block: u64, buf: &mut [u8]) -> Result<(), IoError> {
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

        fn write_block(&mut self, _block: u64, _buf: &[u8]) -> Result<(), IoError> {
            panic!("the writer mounted read-only");
        }

        fn flush(&mut self) -> Result<(), IoError> {
            panic!("the writer mounted read-only");
        }
    }

    fn mount(image: Vec<u8>) -> FileSystem<ImageDevice> {
        FileSystem::new(ImageDevice { bytes: image }).expect("the written image mounts")
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|index| (index * 37 + 11) as u8).collect()
    }

    fn sample_tree() -> Entry {
        Entry::Dir {
            name: "root".to_string(),
            children: vec![
                Entry::Dir {
                    name: "sub".to_string(),
                    children: vec![Entry::File {
                        name: "deep".to_string(),
                        data: b"deep text".to_vec(),
                    }],
                },
                Entry::File {
                    name: "hello".to_string(),
                    data: b"hello".to_vec(),
                },
                Entry::File {
                    name: "empty".to_string(),
                    data: Vec::new(),
                },
                Entry::File {
                    name: "big".to_string(),
                    data: pattern(5000),
                },
                Entry::Dir {
                    name: "void".to_string(),
                    children: Vec::new(),
                },
            ],
        }
    }

    fn listed(fs: &mut FileSystem<ImageDevice>, path: &[u8]) -> Vec<Vec<u8>> {
        let mut names: Vec<Vec<u8>> = Engine::readdir(fs, path)
            .expect("lists")
            .iter()
            .map(|item| item.name.clone())
            .collect();
        names.sort();
        names
    }

    fn size_of(fs: &mut FileSystem<ImageDevice>, path: &[u8]) -> (Kind, u64) {
        let meta = Engine::lookup(fs, path).unwrap_or_else(|err| panic!("{path:?}: {err:?}"));
        (meta.kind(), meta.size())
    }

    fn read_all(fs: &mut FileSystem<ImageDevice>, path: &[u8]) -> Vec<u8> {
        let handle = Engine::open(fs, path).expect("opens");
        let size = Engine::stat(fs, handle).expect("stats").size() as usize;
        let mut buf = vec![0u8; size];
        assert_eq!(Engine::read(fs, handle, 0, &mut buf).expect("reads"), size);
        Engine::close(fs, handle).expect("closes");
        buf
    }

    #[test]
    fn the_written_image_lists_every_name_rxiso_resolves() {
        let mut fs = mount(write(&sample_tree()).expect("writes"));
        assert_eq!(
            listed(&mut fs, b"/"),
            vec![
                b"big".to_vec(),
                b"empty".to_vec(),
                b"hello".to_vec(),
                b"sub".to_vec(),
                b"void".to_vec(),
            ]
        );
        assert_eq!(listed(&mut fs, b"/sub"), vec![b"deep".to_vec()]);
        assert_eq!(listed(&mut fs, b"/void"), Vec::<Vec<u8>>::new());
        assert_eq!(size_of(&mut fs, b"/"), (Kind::Directory, 2048));
        assert_eq!(size_of(&mut fs, b"/sub"), (Kind::Directory, 2048));
        assert_eq!(size_of(&mut fs, b"/hello"), (Kind::Regular, 5));
        assert_eq!(size_of(&mut fs, b"/empty"), (Kind::Regular, 0));
        assert_eq!(size_of(&mut fs, b"/big"), (Kind::Regular, 5000));
        assert_eq!(size_of(&mut fs, b"/sub/deep"), (Kind::Regular, 9));
        let upper = Engine::lookup(&mut fs, b"/HELLO").expect("case folds");
        assert_eq!(upper.size(), 5);
    }

    #[test]
    fn every_file_reads_back_byte_for_byte() {
        let mut fs = mount(write(&sample_tree()).expect("writes"));
        assert_eq!(read_all(&mut fs, b"/hello"), b"hello".to_vec());
        assert_eq!(read_all(&mut fs, b"/empty"), Vec::<u8>::new());
        assert_eq!(read_all(&mut fs, b"/sub/deep"), b"deep text".to_vec());
        assert_eq!(read_all(&mut fs, b"/big"), pattern(5000));
    }

    #[test]
    fn a_directory_with_records_across_blocks_round_trips() {
        let children = (0..50)
            .map(|index| Entry::File {
                name: format!("f{index:02}"),
                data: vec![index as u8],
            })
            .collect();
        let tree = Entry::Dir {
            name: "root".to_string(),
            children,
        };
        let mut fs = mount(write(&tree).expect("writes"));
        assert_eq!(listed(&mut fs, b"/").len(), 50);
        assert_eq!(size_of(&mut fs, b"/"), (Kind::Directory, 4096));
        for index in 0..50 {
            let path = format!("/f{index:02}");
            assert_eq!(read_all(&mut fs, path.as_bytes()), vec![index as u8]);
        }
    }

    #[test]
    fn a_name_past_the_level_one_stem_is_refused_by_name() {
        let tree = Entry::Dir {
            name: "root".to_string(),
            children: vec![Entry::File {
                name: "waytoolong".to_string(),
                data: Vec::new(),
            }],
        };
        let err = write(&tree).expect_err("refuses");
        assert!(
            matches!(err, DiscError::NameTooLong { ref name, limit: 8 } if name == "waytoolong"),
            "the error names the offender: {err:?}"
        );
        assert!(err.to_string().contains("waytoolong"));
    }

    #[test]
    fn an_empty_name_and_a_file_root_are_refused() {
        let empty = Entry::Dir {
            name: "root".to_string(),
            children: vec![Entry::File {
                name: "".to_string(),
                data: Vec::new(),
            }],
        };
        assert!(matches!(write(&empty), Err(DiscError::EmptyName)));
        let file_root = Entry::File {
            name: "root".to_string(),
            data: Vec::new(),
        };
        assert!(matches!(write(&file_root), Err(DiscError::RootNotADirectory)));
    }

    #[test]
    fn the_image_starts_with_a_system_area_pvd_and_terminator() {
        let image = write(&sample_tree()).expect("writes");
        assert_eq!(image.len() % BLOCK_BYTES, 0);
        assert!(image[..16 * BLOCK_BYTES].iter().all(|byte| *byte == 0));
        assert_eq!(&image[16 * BLOCK_BYTES..16 * BLOCK_BYTES + 7], b"\x01CD001\x01");
        assert_eq!(&image[17 * BLOCK_BYTES..17 * BLOCK_BYTES + 7], b"\xffCD001\x01");
        assert_eq!(
            u16::from_le_bytes([
                image[16 * BLOCK_BYTES + 0x80],
                image[16 * BLOCK_BYTES + 0x81]
            ]),
            BLOCK_BYTES as u16
        );
        assert_eq!(image[16 * BLOCK_BYTES + FILE_STRUCTURE_VERSION_OFFSET], 1);
    }
}
