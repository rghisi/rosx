#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use ip_protocol::client::{Ip, IpEvent};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use usrlib::syscall::Syscall;
use vfs_protocol::client::{Vfs, VfsFile, MODE_CREATE, MODE_WRITE};

const A2_DESTINATION: [u8; 4] = [10, 0, 2, 2];
const A3_FILE: &str = "/a3probe.bin";
const A3_SIZE: usize = 64 * 1024;
const A3_CONNECTIONS: usize = 5;

const SPEC: Spec = Spec {
    name: "ipcprobe",
    summary: "probe the IPC lifetime and routing bugs, one case per bug",
    usage: &["ipcprobe <case>"],
    commands: &[
        help::Command {
            name: "a2",
            usage: "",
            summary: "a queued status reply must not free the send payload before ipd reads it",
        },
        help::Command {
            name: "a3",
            usage: "",
            summary: "five idle connections each hold one 64 KiB read reply",
        },
    ],
    examples: &["ipcprobe a2", "ipcprobe a3"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    match arguments.get(1) {
        Some(&"a2") => a2(),
        Some(&"a3") => a3(),
        _ => println!("{}", help::usage_error(&SPEC)),
    }
}

fn a2() {
    let mut ip = match Ip::connect() {
        Ok(ip) => ip,
        Err(error) => {
            println!("IPCPROBE A2 connect failed: {:?}", error);
            return;
        }
    };
    if let Err(error) = ip.request_status() {
        println!("IPCPROBE A2 status request failed: {:?}", error);
        return;
    }
    let sent = ip.send_ip(A2_DESTINATION, 6, b"ipcprobe a2");
    let received = ip.receive();
    match sent {
        Ok(()) => println!("IPCPROBE A2 sent"),
        Err(error) => println!("IPCPROBE A2 send failed: {:?}", error),
    }
    match received {
        Ok(IpEvent::Status(_)) => println!("IPCPROBE A2 received status"),
        Ok(event) => println!("IPCPROBE A2 received other event: {:?}", event),
        Err(error) => println!("IPCPROBE A2 receive failed: {:?}", error),
    }
    Syscall::sleep(200);
    match ip.status() {
        Ok(_) => println!("IPCPROBE A2 status ok"),
        Err(error) => println!("IPCPROBE A2 status failed: {:?}", error),
    }
    println!("IPCPROBE A2 done");
    ip.disconnect();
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
