#![no_std]

extern crate alloc;

use input_protocol::wire;
use riscv_generic::virt::{UART0, UART0_IRQ, UART0_LEN};
use uartd::uart::{UartInput, IER, IER_RX_ENABLED, LSR, LSR_DATA_READY, RBR};
use usrlib::handle::{UserBindingHandle, UserConnectionHandle, UserFutureHandle};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::mmio::MmioWindow;
use usrlib::println;
use usrlib::syscall::Syscall;

const CONNECT_ATTEMPTS: usize = 50;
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
    match MmioWindow::acquire(UART0, UART0_LEN) {
        Ok(window) => {
            if let Err(error) = window.write8(IER, IER_RX_ENABLED) {
                println!("[UARTD] receive interrupt refused ({error})");
            }
            serve(events, &window);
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

fn bind_event_source(irq: u32) -> Option<UserBindingHandle> {
    if !system::irq::is_subscribable(irq) {
        println!("[UARTD] irq {irq} is not subscribable");
        return None;
    }
    let name = system::irq::SOURCE_NAMES[irq as usize];
    let binding = Syscall::ipc_bind(name).ok()?;
    match Syscall::irq_subscribe(irq) {
        Ok(()) => {
            println!("[UARTD] irq {irq} events bound to {name}");
            Some(binding)
        }
        Err(error) => {
            println!("[UARTD] irq {irq} subscribe refused ({error})");
            None
        }
    }
}

fn serve(events: Option<UserBindingHandle>, window: &MmioWindow) {
    let mut input = UartInput::new();
    let mut inputd: Option<UserConnectionHandle> = None;
    let mut event_future: Option<UserFutureHandle> = None;
    let mut escape_timer: Option<UserFutureHandle> = None;
    loop {
        if event_future.is_none() {
            event_future = events.and_then(Syscall::ipc_accept_message);
        }
        let Ok(set) = Syscall::waitset_create() else {
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        };
        let mut armed = false;
        if let Some(future) = event_future {
            armed = Syscall::waitset_attach(set, future, IRQ_EVENT_TAG).is_ok();
        }
        if let Some(timer) = escape_timer {
            armed |= Syscall::waitset_attach(set, timer, ESCAPE_TIMER_TAG).is_ok();
        }
        if !armed {
            Syscall::waitset_drop(set);
            Syscall::sleep(IDLE_DELAY_MS);
            continue;
        }
        match Syscall::waitset_wait(set) {
            Ok((child, IRQ_EVENT_TAG)) => {
                event_future = None;
                if let Some(timer) = escape_timer.take() {
                    let _ = Syscall::future_cancel(timer);
                }
                match Syscall::wait_for_message(child) {
                    Ok(received) => {
                        if system::irq::event_of(received.data()) != Some(UART0_IRQ) {
                            println!(
                                "[UARTD] event did not decode to irq {UART0_IRQ}; draining and clearing anyway"
                            );
                        }
                    }
                    Err(error) => {
                        println!("[UARTD] event message refused ({error}); draining and clearing anyway");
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
            Ok((_, ESCAPE_TIMER_TAG)) => {
                escape_timer = None;
                if let Some(c) = input.resolve_escape() {
                    push_char(&mut inputd, c);
                }
            }
            _ => Syscall::sleep(IDLE_DELAY_MS),
        }
        Syscall::waitset_drop(set);
    }
}

fn drain(window: &MmioWindow, input: &mut UartInput, inputd: &mut Option<UserConnectionHandle>) {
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

fn push_char(inputd: &mut Option<UserConnectionHandle>, c: char) {
    if inputd.is_none() {
        *inputd = connect_to_inputd();
    }
    let Some(connection) = *inputd else {
        return;
    };
    if Syscall::ipc_send(connection, &wire::encode_push(c)).is_err() {
        *inputd = None;
    }
}

fn connect_to_inputd() -> Option<UserConnectionHandle> {
    for _ in 0..CONNECT_ATTEMPTS {
        if let Ok(connection) = Syscall::ipc_connect(wire::SERVICE_NAME_INPUTD) {
            return Some(connection);
        }
        Syscall::sleep(CONNECT_RETRY_DELAY_MS);
    }
    None
}
