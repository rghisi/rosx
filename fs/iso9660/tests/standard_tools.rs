use fs_core::device::BlockDevice;
use fs_core::engine::{Engine, Kind, MetadataView};
use fs_core::error::IoError;
use rxiso::FileSystem;

const IMAGE: &[u8] = include_bytes!("../fixtures/rosx-test.iso");
const BLOCK: usize = 2048;

struct ImageDevice;

impl BlockDevice for ImageDevice {
    fn block_count(&self) -> u64 {
        (IMAGE.len() / BLOCK) as u64
    }

    fn read_block(&mut self, block: u64, buf: &mut [u8]) -> Result<(), IoError> {
        if buf.len() != BLOCK {
            return Err(IoError::Device);
        }
        let at = block as usize * BLOCK;
        let Some(region) = IMAGE.get(at..at + BLOCK) else {
            return Err(IoError::Device);
        };
        buf.copy_from_slice(region);
        Ok(())
    }

    fn write_block(&mut self, _block: u64, _buf: &[u8]) -> Result<(), IoError> {
        panic!("the engine wrote to the device");
    }

    fn flush(&mut self) -> Result<(), IoError> {
        panic!("the engine flushed the device");
    }
}

fn engine() -> FileSystem<ImageDevice> {
    FileSystem::new(ImageDevice).expect("the mastered image mounts")
}

fn pattern_byte(index: usize) -> u8 {
    ((index / BLOCK) * 37 + 11) as u8
}

#[test]
fn the_mastered_image_lists_every_name_generate_sh_wrote() {
    let mut fs = engine();
    let items = Engine::readdir(&mut fs, b"/").expect("root listing");
    let mut names: Vec<&[u8]> = items.iter().map(|item| item.name.as_slice()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            b"data.bin".as_slice(),
            b"empty.txt",
            b"hello.txt",
            b"init.cfg",
            b"longer_n.tex",
            b"many",
            b"nested",
            b"readme.txt",
            b"shell",
        ]
    );
    let directories: Vec<&[u8]> = items
        .iter()
        .filter(|item| item.kind == Kind::Directory)
        .map(|item| item.name.as_slice())
        .collect();
    assert_eq!(directories, vec![b"many".as_slice(), b"nested"]);
}

#[test]
fn every_file_carries_the_size_generate_sh_wrote() {
    let mut fs = engine();
    let expected = [
        ("/hello.txt", 20u64),
        ("/init.cfg", 12),
        ("/empty.txt", 0),
        ("/shell", 11),
        ("/longer_n.tex", 28),
        ("/readme.txt", 7700),
        ("/data.bin", 10240),
        ("/nested/deep.txt", 10),
    ];
    for (path, size) in expected {
        let meta = Engine::lookup(&mut fs, path.as_bytes())
            .unwrap_or_else(|err| panic!("{path}: {err:?}"));
        assert_eq!(meta.kind(), Kind::Regular, "{path}");
        assert_eq!(meta.size(), size, "{path}");
    }
    for directory in ["/many", "/nested"] {
        let meta = Engine::lookup(&mut fs, directory.as_bytes())
            .unwrap_or_else(|err| panic!("{directory}: {err:?}"));
        assert_eq!(meta.kind(), Kind::Directory, "{directory}");
    }
    let upper = Engine::lookup(&mut fs, b"/DATA.BIN").expect("case-insensitive");
    assert_eq!(upper.size(), 10240);
}

#[test]
fn the_many_directory_carries_sixty_filler_files() {
    let mut fs = engine();
    let items = Engine::readdir(&mut fs, b"/many").expect("listing");
    assert_eq!(items.len(), 60);
    let mut listed: Vec<Vec<u8>> = items.iter().map(|item| item.name.clone()).collect();
    listed.sort();
    let mut expected: Vec<Vec<u8>> = (1..=60u32)
        .map(|number| format!("f{number}.txt").into_bytes())
        .collect();
    expected.sort();
    assert_eq!(listed, expected);
    for number in 1..=60u32 {
        let path = format!("/many/f{number}.txt");
        let meta = Engine::lookup(&mut fs, path.as_bytes())
            .unwrap_or_else(|err| panic!("{path}: {err:?}"));
        assert_eq!(meta.kind(), Kind::Regular, "{path}");
        assert_eq!(meta.size(), if number < 10 { 9 } else { 10 }, "{path}");
    }
}

#[test]
fn the_patterned_binary_reads_back_byte_for_byte() {
    let mut fs = engine();
    let handle = Engine::open(&mut fs, b"/data.bin").expect("open");
    let mut whole = vec![0u8; 10240];
    assert_eq!(
        Engine::read(&mut fs, handle, 0, &mut whole).expect("whole read"),
        10240
    );
    for (index, byte) in whole.iter().enumerate() {
        assert_eq!(*byte, pattern_byte(index), "byte {index}");
    }
    let mut middle = vec![0u8; 5000];
    assert_eq!(
        Engine::read(&mut fs, handle, 1000, &mut middle).expect("middle read"),
        5000
    );
    for (index, byte) in middle.iter().enumerate() {
        assert_eq!(*byte, pattern_byte(1000 + index), "byte {index}");
    }
    let mut tail = [0u8; 100];
    assert_eq!(
        Engine::read(&mut fs, handle, 10240, &mut tail).expect("at end"),
        0
    );
    assert_eq!(
        Engine::read(&mut fs, handle, 10235, &mut tail).expect("short read"),
        5
    );
    assert_eq!(
        Engine::read(&mut fs, handle, 999_999, &mut tail).expect("far past"),
        0
    );
    Engine::close(&mut fs, handle).expect("close");
}

#[test]
fn the_text_files_read_back_their_content() {
    let mut fs = engine();
    let cases = [
        ("/hello.txt", &b"hello from the disc\n"[..]),
        ("/init.cfg", &b"init config\n"[..]),
        ("/shell", &b"shell stub\n"[..]),
        ("/longer_n.tex", &b"a longer name that gets cut\n"[..]),
        ("/nested/deep.txt", &b"deep text\n"[..]),
    ];
    for (path, content) in cases {
        let handle = Engine::open(&mut fs, path.as_bytes())
            .unwrap_or_else(|err| panic!("{path}: {err:?}"));
        let mut buf = vec![0u8; content.len()];
        assert_eq!(
            Engine::read(&mut fs, handle, 0, &mut buf).expect("read"),
            content.len(),
            "{path}"
        );
        assert_eq!(&buf, content, "{path}");
        Engine::close(&mut fs, handle).expect("close");
    }
    let empty = Engine::open(&mut fs, b"/empty.txt").expect("open empty");
    let mut buf = [0u8; 1];
    assert_eq!(Engine::read(&mut fs, empty, 0, &mut buf).expect("read"), 0);
    assert_eq!(Engine::stat(&mut fs, empty).expect("stat").size(), 0);
    let readme = Engine::open(&mut fs, b"/readme.txt").expect("open readme");
    let mut head = [0u8; 16];
    assert_eq!(Engine::read(&mut fs, readme, 0, &mut head).expect("head"), 16);
    assert_eq!(&head, b"readme line 001 ");
}
