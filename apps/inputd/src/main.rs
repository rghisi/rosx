#![no_std]

extern crate alloc;

use input_protocol::wire;
use inputd::mux::{InputMux, MuxAction};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Peer, Service};
use usrlib::println;
use usrlib::syscall::Syscall;

const BIND_RETRY_DELAY_MS: u64 = 100;

const SPEC: Spec = Spec {
    name: "inputd",
    summary: "the input multiplexer, service input/inputd0; started by init, do not run by hand",
    usage: &["inputd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[INPUTD] Input multiplexer");
    loop {
        match Service::bind(wire::SERVICE_NAME, "inputd") {
            Ok(service) => serve(&service),
            Err(_) => Syscall::sleep(BIND_RETRY_DELAY_MS),
        }
    }
}

fn serve(service: &Service) {
    let mut mux: InputMux<Peer> = InputMux::new();
    service.serve(|request| serve_one(&mut mux, request));
}

fn serve_one(mux: &mut InputMux<Peer>, request: usrlib::ipc::Request<'_>) {
    let peer = request.peer();
    let action = match wire::frame_tag(request.data()) {
        wire::TAG_READ => mux.handle_read(peer),
        wire::TAG_READ_NOWAIT => mux.handle_read_nowait(peer),
        wire::TAG_WATCH => {
            mux.handle_watch(peer);
            None
        }
        wire::TAG_UNWATCH => Some(mux.handle_unwatch(peer)),
        wire::TAG_PUSH => match wire::frame_char(request.data()) {
            Some(c) => mux.handle_push(c),
            None => None,
        },
        _ => None,
    };
    if let Some(MuxAction::Reply(reader, frame)) = action {
        if reader.send(&frame).is_err() {
            mux.forget(reader);
        }
    }
}
