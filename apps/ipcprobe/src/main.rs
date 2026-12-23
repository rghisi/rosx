#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::{Vfs, VfsFile, MODE_CREATE, MODE_WRITE};

const A3_FILE: &str = "/a3probe.bin";
const A3_SIZE: usize = 64 * 1024;
const A3_CONNECTIONS: usize = 5;

const SPEC: Spec = Spec {
    name: "ipcprobe",
    summary: "probe the IPC lifetime and routing bugs, one case per bug",
    usage: &["ipcprobe <case>"],
    commands: &[help::Command {
        name: "a3",
        usage: "",
        summary: "five idle connections each hold one 64 KiB read reply",
    }],
    examples: &["ipcprobe a3"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    match arguments.get(1) {
        Some(&"a3") => a3(),
        _ => println!("{}", help::usage_error(&SPEC)),
    }
}

fn a3() {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("IPCPROBE A3 connect failed: {:?}", error);
            return;
        }
    };
    let _ = vfs.delete(A3_FILE);
    let payload: Vec<u8> = (0..A3_SIZE).map(|index| (index % 251) as u8).collect();
    let mut file = match vfs.open(A3_FILE, MODE_CREATE | MODE_WRITE) {
        Ok(file) => file,
        Err(error) => {
            println!("IPCPROBE A3 create failed: {:?}", error);
            return;
        }
    };
    if let Err(error) = file.write(&payload) {
        println!("IPCPROBE A3 write failed: {:?}", error);
        return;
    }
    if let Err(error) = file.close() {
        println!("IPCPROBE A3 close failed: {:?}", error);
        return;
    }

    let mut opened: Vec<(Vfs, VfsFile)> = Vec::new();
    let mut done = 0usize;
    for index in 0..A3_CONNECTIONS {
        let connection = match Vfs::connect() {
            Ok(connection) => connection,
            Err(error) => {
                println!("IPCPROBE A3 connect {} failed: {:?}", index, error);
                continue;
            }
        };
        let mut file = match connection.open(A3_FILE, 0) {
            Ok(file) => file,
            Err(error) => {
                println!("IPCPROBE A3 open {} failed: {:?}", index, error);
                continue;
            }
        };
        let mut buffer = vec![0u8; A3_SIZE];
        match file.read(&mut buffer) {
            Ok(count) if count == A3_SIZE => {
                done += 1;
                println!("IPCPROBE A3 read {} ok {}", index, count);
            }
            Ok(count) => println!("IPCPROBE A3 read {} short {}", index, count),
            Err(error) => println!("IPCPROBE A3 read {} failed: {:?}", index, error),
        }
        opened.push((connection, file));
    }
    println!("IPCPROBE A3 done {}/{}", done, A3_CONNECTIONS);
    for (connection, file) in opened {
        let _ = file.close();
        connection.disconnect();
    }
    match vfs.delete(A3_FILE) {
        Ok(()) => println!("IPCPROBE A3 deleted"),
        Err(error) => println!("IPCPROBE A3 delete failed: {:?}", error),
    }
}
