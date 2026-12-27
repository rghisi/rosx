#![no_std]

extern crate alloc;

use input_protocol::wire;
use sio1d::sio::{DATA, SR_RXRDY, STAT, SioInput};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::io::IoWindow;
use usrlib::ipc::{Connection, EventSource, KernelTransport, Retry};
use usrlib::println;
use usrlib::syscall::Syscall;

const SIO1_IO: usize = 0x1f80_1050;
const SIO1_LEN: usize = 0x10;
const SOURCE_NAME_SIO: &str = "sio/sio1d0";
const CONNECT_ATTEMPTS: u32 = 50;
const CONNECT_RETRY_DELAY_MS: u64 = 100;
const IDLE_DELAY_MS: u64 = 10;
const ESCAPE_TIMEOUT_MS: u64 = 50;

const SPEC: Spec = Spec {
    name: "sio1d",
    summary: "the SIO1 input driver, source sio/sio1d0; client: inputd; started by init, do not run by hand",
    usage: &["sio1d"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[SIO1D] SIO1 input driver");
    let _probe = bind_probe();
    match IoWindow::acquire_memory(SIO1_IO, SIO1_LEN) {
        Ok(window) => serve(&window),
        Err(error) => println!("[SIO1D] sio1 window refused ({error}); no input"),
    }
}

fn bind_probe() -> EventSource {
    loop {
        match EventSource::<KernelTransport>::bind(SOURCE_NAME_SIO) {
            Ok(source) => return source,
            Err(_) => Syscall::sleep(CONNECT_RETRY_DELAY_MS),
        }
    }
}

fn serve(window: &IoWindow) {
    let mut input = SioInput::new();
    let mut inputd: Option<Connection> = None;
    loop {
        drain(window, &mut input, &mut inputd);
        if !input.pending_escape() {
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        }
        wait_escape_window(window, &mut input, &mut inputd);
        if let Some(c) = input.resolve_escape() {
            push_char(&mut inputd, c);
        }
    }
}

fn wait_escape_window(window: &IoWindow, input: &mut SioInput, inputd: &mut Option<Connection>) {
    let deadline = Syscall::now().saturating_add(ESCAPE_TIMEOUT_MS);
    while input.pending_escape() {
        let remaining = deadline.saturating_sub(Syscall::now());
        if remaining == 0 {
            return;
        }
        Syscall::sleep(remaining.min(IDLE_DELAY_MS));
        drain(window, input, inputd);
    }
}

fn drain(window: &IoWindow, input: &mut SioInput, inputd: &mut Option<Connection>) {
    loop {
        let Ok(status) = window.read8(STAT) else {
            return;
        };
        if status & SR_RXRDY == 0 {
            return;
        }
        let Ok(byte) = window.read8(DATA) else {
            return;
        };
        if let Some(c) = input.push(byte) {
            push_char(inputd, c);
        }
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
