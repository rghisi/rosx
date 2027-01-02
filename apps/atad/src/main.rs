#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use ata_protocol::wire::{self, AtaError, Reply, Request, LBA28_MAX, SECTOR_BYTES};
use atad::taskfile::{AtaDrive, Bus, DriveFault, Identity};
use block_protocol::wire as block_wire;
use usrlib::error::IoError;
use usrlib::io::IoWindow;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::ipc::{Service, read_data_into};
use usrlib::println;
use usrlib::syscall::Syscall;

const PRIMARY_CHANNEL: &str = "ata0";
const PRIMARY_TASKFILE_BASE: u16 = 0x1F0;
const PRIMARY_TASKFILE_LEN: usize = 0x8;
const ALTERNATE_STATUS_PORT: u16 = 0x3F6;
const ALTERNATE_STATUS_LEN: usize = 0x1;
const REBIND_DELAY_MS: u64 = 100;
const EXIT_ACQUIRE_REFUSED: u32 = 1;

struct SyscallBus;

impl Bus for SyscallBus {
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

fn probe_drives() -> [AtaDrive<SyscallBus>; 2] {
    let mut drives = [AtaDrive::new(SyscallBus, 0), AtaDrive::new(SyscallBus, 1)];
    for (slot, drive) in drives.iter_mut().enumerate() {
        if let Ok(identity) = drive.probe() {
            report_ready(slot, &identity);
        }
    }
    drives
}

fn report_ready(slot: usize, identity: &Identity) {
    println!(
        "[ATAD] {} drive{} ready: {} sectors={}",
        PRIMARY_CHANNEL, slot, identity.model, identity.sectors
    );
}

fn acquire_ports() -> Option<(IoWindow, IoWindow)> {
    let primary = match IoWindow::acquire_port(PRIMARY_TASKFILE_BASE as usize, PRIMARY_TASKFILE_LEN) {
        Ok(window) => window,
        Err(error) => {
            println!("[ATAD] primary taskfile ports refused: {error}");
            return None;
        }
    };
    let alternate = match IoWindow::acquire_port(ALTERNATE_STATUS_PORT as usize, ALTERNATE_STATUS_LEN) {
        Ok(window) => window,
        Err(error) => {
            println!("[ATAD] alternate status port refused: {error}");
            return None;
        }
    };
    Some((primary, alternate))
}

const SPEC: Spec = Spec {
    name: "atad",
    summary: "the ATA disk driver, service ata/atad0; client: ata; registers with blockd through attach; started by init, do not run by hand",
    usage: &["atad"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[ATAD] ATA disk driver");
    let Some((_primary, _alternate)) = acquire_ports() else {
        Syscall::exit(EXIT_ACQUIRE_REFUSED);
    };
    let mut drives = probe_drives();
    loop {
        match Service::bind(wire::SERVICE_NAME, "atad") {
            Ok(service) => serve(&mut drives, &service),
            Err(_) => Syscall::sleep(REBIND_DELAY_MS),
        }
    }
}

fn serve(drives: &mut [AtaDrive<SyscallBus>], service: &Service) {
    service.serve(|request| serve_one(drives, service, request));
}

fn serve_one(
    drives: &mut [AtaDrive<SyscallBus>],
    service: &Service,
    request: usrlib::ipc::Request<'_>,
) {
    let frame = *request.data();
    if block_wire::is_block_request(frame[0]) {
        serve_block_family(drives, service, request, &frame);
        return;
    }
    match Request::decode(&frame) {
        Ok(wire_request) => dispatch(drives, service, request, wire_request),
        Err(error) => ata_plain_reply(request, &error_reply(error, 0, 0)),
    }
}

fn serve_block_family(
    drives: &mut [AtaDrive<SyscallBus>],
    service: &Service,
    request: usrlib::ipc::Request<'_>,
    frame: &[u8; block_wire::FRAME_BYTES],
) {
    match block_wire::Request::decode(frame) {
        Ok(wire_request) => dispatch_block(drives, service, request, wire_request),
        Err(error) => block_plain_reply(request, &block_wire::Reply::Err(error)),
    }
}

fn dispatch(
    drives: &mut [AtaDrive<SyscallBus>],
    service: &Service,
    request: usrlib::ipc::Request<'_>,
    wire: Request,
) {
    match wire {
        Request::Identify { drive } => {
            let identity = drive_of(drives, drive).and_then(|drive| drive.identity());
            let reply = match identity {
                Some(identity) => Reply::Ident {
                    sectors: identity.sectors,
                    firmware_rev: &identity.firmware_rev,
                    model: &identity.model,
                },
                None => error_reply(AtaError::NotFound, 0, 0),
            };
            ata_plain_reply(request, &reply);
        }
        Request::Read { drive, lba, count } => match read_payload(drives, drive, lba, count) {
            Err(fault) => {
                let (error, error_register, status) = fault.wire_error();
                ata_plain_reply(request, &error_reply(error, error_register, status));
            }
            Ok(payload) => ata_payload_reply(service, request, &payload, count as u16),
        },
        Request::Write {
            drive,
            lba,
            count,
            token,
        } => {
            let mut payload = vec![0u8; count as usize * SECTOR_BYTES];
            match read_data_into(token, &mut payload) {
                Err(_) => ata_plain_reply(request, &error_reply(AtaError::Protocol, 0, 0)),
                Ok(copied) if copied != payload.len() => {
                    ata_plain_reply(request, &error_reply(AtaError::Protocol, 0, 0));
                }
                Ok(_) => match drive_of(drives, drive) {
                    None => ata_plain_reply(request, &error_reply(AtaError::NotFound, 0, 0)),
                    Some(engine) => {
                        let reply = engine
                            .write_sectors(lba, &payload)
                            .map(|()| Reply::Ack)
                            .unwrap_or_else(|fault| {
                                let (error, error_register, status) = fault.wire_error();
                                error_reply(error, error_register, status)
                            });
                        ata_plain_reply(request, &reply);
                    }
                },
            }
        },
        Request::Flush { drive } => match drive_of(drives, drive) {
            None => ata_plain_reply(request, &error_reply(AtaError::NotFound, 0, 0)),
            Some(engine) => {
                let reply = engine
                    .flush()
                    .map(|()| Reply::Ack)
                    .unwrap_or_else(|fault| {
                        let (error, error_register, status) = fault.wire_error();
                        error_reply(error, error_register, status)
                    });
                ata_plain_reply(request, &reply);
            }
        },
    }
}

fn read_payload(
    drives: &mut [AtaDrive<SyscallBus>],
    drive: u8,
    lba: u32,
    count: u8,
) -> Result<Vec<u8>, atad::taskfile::DriveFault> {
    let engine = drive_of(drives, drive).ok_or(atad::taskfile::DriveFault::NotFound)?;
    let mut buffer = vec![0u8; count as usize * SECTOR_BYTES];
    engine.read_sectors(lba, count, &mut buffer)?;
    Ok(buffer)
}

fn ata_payload_reply(
    service: &Service,
    request: usrlib::ipc::Request<'_>,
    payload: &[u8],
    sectors: u16,
) {
    match service.attach(request.peer(), payload) {
        Err(_) => ata_plain_reply(request, &error_reply(AtaError::Busy, 0, 0)),
        Ok(object) => {
            let reply = Reply::Data {
                token: object.token(),
                sectors,
            };
            if let Ok(frame) = reply.encode() {
                let _ = request.reply_holding(&frame, object);
            }
        }
    }
}

fn drive_of(
    drives: &mut [AtaDrive<SyscallBus>],
    drive: u8,
) -> Option<&mut AtaDrive<SyscallBus>> {
    drives.get_mut(drive as usize)
}

fn dispatch_block(
    drives: &mut [AtaDrive<SyscallBus>],
    service: &Service,
    request: usrlib::ipc::Request<'_>,
    wire: block_wire::Request,
) {
    match wire {
        block_wire::Request::Probe { device } => {
            let reply = match block_drive_of(drives, device) {
                Some(drive) => match drive.identity() {
                    Some(identity) => block_wire::Reply::Probe {
                        block_count: identity.sectors,
                        block_size: SECTOR_BYTES as u32,
                        description: &block_description(identity),
                    },
                    None => block_wire::Reply::Err(block_wire::BlockError::NotFound),
                },
                None => block_wire::Reply::Err(block_wire::BlockError::NotFound),
            };
            block_plain_reply(request, &reply);
        }
        block_wire::Request::Read { device, block, count } => {
            match read_block_payload(drives, device, block, count) {
                Err(fault) => block_plain_reply(
                    request,
                    &block_wire::Reply::Err(block_error(&fault)),
                ),
                Ok(payload) => block_payload_reply(service, request, &payload),
            }
        }
        block_wire::Request::Write {
            device,
            block,
            count,
            token,
        } => {
            let reply = match write_block_payload(drives, device, block, count, token) {
                Ok(()) => block_wire::Reply::Ack,
                Err(error) => block_wire::Reply::Err(error),
            };
            block_plain_reply(request, &reply);
        }
        block_wire::Request::Flush { device } => {
            let reply = match block_drive_of(drives, device) {
                None => block_wire::Reply::Err(block_wire::BlockError::NotFound),
                Some(engine) => match engine.flush() {
                    Ok(()) => block_wire::Reply::Ack,
                    Err(fault) => block_wire::Reply::Err(block_error(&fault)),
                },
            };
            block_plain_reply(request, &reply);
        }
    }
}

fn block_drive_of(
    drives: &mut [AtaDrive<SyscallBus>],
    device: u32,
) -> Option<&mut AtaDrive<SyscallBus>> {
    u8::try_from(device)
        .ok()
        .and_then(|drive| drive_of(drives, drive))
}

fn block_description(identity: &Identity) -> String {
    let description = format!("{} {}", identity.model, identity.firmware_rev);
    let mut bounded = String::new();
    for character in description.chars() {
        if bounded.len() + character.len_utf8() > block_wire::DESCRIPTION_BYTES {
            break;
        }
        bounded.push(character);
    }
    bounded
}

fn block_error(fault: &DriveFault) -> block_wire::BlockError {
    match fault {
        DriveFault::NotFound => block_wire::BlockError::NotFound,
        DriveFault::BadAddress => block_wire::BlockError::BadAddress,
        DriveFault::Busy => block_wire::BlockError::Busy,
        DriveFault::Denied => block_wire::BlockError::Busy,
        DriveFault::Device { .. } => block_wire::BlockError::Device,
    }
}

fn block_lba(block: u64, count: u16) -> Result<u32, block_wire::BlockError> {
    let last = block
        .checked_add(count as u64)
        .ok_or(block_wire::BlockError::BadAddress)?;
    if last > LBA28_MAX as u64 + 1 {
        return Err(block_wire::BlockError::BadAddress);
    }
    u32::try_from(block).map_err(|_| block_wire::BlockError::BadAddress)
}

fn read_block_payload(
    drives: &mut [AtaDrive<SyscallBus>],
    device: u32,
    block: u64,
    count: u16,
) -> Result<Vec<u8>, DriveFault> {
    let lba = block_lba(block, count).map_err(|_| DriveFault::BadAddress)?;
    let engine = block_drive_of(drives, device).ok_or(DriveFault::NotFound)?;
    let mut buffer = vec![0u8; count as usize * SECTOR_BYTES];
    engine.read_sectors(lba, count as u8, &mut buffer)?;
    Ok(buffer)
}

fn write_block_payload(
    drives: &mut [AtaDrive<SyscallBus>],
    device: u32,
    block: u64,
    count: u16,
    token: u32,
) -> Result<(), block_wire::BlockError> {
    let lba = block_lba(block, count)?;
    let mut payload = vec![0u8; count as usize * SECTOR_BYTES];
    let copied = read_data_into(token, &mut payload)
        .map_err(|_| block_wire::BlockError::Protocol)?;
    if copied != payload.len() {
        return Err(block_wire::BlockError::Protocol);
    }
    let engine = block_drive_of(drives, device).ok_or(block_wire::BlockError::NotFound)?;
    engine
        .write_sectors(lba, &payload)
        .map_err(|fault| block_error(&fault))
}

fn block_payload_reply(service: &Service, request: usrlib::ipc::Request<'_>, payload: &[u8]) {
    match service.attach(request.peer(), payload) {
        Err(_) => block_plain_reply(
            request,
            &block_wire::Reply::Err(block_wire::BlockError::Busy),
        ),
        Ok(object) => {
            let reply = block_wire::Reply::Data { token: object.token() };
            let frame = encode_block_reply(&reply);
            let _ = request.reply_holding(&frame, object);
        }
    }
}

fn block_plain_reply(request: usrlib::ipc::Request<'_>, reply: &block_wire::Reply<'_>) {
    let frame = encode_block_reply(reply);
    let _ = request.reply(&frame);
}

fn encode_block_reply(reply: &block_wire::Reply<'_>) -> [u8; block_wire::FRAME_BYTES] {
    reply
        .encode()
        .unwrap_or_else(|_| encode_block_protocol_error())
}

fn encode_block_protocol_error() -> [u8; block_wire::FRAME_BYTES] {
    block_wire::Reply::Err(block_wire::BlockError::Protocol)
        .encode()
        .expect("protocol error reply always encodes")
}

fn ata_plain_reply(request: usrlib::ipc::Request<'_>, reply: &Reply<'_>) {
    if let Ok(frame) = reply.encode() {
        let _ = request.reply(&frame);
    }
}

fn error_reply(error: AtaError, error_register: u8, status: u8) -> Reply<'static> {
    Reply::Err {
        error,
        error_register,
        status,
    }
}
