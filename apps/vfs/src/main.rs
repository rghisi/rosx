#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::{ClientError, EntityKind, Vfs, MODE_CREATE, MODE_WRITE};
use vfs_protocol::wire::VfsError;

const NOTES_BYTES: usize = 9216;
const HOLE_END: usize = 8192;
const BLOB_BYTES: usize = 131072;

fn vfs_byte(file_offset: usize) -> u8 {
    (file_offset as u64).wrapping_mul(29).wrapping_add(11) as u8
}

fn listed(names: &[String], name: &str) -> bool {
    names.iter().any(|entry| entry == name)
}

fn under(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn failed(check: &str) -> bool {
    println!("vfs error: {check}");
    false
}

fn run(vfs: &Vfs, dir: &str) -> bool {
    let notes_path = under(dir, "notes.txt");
    let blob_path = under(dir, "blob.bin");
    let missing_path = under(dir, "missing.txt");
    match vfs.stat(&notes_path) {
        Err(ClientError::Vfs(VfsError::NotFound)) => {}
        _ => return failed("stat ghost denied"),
    }
    println!("vfs ok: stat ghost denied");

    match vfs.stat("/srv/randomd") {
        Ok(entity) if entity.kind == EntityKind::File && entity.size > 0 => {}
        _ => return failed("stat randomd present"),
    }
    println!("vfs ok: stat randomd present");

    let Ok(mut notes) = vfs.open(&notes_path, MODE_WRITE | MODE_CREATE) else {
        return failed("create notes.txt");
    };
    println!("vfs ok: create notes.txt");

    let head: Vec<u8> = (0..4096).map(vfs_byte).collect();
    if notes.write(&head).is_err() || notes.offset() != 4096 {
        return failed("write 4096 at 0");
    }
    println!("vfs ok: write 4096 at 0");
    if notes.close().is_err() {
        return failed("write 4096 at 0");
    }

    let Ok(mut notes) = vfs.open(&notes_path, MODE_WRITE) else {
        return failed("write 1024 at 8192");
    };
    notes.seek(HOLE_END as u64);
    let tail: Vec<u8> = (HOLE_END..HOLE_END + 1024).map(vfs_byte).collect();
    if notes.write(&tail).is_err() || notes.offset() != NOTES_BYTES as u64 {
        return failed("write 1024 at 8192");
    }
    println!("vfs ok: write 1024 at 8192");
    if notes.close().is_err() {
        return failed("write 1024 at 8192");
    }

    let Ok(mut notes) = vfs.open(&notes_path, 0) else {
        return failed("read 9216 hole zeroed");
    };
    let mut whole = vec![0u8; NOTES_BYTES];
    match notes.read(&mut whole) {
        Ok(NOTES_BYTES) => {}
        _ => return failed("read 9216 hole zeroed"),
    }
    if notes.offset() != NOTES_BYTES as u64 {
        return failed("read 9216 hole zeroed");
    }
    for index in 0..4096 {
        if whole[index] != vfs_byte(index) {
            return failed("read 9216 hole zeroed");
        }
    }
    if !whole[4096..HOLE_END].iter().all(|byte| *byte == 0) {
        return failed("read 9216 hole zeroed");
    }
    for index in HOLE_END..NOTES_BYTES {
        if whole[index] != vfs_byte(index) {
            return failed("read 9216 hole zeroed");
        }
    }
    println!("vfs ok: read 9216 hole zeroed");

    match notes.read(&mut [0u8; 16]) {
        Ok(0) => {}
        _ => return failed("eof at 9216"),
    }
    println!("vfs ok: eof at 9216");
    if notes.close().is_err() {
        return failed("eof at 9216");
    }

    match vfs.stat(&notes_path) {
        Ok(entity) if entity.kind == EntityKind::File && entity.size == NOTES_BYTES as u64 => {}
        _ => return failed("stat notes.txt 9216"),
    }
    println!("vfs ok: stat notes.txt 9216");

    let Ok(mut notes) = vfs.open(&notes_path, MODE_WRITE) else {
        return failed("zero write accepted");
    };
    if notes.write(&[]).is_err() {
        return failed("zero write accepted");
    }
    println!("vfs ok: zero write accepted");
    if notes.close().is_err() {
        return failed("zero write accepted");
    }

    let Ok(mut notes) = vfs.open(&notes_path, 0) else {
        return failed("write denied mode 0");
    };
    match notes.write(&[vfs_byte(0)]) {
        Err(ClientError::Vfs(VfsError::NotPermitted)) => {}
        _ => return failed("write denied mode 0"),
    }
    println!("vfs ok: write denied mode 0");
    if notes.close().is_err() {
        return failed("write denied mode 0");
    }

    let Ok(mut notes) = vfs.open(&notes_path, 0) else {
        return failed("reopen kept 9216");
    };
    match notes.read(&mut whole) {
        Ok(NOTES_BYTES) => {}
        _ => return failed("reopen kept 9216"),
    }
    println!("vfs ok: reopen kept 9216");
    if notes.close().is_err() {
        return failed("reopen kept 9216");
    }

    match vfs.list(dir) {
        Ok(names) if listed(&names, "notes.txt") => {
            println!("  list: {}", names.iter().fold(String::new(), |acc, x| acc + &x.to_string() + ", "));
        }
        _ => return failed("list got notes.txt"),
    }
    println!("vfs ok: list got notes.txt");

    match vfs.open(&notes_path, MODE_CREATE) {
        Err(ClientError::Vfs(VfsError::AlreadyExists)) => {}
        _ => return failed("create existing denied"),
    }
    println!("vfs ok: create existing denied");

    match vfs.open(&missing_path, 0) {
        Err(ClientError::Vfs(VfsError::NotFound)) => {}
        _ => return failed("open missing denied"),
    }
    println!("vfs ok: open missing denied");

    let Ok(mut blob) = vfs.open(&blob_path, MODE_WRITE | MODE_CREATE) else {
        return failed("chunked write 131072");
    };
    let data: Vec<u8> = (0..BLOB_BYTES).map(vfs_byte).collect();
    let outcome = blob.write(&data);
    drop(data);
    if outcome.is_err() || blob.offset() != BLOB_BYTES as u64 {
        return failed("chunked write 131072");
    }
    println!("vfs ok: chunked write 131072");
    if blob.close().is_err() {
        return failed("chunked write 131072");
    }

    let Ok(mut blob) = vfs.open(&blob_path, 0) else {
        return failed("chunked read 131072 verified");
    };
    let mut readback = vec![0u8; BLOB_BYTES];
    match blob.read(&mut readback) {
        Ok(BLOB_BYTES) => {}
        _ => return failed("chunked read 131072 verified"),
    }
    for index in 0..BLOB_BYTES {
        if readback[index] != vfs_byte(index) {
            return failed("chunked read 131072 verified");
        }
    }
    println!("vfs ok: chunked read 131072 verified");
    if blob.close().is_err() {
        return failed("chunked read 131072 verified");
    }

    match vfs.stat(&blob_path) {
        Ok(entity) if entity.kind == EntityKind::File && entity.size == BLOB_BYTES as u64 => {}
        _ => return failed("stat blob.bin 131072"),
    }
    println!("vfs ok: stat blob.bin 131072");

    match vfs.list(dir) {
        Ok(names) if listed(&names, "blob.bin") && listed(&names, "notes.txt") => {
            println!("  list: {}", names.iter().fold(String::new(), |acc, x| acc + &x.to_string() + ", "));
        }
        _ => return failed("list got blob.bin notes.txt"),
    }
    println!("vfs ok: list got blob.bin notes.txt");

    if vfs.delete(&notes_path).is_err() {
        return failed("delete notes.txt");
    }
    println!("vfs ok: delete notes.txt");

    match vfs.delete(&notes_path) {
        Err(ClientError::Vfs(VfsError::NotFound)) => {}
        _ => return failed("delete twice denied"),
    }
    println!("vfs ok: delete twice denied");

    match vfs.stat(&notes_path) {
        Err(ClientError::Vfs(VfsError::NotFound)) => {}
        _ => return failed("stat after delete denied"),
    }
    println!("vfs ok: stat after delete denied");

    match vfs.list(dir) {
        Ok(names) if listed(&names, "blob.bin") && !listed(&names, "notes.txt") => {
            println!("  list: {}", names.iter().fold(String::new(), |acc, x| acc + &x.to_string() + ", "));
        }
        _ => return failed("list got blob.bin"),
    }
    println!("vfs ok: list got blob.bin");

    if vfs.delete(&blob_path).is_err() {
        return failed("delete blob.bin");
    }
    println!("vfs ok: delete blob.bin");

    match vfs.list(dir) {
        Ok(names) if !listed(&names, "notes.txt") && !listed(&names, "blob.bin") => {
            println!("  list: {}", names.iter().fold(String::new(), |acc, x| acc + &x.to_string() + ", "));
        }
        _ => return failed("list empty"),
    }
    println!("vfs ok: list empty");

    true
}

const SPEC: Spec = Spec {
    name: "vfs",
    summary: "the VFS client smoke test; writes its files under the given directory (default /)",
    usage: &["vfs", "vfs [dir]"],
    commands: &[],
    examples: &["vfs", "vfs /tmp"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let dir = arguments.get(1).copied().unwrap_or("/");
    println!("[ELF] VFS Client");
    let Ok(vfs) = Vfs::connect() else {
        println!("vfs error: connect");
        return;
    };
    let passed = run(&vfs, dir);
    vfs.disconnect();
    if passed {
        println!("vfs done");
    }
}
