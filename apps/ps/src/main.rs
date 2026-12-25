#![no_std]

extern crate alloc;

use system::ipc::decode_data_token;
use system::kstats::{
    KSTATSD_SERVICE_NAME, PROCESS_STATE_BLOCKED, PROCESS_STATE_CREATED, PROCESS_STATE_READY,
    PROCESS_STATE_RUNNING, decode_process_entry, decode_process_table_count,
    encode_process_table_request,
};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Connection, KernelTransport, Retry, read_data};
use usrlib::println;

const CONNECT_ATTEMPTS: u32 = 20;

fn state_name(state: u8) -> &'static str {
    match state {
        PROCESS_STATE_RUNNING => "running",
        PROCESS_STATE_READY => "ready",
        PROCESS_STATE_BLOCKED => "blocked",
        PROCESS_STATE_CREATED => "created",
        _ => "unknown",
    }
}

fn in_kib(bytes: u64) -> u64 {
    bytes / 1024
}

fn report(blob: &[u8]) {
    let Some(count) = decode_process_table_count(blob) else {
        println!("KSTATSD process table unreadable");
        return;
    };
    println!("{:>4}  {:<7} {:>7} {:>9}  NAME", "PID", "STATE", "THREADS", "MEM(KiB)");
    let mut processes = 0usize;
    let mut total_kib = 0u64;
    for index in 0..count {
        let Some(entry) = decode_process_entry(blob, index) else {
            continue;
        };
        processes += 1;
        total_kib += in_kib(entry.mem_bytes);
        let name = core::str::from_utf8(entry.name).unwrap_or("<invalid>");
        println!(
            "{:>4}  {:<7} {:>7} {:>9}  {}",
            entry.pid,
            state_name(entry.state),
            entry.thread_count,
            in_kib(entry.mem_bytes),
            name
        );
    }
    println!("{} processes, {} KiB accounted", processes, total_kib);
}

const SPEC: Spec = Spec {
    name: "ps",
    summary: "the process table from kstatsd; takes no arguments",
    usage: &["ps"],
    commands: &[],
    examples: &["ps"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let Ok(connection) = Connection::<KernelTransport>::connect_path_with(
        KSTATSD_SERVICE_NAME,
        Retry::Attempts(CONNECT_ATTEMPTS),
    ) else {
        println!("KSTATSD unavailable");
        return;
    };
    match connection.call(&encode_process_table_request()) {
        Ok(reply) => match read_data(decode_data_token(reply.data())) {
            Ok(blob) => report(&blob),
            Err(_) => println!("KSTATSD process table request failed"),
        },
        Err(_) => println!("KSTATSD process table request failed"),
    }
}
