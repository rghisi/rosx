#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use ip_protocol::client::{Ip, IpEvent};
use ip_protocol::wire::parse_address;
use tcp_protocol::client::TcpStream;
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
        help::Command {
            name: "b1",
            usage: "ipcprobe b1 <ip> <port>",
            summary: "a write after a timed-out read must return, and the echo must arrive",
        },
        help::Command {
            name: "b1-2w",
            usage: "ipcprobe b1-2w <ip> <port>",
            summary: "an echo stored during a chunked write must survive the next chunk",
        },
        help::Command {
            name: "b1b",
            usage: "ipcprobe b1b <ip> <port>",
            summary: "data held after a timed-out read must survive a later write",
        },
        help::Command {
            name: "b1b-close",
            usage: "ipcprobe b1b-close <ip> <port>",
            summary: "close must drain the held data of the read it cancels",
        },
        help::Command {
            name: "b2",
            usage: "",
            summary: "read_char from a spawned task must get the key typed for it",
        },
        help::Command {
            name: "b2-bench",
            usage: "",
            summary: "time 1000 nowait key reads, one connection transaction per call",
        },
        help::Command {
            name: "b3",
            usage: "run as: ipcprobe b3 | cat",
            summary: "a spawned task's print must reach the pipe the main task opened",
        },
        help::Command {
            name: "b3-bench",
            usage: "run as: ipcprobe b3-bench | wc",
            summary: "time 500 piped line writes, one connection transaction per write",
        },
        help::Command {
            name: "b4",
            usage: "run as: ipcprobe b4 | ipcprobe b4-slow",
            summary: "two tasks writing one pipe must lose and split no line",
        },
        help::Command {
            name: "b4-slow",
            usage: "",
            summary: "the reader of b4: wait, drain, count whole lines",
        },
    ],
    examples: &["ipcprobe a2", "ipcprobe a3", "ipcprobe b1b 10.0.2.2 8024"],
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
        Some(&"b1") => match target(&arguments) {
            Some((address, port)) => b1(address, port),
            None => println!("{}", help::usage_error(&SPEC)),
        },
        Some(&"b1-2w") => match target(&arguments) {
            Some((address, port)) => b1_2w(address, port),
            None => println!("{}", help::usage_error(&SPEC)),
        },
        Some(&"b1b") => match target(&arguments) {
            Some((address, port)) => b1b(address, port),
            None => println!("{}", help::usage_error(&SPEC)),
        },
        Some(&"b1b-close") => match target(&arguments) {
            Some((address, port)) => b1b_close(address, port),
            None => println!("{}", help::usage_error(&SPEC)),
        },
        Some(&"b2") => b2(),
        Some(&"b2-bench") => b2_bench(),
        Some(&"b3") => b3(),
        Some(&"b3-bench") => b3_bench(),
        Some(&"b4") => b4(),
        Some(&"b4-slow") => b4_slow(),
        _ => println!("{}", help::usage_error(&SPEC)),
    }
}

fn target(arguments: &[&str]) -> Option<([u8; 4], u16)> {
    let address = parse_address(arguments.get(2)?)?;
    let port: u16 = arguments.get(3)?.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some((address, port))
}

fn a2() {
    let ip = match Ip::connect() {
        Ok(ip) => ip,
        Err(error) => {
            println!("IPCPROBE A2 connect failed: {:?}", error);
            return;
        }
    };
    let Ok(stream) = ip.subscribe(ip_protocol::wire::KIND_ALL) else {
        println!("IPCPROBE A2 subscribe failed");
        return;
    };
    if let Err(error) = stream.request_status() {
        println!("IPCPROBE A2 status request failed: {:?}", error);
        return;
    }
    let sent = stream.send_ip(A2_DESTINATION, 6, b"ipcprobe a2");
    let received = stream.receive();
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
    match stream.request_status().and_then(|()| stream.receive()) {
        Ok(_) => println!("IPCPROBE A2 status ok"),
        Err(error) => println!("IPCPROBE A2 status failed: {:?}", error),
    }
    println!("IPCPROBE A2 done");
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

    let mut connections: Vec<Option<Box<Vfs>>> = Vec::new();
    for index in 0..A3_CONNECTIONS {
        match Vfs::connect() {
            Ok(connection) => connections.push(Some(Box::new(connection))),
            Err(error) => {
                println!("IPCPROBE A3 connect {index} failed: {:?}", error);
                connections.push(None);
            }
        }
    }
    let mut opened: Vec<VfsFile<'_>> = Vec::new();
    let mut done = 0usize;
    for (index, slot) in connections.iter().enumerate() {
        let Some(boxed) = slot else { continue };
        let mut file = match boxed.open(A3_FILE, 0) {
            Ok(file) => file,
            Err(error) => {
                println!("IPCPROBE A3 open {index} failed: {:?}", error);
                continue;
            }
        };
        let mut buffer = vec![0u8; A3_SIZE];
        match file.read(&mut buffer) {
            Ok(count) if count == A3_SIZE => {
                done += 1;
                println!("IPCPROBE A3 read {index} ok {count}");
            }
            Ok(count) => println!("IPCPROBE A3 read {index} short {count}"),
            Err(error) => println!("IPCPROBE A3 read {index} failed: {:?}", error),
        }
        opened.push(file);
    }
    println!("IPCPROBE A3 done {}/{}", done, A3_CONNECTIONS);
    for file in opened {
        let _ = file.close();
    }
    drop(connections);
    match vfs.delete(A3_FILE) {
        Ok(()) => println!("IPCPROBE A3 deleted"),
        Err(error) => println!("IPCPROBE A3 delete failed: {:?}", error),
    }
}

const B1B_TIMEOUT_MS: u64 = 500;
const B1B_HOLD_MS: u64 = 4_000;

fn b1(address: [u8; 4], port: u16) {
    let mut stream = match TcpStream::connect(address, port) {
        Ok(stream) => stream,
        Err(error) => {
            println!("IPCPROBE B1 connect failed: {:?}", error);
            return;
        }
    };
    let mut buffer = [0u8; 64];
    match stream.read_timeout(&mut buffer, B1B_TIMEOUT_MS) {
        Ok(None) => println!("IPCPROBE B1 timeout"),
        Ok(Some(count)) => println!("IPCPROBE B1 early read {}", count),
        Err(error) => {
            println!("IPCPROBE B1 timeout read failed: {:?}", error);
            return;
        }
    }
    match stream.write(b"hi\n") {
        Ok(_) => println!("IPCPROBE B1 wrote"),
        Err(error) => {
            println!("IPCPROBE B1 write failed: {:?}", error);
            return;
        }
    }
    match stream.read(&mut buffer) {
        Ok(count) => {
            let text = core::str::from_utf8(&buffer[..count]).unwrap_or("?");
            println!("IPCPROBE B1 data {} {}", count, text.trim_end());
        }
        Err(error) => println!("IPCPROBE B1 read failed: {:?}", error),
    }
    let _ = stream.close();
    println!("IPCPROBE B1 done");
}

const B1_2W_ECHO_WAIT_MS: u64 = 500;
const B1_2W_LARGE_WRITE: usize = 5000;

fn b1_2w(address: [u8; 4], port: u16) {
    let mut stream = match TcpStream::connect(address, port) {
        Ok(stream) => stream,
        Err(error) => {
            println!("IPCPROBE B1-2W connect failed: {:?}", error);
            return;
        }
    };
    let mut buffer = [0u8; 64];
    match stream.read_timeout(&mut buffer, B1B_TIMEOUT_MS) {
        Ok(None) => println!("IPCPROBE B1-2W timeout"),
        Ok(Some(count)) => println!("IPCPROBE B1-2W early read {}", count),
        Err(error) => {
            println!("IPCPROBE B1-2W timeout read failed: {:?}", error);
            return;
        }
    }
    match stream.write(b"one\n") {
        Ok(_) => println!("IPCPROBE B1-2W wrote one"),
        Err(error) => {
            println!("IPCPROBE B1-2W first write failed: {:?}", error);
            return;
        }
    }
    if let Some(timer) = Syscall::timer_start(B1_2W_ECHO_WAIT_MS) {
        Syscall::wait_future(timer);
    }
    let large = vec![b'x'; B1_2W_LARGE_WRITE];
    match stream.write(&large) {
        Ok(count) if count == large.len() => println!("IPCPROBE B1-2W wrote large"),
        Ok(count) => {
            println!("IPCPROBE B1-2W large write short {}", count);
            return;
        }
        Err(error) => {
            println!("IPCPROBE B1-2W large write failed: {:?}", error);
            return;
        }
    }
    match stream.read_timeout(&mut buffer, B1B_TIMEOUT_MS) {
        Ok(Some(count)) => {
            let text = core::str::from_utf8(&buffer[..count]).unwrap_or("?");
            println!("IPCPROBE B1-2W data {} {}", count, text.trim_end());
        }
        Ok(None) => println!("IPCPROBE B1-2W echo lost"),
        Err(error) => println!("IPCPROBE B1-2W read failed: {:?}", error),
    }
    let _ = stream.close();
    println!("IPCPROBE B1-2W done");
}

fn b1b(address: [u8; 4], port: u16) {
    let mut stream = match TcpStream::connect(address, port) {
        Ok(stream) => stream,
        Err(error) => {
            println!("IPCPROBE B1B connect failed: {:?}", error);
            return;
        }
    };
    let mut buffer = [0u8; 64];
    match stream.read_timeout(&mut buffer, B1B_TIMEOUT_MS) {
        Ok(None) => println!("IPCPROBE B1B timeout"),
        Ok(Some(count)) => println!("IPCPROBE B1B early read {}", count),
        Err(error) => {
            println!("IPCPROBE B1B timeout read failed: {:?}", error);
            return;
        }
    }
    Syscall::sleep(B1B_HOLD_MS);
    match stream.write(b"late") {
        Ok(_) => println!("IPCPROBE B1B wrote"),
        Err(error) => {
            println!("IPCPROBE B1B write failed: {:?}", error);
            return;
        }
    }
    match stream.read(&mut buffer) {
        Ok(count) => {
            let text = core::str::from_utf8(&buffer[..count]).unwrap_or("?");
            println!("IPCPROBE B1B data {count} {text}");
        }
        Err(error) => println!("IPCPROBE B1B read failed: {:?}", error),
    }
    let _ = stream.close();
    println!("IPCPROBE B1B done");
}

fn b1b_close(address: [u8; 4], port: u16) {
    let mut stream = match TcpStream::connect(address, port) {
        Ok(stream) => stream,
        Err(error) => {
            println!("IPCPROBE B1B-CLOSE connect failed: {:?}", error);
            return;
        }
    };
    let mut buffer = [0u8; 64];
    match stream.read_timeout(&mut buffer, B1B_TIMEOUT_MS) {
        Ok(None) => println!("IPCPROBE B1B-CLOSE timeout"),
        Ok(Some(count)) => println!("IPCPROBE B1B-CLOSE early read {}", count),
        Err(error) => {
            println!("IPCPROBE B1B-CLOSE timeout read failed: {:?}", error);
            return;
        }
    }
    Syscall::sleep(B1B_HOLD_MS);
    match stream.close() {
        Ok(()) => println!("IPCPROBE B1B-CLOSE closed"),
        Err(error) => println!("IPCPROBE B1B-CLOSE close failed: {:?}", error),
    }
    println!("IPCPROBE B1B-CLOSE done");
}

fn b2() {
    let _ = Syscall::try_read_char();
    match Syscall::spawn(b2_worker as *const () as usize) {
        Some(handle) => {
            Syscall::wait_future(handle);
            println!("IPCPROBE B2 done");
        }
        None => println!("IPCPROBE B2 spawn failed"),
    }
}

fn b2_worker() {
    println!("IPCPROBE B2 waiting");
    let ch = Syscall::read_char();
    println!("IPCPROBE B2 char {:?}", ch);
}

const B2_BENCH_CALLS: usize = 1000;

fn b2_bench() {
    let start = Syscall::now();
    for _ in 0..B2_BENCH_CALLS {
        let _ = Syscall::try_read_char();
    }
    let elapsed = Syscall::now().saturating_sub(start);
    println!("IPCPROBE B2-BENCH {} calls {} ms", B2_BENCH_CALLS, elapsed);
}

fn b3() {
    println!("IPCPROBE B3 main");
    match Syscall::spawn(b3_worker as *const () as usize) {
        Some(handle) => {
            Syscall::wait_future(handle);
            println!("IPCPROBE B3 done");
        }
        None => println!("IPCPROBE B3 spawn failed"),
    }
}

fn b3_worker() {
    println!("IPCPROBE B3 worker");
}

const B3_BENCH_LINES: usize = 500;

fn b3_bench() {
    let start = Syscall::now();
    for index in 0..B3_BENCH_LINES {
        println!("IPCPROBE B3-BENCH line {index}");
    }
    let elapsed = Syscall::now().saturating_sub(start);
    usrlib::eprintln!(
        "IPCPROBE B3-BENCH {} lines {} ms",
        B3_BENCH_LINES, elapsed
    );
}

const B4_LINES: usize = 500;
const B4_READER_DELAY_MS: u64 = 500;
const B4_MAIN_PREFIX: &str = "IPCPROBE B4 main line ";
const B4_WORKER_PREFIX: &str = "IPCPROBE B4 work line ";

fn b4() {
    let Some(worker) = Syscall::spawn(b4_worker as *const () as usize) else {
        println!("IPCPROBE B4 spawn failed");
        return;
    };
    for index in 0..B4_LINES {
        println!("{B4_MAIN_PREFIX}{index}");
    }
    Syscall::wait_future(worker);
}

fn b4_worker() {
    for index in 0..B4_LINES {
        println!("{B4_WORKER_PREFIX}{index}");
    }
}

fn b4_slow() {
    if let Some(timer) = Syscall::timer_start(B4_READER_DELAY_MS) {
        Syscall::wait_future(timer);
    }
    let mut chunk = [0u8; 4096];
    let mut all = alloc::vec::Vec::new();
    loop {
        match usrlib::stdio::read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => all.extend_from_slice(&chunk[..count]),
            Err(error) => {
                println!("IPCPROBE B4 read failed: {:?}", error);
                return;
            }
        }
    }
    let whole = |prefix: &str| {
        all.split(|byte| *byte == b'\n')
            .filter_map(|line| core::str::from_utf8(line).ok())
            .filter_map(|line| line.strip_prefix(prefix))
            .filter(|rest| rest.parse::<usize>().is_ok())
            .count()
    };
    println!(
        "IPCPROBE B4 main {} worker {} bytes {}",
        whole(B4_MAIN_PREFIX),
        whole(B4_WORKER_PREFIX),
        all.len()
    );
}
