#![no_std]

extern crate alloc;

use alloc::format;
use alloc::vec::Vec;
use system::ipc::{MESSAGE_PAYLOAD_BYTES, decode_data_token};
use usrlib::handle::{UserConnectionHandle, UserDataHandle};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Connection, KernelTransport, Retry, ipc_connect_class, read_data};
use usrlib::println;
use usrlib::syscall::Syscall;

const MAX_DATA_BYTES: usize = 64 * 1024;
const PING_SIZES: [usize; 3] = [64, 4096, MAX_DATA_BYTES];
const BURST_SIZE: usize = 64;
const BURST_ROUNDS: usize = 8;
const BURST_DRAIN_MS: u64 = 400;

const SPEC: Spec = Spec {
    name: "ping",
    summary: "measure IPC round trips through the ping service",
    usage: &["ping", "ping burst"],
    commands: &[],
    examples: &["ping", "ping burst"],
};

fn checksum(payload: &[u8]) -> u32 {
    payload
        .iter()
        .fold(0u32, |sum, byte| sum.wrapping_add(*byte as u32))
}

fn ping_byte(index: usize) -> u8 {
    (index as u32).wrapping_mul(31).wrapping_add(17) as u8
}

fn data_token(handle: &UserDataHandle) -> u32 {
    u32::from_str_radix(&format!("{}", handle), 16).expect("canonical data token")
}

fn verdict_word(ok: bool) -> &'static str {
    if ok { "ok" } else { "fail" }
}

fn connect_to_pong() -> UserConnectionHandle {
    loop {
        if let Ok(connection) = ipc_connect_class("ping") {
            return connection;
        }
        Syscall::sleep(100);
    }
}

fn connect_to_random() -> UserConnectionHandle {
    loop {
        if let Ok(connection) = ipc_connect_class("random") {
            return connection;
        }
        Syscall::sleep(100);
    }
}

fn parse_pong(data: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<(&str, usize, u32)> {
    let text = core::str::from_utf8(&data[4..])
        .ok()?
        .trim_end_matches('\0');
    let mut fields = text.split(':');
    if fields.next()? != "PONG" {
        return None;
    }
    let matched = fields.next()?;
    let size = fields.next()?.parse::<usize>().ok()?;
    let announced_checksum = u32::from_str_radix(fields.next()?, 16).ok()?;
    Some((matched, size, announced_checksum))
}

fn ping_round(connection: &Connection, size: usize) {
    let payload: Vec<u8> = (0..size).map(ping_byte).collect();
    let object = match connection.attach(&payload) {
        Ok(object) => object,
        Err(_) => {
            println!("ping sent: {size} fail received: 0 fail");
            return;
        }
    };
    let mut frame = [0u8; MESSAGE_PAYLOAD_BYTES];
    frame[..4].copy_from_slice(&object.token().to_ne_bytes());
    let text = format!("PING:{size}:{:08x}", checksum(&payload));
    frame[4..4 + text.len()].copy_from_slice(text.as_bytes());
    let reply = match connection.call(&frame) {
        Ok(reply) => reply,
        Err(_) => {
            println!("ping sent: {size} fail received: 0 fail");
            return;
        }
    };
    let pong_bytes = match read_data(decode_data_token(reply.data())) {
        Ok(bytes) => bytes,
        Err(_) => {
            println!("ping sent: {size} fail received: 0 fail");
            return;
        }
    };
    let parsed = parse_pong(reply.data());
    let sent_ok = matches!(parsed, Some(("ok", _, _)));
    let received_ok =
        parsed.is_some_and(|(_word, _size, announced)| checksum(&pong_bytes) == announced);
    println!(
        "ping sent: {} {} received: {} {}",
        size,
        verdict_word(sent_ok),
        pong_bytes.len(),
        verdict_word(received_ok)
    );
}

fn burst_dispatch(connection: UserConnectionHandle) -> Option<UserDataHandle> {
    let payload: Vec<u8> = (0..BURST_SIZE).map(ping_byte).collect();
    let Ok(ping_handle) = Syscall::ipc_data_write(connection, &payload) else {
        println!("burst fail write");
        return None;
    };
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[..4].copy_from_slice(&data_token(&ping_handle).to_ne_bytes());
    let text = format!("PING:{BURST_SIZE}:{:08x}", checksum(&payload));
    data[4..4 + text.len()].copy_from_slice(text.as_bytes());
    if Syscall::ipc_send(connection, &data).is_err() {
        println!("burst fail send");
        return None;
    }
    Some(ping_handle)
}

fn ping_burst(ping_connection: UserConnectionHandle, random_connection: UserConnectionHandle) {
    let mut held: Vec<UserDataHandle> = Vec::new();
    println!("WAKE BURST BEGIN");
    for _ in 0..BURST_ROUNDS {
        let Some(pong_data) = burst_dispatch(ping_connection) else { return };
        held.push(pong_data);
        let Some(random_data) = burst_dispatch(random_connection) else { return };
        held.push(random_data);
    }
    println!("WAKE BURST SENT");
    Syscall::sleep(BURST_DRAIN_MS);
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    if arguments.iter().skip(1).any(|argument| *argument == "burst") {
        let connection = connect_to_pong();
        let random_connection = connect_to_random();
        ping_burst(connection, random_connection);
        Syscall::ipc_disconnect(random_connection);
        Syscall::ipc_disconnect(connection);
    } else {
        let Ok(connection) =
            Connection::<KernelTransport>::connect_with("ping", Retry::Forever)
        else {
            return;
        };
        for size in PING_SIZES {
            ping_round(&connection, size);
        }
    }
}
