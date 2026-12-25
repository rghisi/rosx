#![no_std]

extern crate alloc;

use alloc::format;
use alloc::vec::Vec;
use system::ipc::{MESSAGE_PAYLOAD_BYTES, decode_data_token};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Request, Service, read_data};
use usrlib::println;

fn checksum(payload: &[u8]) -> u32 {
    payload
        .iter()
        .fold(0u32, |sum, byte| sum.wrapping_add(*byte as u32))
}

fn pong_byte(index: usize) -> u8 {
    (index as u32).wrapping_mul(37).wrapping_add(23) as u8
}

fn announced_checksum(data: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<u32> {
    let text = core::str::from_utf8(&data[4..])
        .ok()?
        .trim_end_matches('\0');
    let mut fields = text.split(':');
    fields.next()?;
    fields.next()?;
    u32::from_str_radix(fields.next()?, 16).ok()
}

struct PingServer;

impl PingServer {
    fn new() -> Self {
        Self {}
    }

    fn run(&self) {
        if let Ok(service) = Service::bind("ping", "pong") {
            println!("[IPC Server] Ping");
            service.serve(|request| self.handle(&service, request));
        }
    }

    fn handle(&self, service: &Service, request: Request<'_>) {
        let Ok(ping_payload) = read_data(decode_data_token(request.data())) else {
            return;
        };
        let matched = announced_checksum(request.data()) == Some(checksum(&ping_payload));
        let pong_payload: Vec<u8> = (0..ping_payload.len()).map(pong_byte).collect();
        let verdict_word = if matched { "ok" } else { "fail" };
        let Ok(object) = service.attach(request.peer(), &pong_payload) else {
            return;
        };
        let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
        data[..4].copy_from_slice(&object.token().to_ne_bytes());
        let text = format!(
            "PONG:{}:{}:{:08x}",
            verdict_word,
            pong_payload.len(),
            checksum(&pong_payload)
        );
        data[4..4 + text.len()].copy_from_slice(text.as_bytes());
        println!("PONG {} matched {}", pong_payload.len(), verdict_word);
        let _ = request.reply_holding(&data, object);
    }
}

const SPEC: Spec = Spec {
    name: "pong",
    summary: "the ping responder, service ping/pong0; client: ping; started by init, do not run by hand",
    usage: &["pong"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let server = PingServer::new();
    server.run();
}
