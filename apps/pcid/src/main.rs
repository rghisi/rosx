#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use pci_protocol::wire::{self, Reply, Request, Slot};
use pcid::enumeration::{
    self, scan_bus, ConfigBus, CONFIG_ADDRESS_PORT, CONFIG_DATA_PORT, CONFIG_PORTS_END,
};
use usrlib::io::IoWindow;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::Service;
use usrlib::println;
use usrlib::syscall::Syscall;

const REBIND_DELAY_MS: u64 = 100;
const EXIT_ACQUIRE_REFUSED: u32 = 1;
const SCANNED_BUS: u8 = 0;

struct SyscallConfigBus;

impl ConfigBus for SyscallConfigBus {
    fn read_dword(&mut self, bus: u8, device: u8, function: u8, offset: u8) -> u32 {
        let address = enumeration::config_address(bus, device, function, offset);
        if Syscall::port_out(CONFIG_ADDRESS_PORT, address as usize, 4).is_err() {
            return 0xFFFF_FFFF;
        }
        Syscall::port_in(CONFIG_DATA_PORT, 4).unwrap_or(0xFFFF_FFFF)
    }

    fn write_dword(&mut self, bus: u8, device: u8, function: u8, offset: u8, value: u32) {
        let address = enumeration::config_address(bus, device, function, offset);
        let _ = Syscall::port_out(CONFIG_ADDRESS_PORT, address as usize, 4);
        let _ = Syscall::port_out(CONFIG_DATA_PORT, value as usize, 4);
    }
}

const SPEC: Spec = Spec {
    name: "pcid",
    summary: "the PCI enumeration service, service pci/pcid0; client: pci; started by init, do not run by hand",
    usage: &["pcid"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[PCID] PCI enumeration service");
    let config_len = CONFIG_PORTS_END as usize - CONFIG_ADDRESS_PORT as usize + 1;
    let _window = match IoWindow::acquire_port(CONFIG_ADDRESS_PORT as usize, config_len) {
        Ok(window) => window,
        Err(error) => {
            println!("[PCID] configuration ports refused: {error}");
            Syscall::exit(EXIT_ACQUIRE_REFUSED);
        }
    };
    let mut slots = scan_bus(SCANNED_BUS, &mut SyscallConfigBus);
    println!("[PCID] bus {SCANNED_BUS}: {} functions present", slots.len());
    for slot in &slots {
        if let Some(line) = slot.location() {
            println!("[PCID] {line}");
        }
    }
    loop {
        match Service::bind(wire::SERVICE_NAME, "pcid") {
            Ok(service) => serve(&mut slots, &service),
            Err(_) => Syscall::sleep(REBIND_DELAY_MS),
        }
    }
}

fn serve(slots: &mut Vec<Slot>, service: &Service) {
    service.serve(|request| serve_one(slots, service, request));
}

fn serve_one(slots: &mut Vec<Slot>, service: &Service, request: usrlib::ipc::Request<'_>) {
    let frame = *request.data();
    match Request::decode(&frame) {
        Ok(wire_request) => dispatch(slots, service, request, wire_request),
        Err(error) => plain_reply(request, &Reply::Err { error }),
    }
}

fn dispatch(
    slots: &mut Vec<Slot>,
    service: &Service,
    request: usrlib::ipc::Request<'_>,
    wire: Request,
) {
    match wire {
        Request::Find {
            vendor_id,
            device_id,
        } => {
            let reply = match enumeration::find_slot(slots, vendor_id, device_id) {
                Some(slot) => Reply::Slot(*slot),
                None => Reply::Missing,
            };
            plain_reply(request, &reply);
        }
        Request::List { bus } => {
            let table = wire::encode_slots_table(if bus == SCANNED_BUS {
                slots
            } else {
                &[]
            });
            match service.attach(request.peer(), &table) {
                Ok(object) => {
                    let entries = table.len() / wire::SLOT_STRIDE_BYTES;
                    let reply = Reply::List {
                        token: object.token(),
                        entries: entries as u8,
                    };
                    if let Ok(frame) = reply.encode() {
                        let _ = request.reply_holding(&frame, object);
                    }
                }
                Err(_) => plain_reply(
                    request,
                    &Reply::Err {
                        error: wire::PciError::Protocol,
                    },
                ),
            }
        }
        Request::Enable {
            bus,
            device,
            function,
        } => {
            let reply = match enumeration::enable_io_space(
                slots,
                bus,
                device,
                function,
                &mut SyscallConfigBus,
            ) {
                Some(slot) => {
                    if let Some(line) = slot.location() {
                        println!("[PCID] io space enabled: {line}");
                    }
                    Reply::Slot(slot)
                }
                None => Reply::Missing,
            };
            plain_reply(request, &reply);
        }
    }
}

fn plain_reply(request: usrlib::ipc::Request<'_>, reply: &Reply) {
    if let Ok(frame) = reply.encode() {
        let _ = request.reply(&frame);
    }
}
