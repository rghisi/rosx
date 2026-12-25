#![no_std]

extern crate alloc;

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

struct BulkEchoServer;

impl BulkEchoServer {
    fn run(&self) {
        if let Ok(service) = Service::bind("bulk", "echo") {
            println!("[IPC Server] BulkEcho");
            service.serve(|request| self.handle(request));
        }
    }

    fn handle(&self, request: Request<'_>) {
        let Ok(payload) = read_data(decode_data_token(request.data())) else {
            return;
        };
        println!("BULK Echo: {} {}", payload.len(), checksum(&payload));
        let mut frame = [0u8; MESSAGE_PAYLOAD_BYTES];
        frame[..core::mem::size_of::<usize>()]
            .copy_from_slice(&payload.len().to_ne_bytes());
        let _ = request.reply(&frame);
    }
}

const SPEC: Spec = Spec {
    name: "echo",
    summary: "the bulk echo service, service bulk/echo0; client: bulk; started by init, do not run by hand",
    usage: &["echo"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let server = BulkEchoServer;
    server.run();
}
