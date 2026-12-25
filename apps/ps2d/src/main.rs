#![no_std]

extern crate alloc;

use input_protocol::wire;
use ps2d::decoder::Ps2Decoder;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Connection, EventSource, KernelTransport, Retry};
use usrlib::println;
use usrlib::syscall::Syscall;

const CONNECT_ATTEMPTS: u32 = 50;
const CONNECT_RETRY_DELAY_MS: u64 = 100;

const SPEC: Spec = Spec {
    name: "ps2d",
    summary: "the PS/2 keyboard driver, source input/ps2keyboard0; client: inputd; started by init, do not run by hand",
    usage: &["ps2d"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[PS2D] PS/2 keyboard driver");
    let mut decoder = Ps2Decoder::new();
    loop {
        match EventSource::bind(wire::SOURCE_NAME_PS2KEYBOARD) {
            Ok(source) => serve(&source, &mut decoder),
            Err(_) => Syscall::sleep(CONNECT_RETRY_DELAY_MS),
        }
    }
}

fn serve(source: &EventSource, decoder: &mut Ps2Decoder) {
    let mut inputd: Option<Connection> = None;
    loop {
        let Ok(frame) = source.receive() else {
            continue;
        };
        let Some(c) = decoder.feed(wire::scancode_of(&frame)) else {
            continue;
        };
        push_char(&mut inputd, c);
    }
}

fn push_char(inputd: &mut Option<Connection>, c: char) {
    if inputd.is_none() {
        *inputd = Connection::<KernelTransport>::connect_path_with(
            wire::SERVICE_NAME_INPUTD,
            Retry::Attempts(CONNECT_ATTEMPTS),
        )
        .ok();
    }
    let Some(connection) = inputd.as_ref() else {
        return;
    };
    if connection.notify(&wire::encode_push(c)).is_err() {
        *inputd = None;
    }
}
