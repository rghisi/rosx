#![no_std]

extern crate alloc;

use usrlib::{println};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::bind_instance;
use usrlib::ipc::ipc_send_value;
use usrlib::syscall::Syscall;

struct RandomGeneratorServer {
    state: u32,
}

impl RandomGeneratorServer {
    fn new(seed: u32) -> Self {
        RandomGeneratorServer { state: seed }
    }

    fn run(&mut self) {
        if let Ok(binding) = bind_instance("random", "random", Syscall::ipc_bind) {
            loop {
                if let Some(fh) = Syscall::ipc_accept_message(binding) {
                    if let Ok(received) = Syscall::wait_for_message(fh) {
                        let value = self.next() as usize;
                        if let Some(connection) = received.connection() {
                            let _ = ipc_send_value(connection, value);
                        }
                    }
                }
            }
        }
    }

    fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_mul(1103515245).wrapping_add(12345);
        self.state
    }
}

const SPEC: Spec = Spec {
    name: "randomd",
    summary: "the random number service, service random/random0; clients: ping burst and threads; started by init, do not run by hand",
    usage: &["randomd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[IPC Server] Random");
    let mut server = RandomGeneratorServer::new(0xFACADA);
    server.run();
}
