#![no_std]

extern crate alloc;

use system::kstats::{
    KSTATSD_SERVICE_NAME, MemorySnapshot, decode_memory_snapshot, encode_memory_request,
};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Connection, KernelTransport, Retry};
use usrlib::println;

const CONNECT_ATTEMPTS: u32 = 20;

fn in_kib(bytes: u64) -> u64 {
    bytes / 1024
}

fn used_bytes(snapshot: &MemorySnapshot) -> u64 {
    snapshot.total_bytes.saturating_sub(snapshot.free_bytes)
}

fn used_percentage(snapshot: &MemorySnapshot) -> u64 {
    if snapshot.total_bytes == 0 {
        0
    } else {
        used_bytes(snapshot) * 100 / snapshot.total_bytes
    }
}

fn report(snapshot: &MemorySnapshot) {
    println!("KSTATSD memory snapshot");
    println!(
        "  used:     {} KiB ({}%)",
        in_kib(used_bytes(snapshot)),
        used_percentage(snapshot)
    );
    println!("  free:     {} KiB", in_kib(snapshot.free_bytes));
    println!("  total:    {} KiB", in_kib(snapshot.total_bytes));
    println!(
        "  largest free block: {} KiB",
        in_kib(snapshot.largest_free_block)
    );
    println!("  free blocks: {}", snapshot.free_block_count);
    println!("  uptime: {} s", snapshot.uptime_ms / 1000);
}

const SPEC: Spec = Spec {
    name: "mem",
    summary: "the memory snapshot from kstatsd; takes no arguments",
    usage: &["mem"],
    commands: &[],
    examples: &["mem"],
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
    match connection.call(&encode_memory_request()) {
        Ok(reply) => match decode_memory_snapshot(reply.data()) {
            Some(snapshot) => report(&snapshot),
            None => println!("KSTATSD request failed"),
        },
        Err(_) => println!("KSTATSD request failed"),
    }
}
