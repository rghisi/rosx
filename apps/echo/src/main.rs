#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{bind_instance, ipc_send_value, receive_data};
use usrlib::println;
use usrlib::syscall::Syscall;

fn checksum(payload: &[u8]) -> u32 {
    payload
        .iter()
        .fold(0u32, |sum, byte| sum.wrapping_add(*byte as u32))
}

struct BulkEchoServer;

impl BulkEchoServer {
    fn run(&self) {
        if let Ok(binding) = bind_instance("bulk", "echo", Syscall::ipc_bind) {
            loop {
                if let Some(fh) = Syscall::ipc_accept_message(binding) {
                    if let Ok(received) = Syscall::wait_for_message(fh) {
                        self.echo(&received);
                    }
                }
            }
        }
    }

    fn echo(&self, received: &usrlib::ipc::ReceivedMessage) {
        if let Ok(payload) = receive_data(received) {
            println!("BULK Echo: {} {}", payload.len(), checksum(&payload));
            if let Some(connection) = received.connection() {
                let _ = ipc_send_value(connection, payload.len());
            }
        }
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
    println!("[IPC Server] BulkEcho");
    let server = BulkEchoServer;
    server.run();
}
