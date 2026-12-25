#![no_std]

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use ne2kd::dp8390::{
    Ne2k, NicBus, NicCounters, NicFault, ETHERNET_MAX_BYTES, ISA_DEFAULT_BASE, ISA_DEFAULT_IRQ,
    MAC_BYTES,
};
use net_protocol::wire::{self, NetError, Reply, Stats};
use pci_protocol::client::Pci;
use usrlib::error::IoError;
use usrlib::io::IoWindow;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{
    EventSource, IpcError, KernelTransport, Peer, Request, read_data, Retry, Selector, Service,
};
use usrlib::println;
use usrlib::syscall::Syscall;

const RTL8029_VENDOR_ID: u16 = 0x10EC;
const RTL8029_DEVICE_ID: u16 = 0x8029;
const CARD_PORT_LEN: usize = 0x20;
const ISA_BASES: [u16; 2] = [ISA_DEFAULT_BASE, 0x280];
const RX_QUEUE_FRAMES: usize = 32;
const REBIND_DELAY_MS: u64 = 100;
const IDLE_DELAY_MS: u64 = 10;
const IRQ_EVENT_TAG: u32 = 1;
const SERVICE_REQUEST_TAG: u32 = 2;
const EXIT_NO_DEVICE: u32 = 1;

struct SyscallNicBus;

impl NicBus for SyscallNicBus {
    fn read_byte(&mut self, port: u16) -> Result<u8, IoError> {
        Syscall::port_in(port, 1).map(|value| value as u8)
    }

    fn write_byte(&mut self, port: u16, value: u8) -> Result<(), IoError> {
        Syscall::port_out(port, value as usize, 1)
    }

    fn read_words(&mut self, port: u16, destination: &mut [u16]) -> Result<(), IoError> {
        Syscall::port_in_words(port, destination)
    }

    fn write_words(&mut self, port: u16, source: &[u16]) -> Result<(), IoError> {
        Syscall::port_out_words(port, source)
    }

    fn sleep_ms(&mut self, millis: u64) {
        Syscall::sleep(millis);
    }
}

struct AttachedNic {
    nic: Ne2k<SyscallNicBus>,
    irq: u32,
    kind: &'static str,
    window: IoWindow,
}

fn attach_pci_rtl8029() -> Option<AttachedNic> {
    println!("[NE2KD] searching for RTL8029AS through pcid");
    let pci = Pci::connect().ok()?;
    let found = pci.find(RTL8029_VENDOR_ID, RTL8029_DEVICE_ID).ok()??;
    let enabled = pci.enable(&found).ok()?;
    let base = (enabled.bar0 & 0xFFFC) as u16;
    if base == 0 {
        return None;
    }
    let window = IoWindow::acquire_port(base as usize, CARD_PORT_LEN).ok()?;
    let mut nic = Ne2k::new(base, SyscallNicBus);
    match nic.initialize() {
        Ok(_) => Some(AttachedNic {
            nic,
            irq: enabled.irq as u32,
            kind: "PCI",
            window,
        }),
        Err(fault) => {
            println!("[NE2KD] PCI card at {base:#06x} refused init: {fault}");
            None
        }
    }
}

fn attach_isa_card() -> Option<AttachedNic> {
    for base in ISA_BASES {
        let Ok(window) = IoWindow::acquire_port(base as usize, CARD_PORT_LEN) else {
            continue;
        };
        let mut nic = Ne2k::new(base, SyscallNicBus);
        if nic.initialize().is_ok() {
            return Some(AttachedNic {
                nic,
                irq: ISA_DEFAULT_IRQ,
                kind: "ISA",
                window,
            });
        }
    }
    None
}

fn attach_nic() -> Option<AttachedNic> {
    attach_pci_rtl8029().or_else(attach_isa_card)
}

fn bind_event_source(irq: u32) -> Option<EventSource> {
    if !system::irq::is_subscribable(irq) {
        println!("[NE2KD] irq {irq} is not subscribable, poll-only mode");
        return None;
    }
    let name = system::irq::SOURCE_NAMES[irq as usize];
    let source = EventSource::<KernelTransport>::bind(name).ok()?;
    match Syscall::irq_subscribe(irq) {
        Ok(()) => {
            println!("[NE2KD] irq {irq} events bound to {name}");
            Some(source)
        }
        Err(error) => {
            println!("[NE2KD] irq {irq} subscribe refused ({error}), poll-only mode");
            None
        }
    }
}

fn format_mac(mac: [u8; MAC_BYTES]) -> String {
    let mut rendered = String::new();
    for (index, byte) in mac.iter().enumerate() {
        if index > 0 {
            rendered.push(':');
        }
        rendered.push_str(&format!("{byte:02x}"));
    }
    rendered
}

fn stats_of(counters: NicCounters) -> Stats {
    Stats {
        tx_frames: counters.transmitted_frames,
        tx_errors: counters.transmit_errors,
        rx_frames: counters.received_frames,
        rx_errors: counters.receive_errors,
        rx_overruns: counters.receive_overruns,
        watch_pushes: 0,
        watch_drops: 0,
    }
}

fn net_error_of(fault: NicFault) -> NetError {
    match fault {
        NicFault::Absent => NetError::NoDevice,
        NicFault::TransmitBusy => NetError::Busy,
        NicFault::Oversize => NetError::Oversize,
        _ => NetError::Device,
    }
}

struct Ne2kServer {
    nic: Ne2k<SyscallNicBus>,
    irq: u32,
    rx_queue: VecDeque<Vec<u8>>,
    watchers: Vec<Peer>,
    watch_pushes: u32,
    watch_drops: u32,
}

impl Ne2kServer {
    fn new(nic: Ne2k<SyscallNicBus>, irq: u32) -> Ne2kServer {
        Ne2kServer {
            nic,
            irq,
            rx_queue: VecDeque::new(),
            watchers: Vec::new(),
            watch_pushes: 0,
            watch_drops: 0,
        }
    }

    fn serve(&mut self, service: &Service, events: Option<&EventSource>) {
        loop {
            let Ok(mut selector) = Selector::new() else {
                Syscall::sleep(REBIND_DELAY_MS);
                continue;
            };
            let mut armed = false;
            if let Some(source) = events {
                armed |= selector.add_receive(source, IRQ_EVENT_TAG).is_ok();
            }
            armed |= selector.add_receive(service, SERVICE_REQUEST_TAG).is_ok();
            if !armed {
                Syscall::sleep(REBIND_DELAY_MS);
                continue;
            }
            match selector.wait() {
                Ok(IRQ_EVENT_TAG) => {
                    if let Some(source) = events {
                        let _ = source.receive();
                    }
                    self.on_irq_event(service);
                }
                Ok(_) => {
                    if let Ok(request) = service.receive() {
                        self.serve_request(service, request);
                    }
                }
                Err(_) => Syscall::sleep(IDLE_DELAY_MS),
            }
        }
    }

    fn serve_request(&mut self, service: &Service, request: Request<'_, KernelTransport>) {
        let peer = request.peer();
        let reply = match wire::Request::decode(request.data()) {
            Ok(wire::Request::Poll) => {
                self.serve_poll(service, request);
                return;
            }
            Ok(wire::Request::Watch) => {
                if !self.watchers.contains(&peer) {
                    self.watchers.push(peer);
                }
                Reply::Ack
            }
            Ok(other) => self.dispatch(other),
            Err(error) => Reply::Err { error },
        };
        if let Ok(frame) = reply.encode() {
            let _ = request.reply(&frame);
        }
    }

    fn serve_poll(&mut self, service: &Service, request: Request<'_, KernelTransport>) {
        if self.rx_queue.is_empty() {
            self.drain_ring(service);
        }
        let Some(frame) = self.rx_queue.pop_front() else {
            let reply = Reply::NoFrame;
            if let Ok(encoded) = reply.encode() {
                let _ = request.reply(&encoded);
            }
            return;
        };
        let object = match service.attach(request.peer(), &frame) {
            Ok(object) => object,
            Err(_) => {
                let reply = Reply::Err {
                    error: NetError::Device,
                };
                if let Ok(encoded) = reply.encode() {
                    let _ = request.reply(&encoded);
                }
                return;
            }
        };
        let reply = Reply::Data {
            token: object.token(),
            length: frame.len() as u16,
        };
        let Ok(encoded) = reply.encode() else {
            drop(object);
            return;
        };
        let _ = request.reply_holding(&encoded, object);
    }

    fn dispatch(&mut self, request: wire::Request) -> Reply {
        match request {
            wire::Request::Mac => Reply::Mac(self.nic.mac()),
            wire::Request::Send { token, length } => self.send_reply(token, length),
            wire::Request::Stats => {
                let mut stats = stats_of(self.nic.counters());
                stats.watch_pushes = self.watch_pushes;
                stats.watch_drops = self.watch_drops;
                Reply::Stats(stats)
            }
            wire::Request::Poll | wire::Request::Watch => Reply::Err {
                error: NetError::Protocol,
            },
        }
    }

    fn send_reply(&mut self, token: u32, length: u16) -> Reply {
        let Ok(payload) = read_data(token) else {
            return Reply::Err {
                error: NetError::Protocol,
            };
        };
        if payload.len() != length as usize || length as usize > ETHERNET_MAX_BYTES {
            return Reply::Err {
                error: NetError::Protocol,
            };
        }
        match self.nic.transmit(&payload) {
            Ok(()) => Reply::Ack,
            Err(fault) => Reply::Err {
                error: net_error_of(fault),
            },
        }
    }

    fn on_irq_event(&mut self, service: &Service) {
        if let Ok(status) = self.nic.clear_interrupt_flags() {
            if status & ne2kd::dp8390::ISR_OVERRUN != 0 {
                let _ = self.nic.recover_overrun();
            }
        }
        self.drain_ring(service);
        let _ = Syscall::irq_clear(self.irq);
    }

    fn drain_ring(&mut self, service: &Service) {
        while let Ok(Some(frame)) = self.nic.receive() {
            if self.rx_queue.len() == RX_QUEUE_FRAMES {
                self.rx_queue.pop_front();
            }
            self.fan_out(service, &frame);
            self.rx_queue.push_back(frame);
        }
    }

    fn fan_out(&mut self, service: &Service, frame: &[u8]) {
        if self.watchers.is_empty() {
            return;
        }
        let mut pushed = 0u32;
        let mut dropped = 0u32;
        let mut keep: Vec<Peer> = Vec::new();
        let subscribers = self.watchers.clone();
        for peer in subscribers.iter().copied() {
            let Ok(object) = service.attach(peer, frame) else {
                dropped += 1;
                keep.push(peer);
                continue;
            };
            let notice = Reply::PushFrame {
                token: object.token(),
                length: frame.len() as u16,
            };
            match notice.encode() {
                Ok(notice_frame) => match service.push_holding(peer, &notice_frame, object) {
                    Ok(()) => {
                        pushed += 1;
                        keep.push(peer);
                    }
                    Err(IpcError::Disconnected) => {
                        dropped += 1;
                    }
                    Err(_) => {
                        dropped += 1;
                        keep.push(peer);
                    }
                },
                Err(_) => {
                    drop(object);
                    dropped += 1;
                    keep.push(peer);
                }
            }
        }
        self.watchers = keep;
        self.watch_pushes += pushed;
        self.watch_drops += dropped;
    }
}

const SPEC: Spec = Spec {
    name: "ne2kd",
    summary: "the NE2000 driver, service ethernet/ne2k0; clients: ne2k, arp and ipd; started by init, do not run by hand",
    usage: &["ne2kd"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[NE2KD] NE2000 network driver");
    let Some(attached) = attach_nic() else {
        println!("[NE2KD] no NE2000-compatible NIC found");
        Syscall::exit(EXIT_NO_DEVICE);
    };
    let AttachedNic { nic, irq, kind, window: _window } = attached;
    println!(
        "[NE2KD] {kind} NIC at {:#06x} irq {} mac {}",
        nic.base(),
        irq,
        format_mac(nic.mac())
    );
    let events = bind_event_source(irq);
    let mut server = Ne2kServer::new(nic, irq);
    let Ok(service) = Service::<KernelTransport>::bind_with(
        wire::SERVICE_NAME,
        "ne2k",
        Retry::Forever,
    ) else {
        unreachable!("Retry::Forever never answers an error");
    };
    server.serve(&service, events.as_ref());
}
