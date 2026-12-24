#![no_std]

extern crate alloc;

use input_protocol::wire;
use riscv_generic::virt::{UART0, UART0_IRQ, UART0_LEN};
use uartd::uart::{UartInput, IER, IER_RX_ENABLED, LSR, LSR_DATA_READY, RBR};
use usrlib::handle::{UserBindingHandle, UserFutureHandle};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::io::IoWindow;
use usrlib::ipc::{Connection, EventSource, KernelTransport, Retry, Selector};
use usrlib::println;
use usrlib::syscall::Syscall;

const CONNECT_ATTEMPTS: u32 = 50;
const CONNECT_RETRY_DELAY_MS: u64 = 100;
const IDLE_DELAY_MS: u64 = 10;
pub const ESCAPE_TIMEOUT_MS: u64 = 50;
const IRQ_EVENT_TAG: u32 = 1;
const ESCAPE_TIMER_TAG: u32 = 2;

const SPEC: Spec = Spec {
    name: "uartd",
    summary: "the UART input driver, source uart/uartd0; client: inputd; started by init, do not run by hand",
    usage: &["uartd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[UARTD] UART input driver");
    let _probe = bind_probe();
    let events = bind_event_source(UART0_IRQ);
    match IoWindow::acquire_memory(UART0, UART0_LEN) {
        Ok(window) => {
            if let Err(error) = window.write8(IER, IER_RX_ENABLED) {
                println!("[UARTD] receive interrupt refused ({error})");
            }
            serve(events.as_ref(), &window);
        }
        Err(error) => println!("[UARTD] uart window refused ({error}); no input"),
    }
    loop {
        Syscall::sleep(IDLE_DELAY_MS);
    }
}

fn bind_probe() -> UserBindingHandle {
    loop {
        match Syscall::ipc_bind(wire::SOURCE_NAME_UART) {
            Ok(binding) => return binding,
            Err(_) => Syscall::sleep(CONNECT_RETRY_DELAY_MS),
        }
    }
}

fn bind_event_source(irq: u32) -> Option<EventSource> {
    if !system::irq::is_subscribable(irq) {
        println!("[UARTD] irq {irq} is not subscribable");
        return None;
    }
    let name = system::irq::SOURCE_NAMES[irq as usize];
    let source = EventSource::<KernelTransport>::bind(name).ok()?;
    match Syscall::irq_subscribe(irq) {
        Ok(()) => {
            println!("[UARTD] irq {irq} events bound to {name}");
            Some(source)
        }
        Err(error) => {
            println!("[UARTD] irq {irq} subscribe refused ({error})");
            None
        }
    }
}

fn serve(events: Option<&EventSource>, window: &IoWindow) {
    let mut input = UartInput::new();
    let mut inputd: Option<Connection> = None;
    let mut escape_timer: Option<UserFutureHandle> = None;
    loop {
        let Ok(mut selector) = Selector::new() else {
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        };
        let mut armed = false;
        if let Some(source) = events {
            armed |= selector.add_receive(source, IRQ_EVENT_TAG).is_ok();
        }
        if let Some(timer) = escape_timer {
            armed |= selector.add_future(timer, ESCAPE_TIMER_TAG).is_ok();
        }
        if !armed {
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        }
        match selector.wait() {
            Ok(IRQ_EVENT_TAG) => {
                if let Some(timer) = escape_timer.take() {
                    let _ = Syscall::future_cancel(timer);
                }
                if let Some(source) = events {
                    match source.receive() {
                        Ok(frame) => {
                            if system::irq::event_of(&frame) != Some(UART0_IRQ) {
                                println!(
                                    "[UARTD] event did not decode to irq {UART0_IRQ}; draining and clearing anyway"
                                );
                            }
                        }
                        Err(error) => {
                            println!("[UARTD] event message refused ({error}); draining and clearing anyway");
                        }
                    }
                }
                drain(window, &mut input, &mut inputd);
                if let Err(error) = Syscall::irq_clear(UART0_IRQ) {
                    println!("[UARTD] irq clear refused ({error})");
                }
                if input.pending_escape() {
                    escape_timer = Syscall::timer_start(ESCAPE_TIMEOUT_MS);
                }
            }
            Ok(ESCAPE_TIMER_TAG) => {
                escape_timer = None;
                if let Some(c) = input.resolve_escape() {
                    push_char(&mut inputd, c);
                }
            }
            _ => Syscall::sleep(IDLE_DELAY_MS),
        }
    }
}

fn drain(window: &IoWindow, input: &mut UartInput, inputd: &mut Option<Connection>) {
    loop {
        let Ok(status) = window.read8(LSR) else {
            return;
        };
        if status & LSR_DATA_READY == 0 {
            return;
        }
        let Ok(byte) = window.read8(RBR) else {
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
