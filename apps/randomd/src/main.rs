#![no_std]

extern crate alloc;

use system::ipc::MESSAGE_PAYLOAD_BYTES;
use usrlib::{println};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Request, Service};

struct RandomGeneratorServer {
    state: u32,
}

impl RandomGeneratorServer {
    fn new(seed: u32) -> Self {
        RandomGeneratorServer { state: seed }
    }

    fn run(&mut self) {
        if let Ok(service) = Service::bind("random", "random") {
            println!("[IPC Server] Random");
            service.serve(|request| self.handle(request));
        }
    }

    fn handle(&mut self, request: Request<'_>) {
        let value = self.next() as usize;
        let mut frame = [0u8; MESSAGE_PAYLOAD_BYTES];
        frame[..core::mem::size_of::<usize>()].copy_from_slice(&value.to_ne_bytes());
        let _ = request.reply(&frame);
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
    let mut server = RandomGeneratorServer::new(0xFACADA);
    server.run();
}
