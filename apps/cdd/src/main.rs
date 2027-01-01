#![no_std]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use block_protocol::wire as block_wire;
use cdd::{
    CdDrive, CdPorts, Fault, SECTOR_BYTES, SectorBuffer, SERVICE_CLASS, SERVICE_STEM,
    SETMODE_DOUBLE_924, BLOCK_BYTES,
};
use core::time::Duration;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::io::IoWindow;
use usrlib::ipc::{EventSource, KernelTransport, Request, Selector, Service};
use usrlib::println;
use usrlib::syscall::Syscall;

const CD_IO_BASE: usize = 0x1f80_1800;
const CD_IO_LEN: usize = 0x4;
const DMA_IO_BASE: usize = 0x1f80_10b0;
const DMA_IO_LEN: usize = 0x0c;
const DMA_POLL_LIMIT: u32 = 300_000;
const CD_IRQ: u32 = 2;
const REBIND_DELAY_MS: u64 = 250;
const WAIT_TICK_MS: u64 = 250;
const IRQ_TAG: u32 = 1;
const TICK_TAG: u32 = 2;
const EXIT_ACQUIRE_REFUSED: u32 = 1;
const EXIT_INIT_REFUSED: u32 = 1;

const REG0: usize = 0;
const REG1: usize = 1;
const REG2: usize = 2;
const REG3: usize = 3;
const BANK_COMMAND: u8 = 0;
const BANK_INTERRUPT: u8 = 1;
const BFRD_BIT: u8 = 0x80;

const SPEC: Spec = Spec {
    name: "cdd",
    summary: "the psx CD-ROM driver, service cd/cdd0; client: blockd; registers with blockd through attach; on the dev path run it by hand, then `attach cd`",
    usage: &["cdd"],
    commands: &[],
    examples: &[],
};

struct RegisterPorts {
    window: IoWindow,
    dma_window: IoWindow,
    events: Option<EventSource<KernelTransport>>,
}

impl RegisterPorts {
    fn new(
        window: IoWindow,
        dma_window: IoWindow,
        events: Option<EventSource<KernelTransport>>,
    ) -> RegisterPorts {
        RegisterPorts {
            window,
            dma_window,
            events,
        }
    }

    fn bank(&self, bank: u8) -> Result<(), Fault> {
        self.window.write8(REG0, bank).map_err(|_| Fault::Bus)
    }
}

impl CdPorts for RegisterPorts {
    fn read_status(&mut self) -> Result<u8, Fault> {
        self.bank(BANK_COMMAND)?;
        self.window.read8(REG0).map_err(|_| Fault::Bus)
    }

    fn read_result(&mut self) -> Result<u8, Fault> {
        self.bank(BANK_INTERRUPT)?;
        self.window.read8(REG1).map_err(|_| Fault::Bus)
    }

    fn dma_sector(&mut self, buffer: &mut SectorBuffer) -> Result<(), Fault> {
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        self.dma_window
            .write32(0, buffer.0.as_mut_ptr() as usize as u32)
            .map_err(|_| Fault::Bus)?;
        self.dma_window
            .write32(4, (SECTOR_BYTES / 4) as u32 | (1 << 16))
            .map_err(|_| Fault::Bus)?;
        self.dma_window
            .write32(8, 0x1100_0000)
            .map_err(|_| Fault::Bus)?;
        let mut completed = false;
        for _ in 0..DMA_POLL_LIMIT {
            let chcr = match self.dma_window.read32(8) {
                Ok(value) => value,
                Err(_) => {
                    let _ = self.dma_window.write32(8, 0);
                    return Err(Fault::Bus);
                }
            };
            if chcr & (1 << 24) == 0 {
                completed = true;
                break;
            }
        }
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        if !completed {
            self.dma_window.write32(8, 0).map_err(|_| Fault::Bus)?;
            return Err(Fault::Media);
        }
        Ok(())
    }

    fn write_param(&mut self, value: u8) -> Result<(), Fault> {
        self.bank(BANK_COMMAND)?;
        self.window.write8(REG2, value).map_err(|_| Fault::Bus)
    }

    fn write_command(&mut self, opcode: u8) -> Result<(), Fault> {
        self.bank(BANK_COMMAND)?;
        self.window.write8(REG1, opcode).map_err(|_| Fault::Bus)
    }

    fn write_hintmsk(&mut self, mask: u8) -> Result<(), Fault> {
        self.bank(BANK_INTERRUPT)?;
        self.window.write8(REG2, mask).map_err(|_| Fault::Bus)
    }

    fn read_hintsts(&mut self) -> Result<u8, Fault> {
        self.bank(BANK_INTERRUPT)?;
        self.window.read8(REG3).map_err(|_| Fault::Bus)
    }

    fn write_hclrctl(&mut self, bits: u8) -> Result<(), Fault> {
        self.bank(BANK_INTERRUPT)?;
        self.window.write8(REG3, bits).map_err(|_| Fault::Bus)
    }

    fn set_bfrd(&mut self, on: bool) -> Result<(), Fault> {
        self.bank(BANK_COMMAND)?;
        self.window
            .write8(REG3, u8::from(on) * BFRD_BIT)
            .map_err(|_| Fault::Bus)
    }

    fn wait_irq(&mut self) -> Result<(), Fault> {
        let Some(source) = self.events.as_ref() else {
            Syscall::sleep(WAIT_TICK_MS);
            return Ok(());
        };
        let mut selector = Selector::new().map_err(|_| Fault::Bus)?;
        selector
            .add_receive(source, IRQ_TAG)
            .map_err(|_| Fault::Bus)?;
        selector
            .add_timer(Duration::from_millis(WAIT_TICK_MS), TICK_TAG)
            .map_err(|_| Fault::Bus)?;
        match selector.wait() {
            Ok(IRQ_TAG) => {
                let _ = source.receive();
                Ok(())
            }
            Ok(TICK_TAG) => Ok(()),
            _ => Err(Fault::Bus),
        }
    }

    fn clear_kernel_irq(&mut self) -> Result<(), Fault> {
        Syscall::irq_clear(CD_IRQ).map_err(|_| Fault::Bus)
    }
}

fn bind_event_source(irq: u32) -> Option<EventSource<KernelTransport>> {
    let Some(name) = system::irq::SOURCE_NAMES.get(irq as usize) else {
        println!("[CDD] irq {irq} is out of range, timer backstop only");
        return None;
    };
    let source = EventSource::<KernelTransport>::bind(name).ok()?;
    match Syscall::irq_subscribe(irq) {
        Ok(()) => {
            println!("[CDD] irq {irq} events bound to {name}");
            Some(source)
        }
        Err(error) => {
            println!("[CDD] irq {irq} subscribe refused ({error}), timer backstop only");
            None
        }
    }
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("[CDD] CD-ROM driver");
    let window = match IoWindow::acquire_memory(CD_IO_BASE, CD_IO_LEN) {
        Ok(window) => window,
        Err(error) => {
            println!("[CDD] CD window {CD_IO_BASE:#010x} refused ({error})");
            Syscall::exit(EXIT_ACQUIRE_REFUSED);
        }
    };
    let dma_window = match IoWindow::acquire_memory(DMA_IO_BASE, DMA_IO_LEN) {
        Ok(window) => window,
        Err(error) => {
            println!("[CDD] DMA window {DMA_IO_BASE:#010x} refused ({error})");
            Syscall::exit(EXIT_ACQUIRE_REFUSED);
        }
    };
    let events = bind_event_source(CD_IRQ);
    let mut drive = CdDrive::new(RegisterPorts::new(window, dma_window, events));
    if let Err(fault) = drive
        .init()
        .and_then(|()| drive.set_mode(SETMODE_DOUBLE_924))
    {
        println!("[CDD] drive init failed ({fault:?})");
        Syscall::exit(EXIT_INIT_REFUSED);
    }
    loop {
        match Service::bind(SERVICE_CLASS, SERVICE_STEM) {
            Ok(service) => {
                println!("[CDD] CD-ROM ready");
                serve(&mut drive, &service);
            }
            Err(_) => Syscall::sleep(REBIND_DELAY_MS),
        }
    }
}

fn serve(drive: &mut CdDrive<RegisterPorts>, service: &Service) {
    service.serve(|request| serve_one(drive, service, request));
}

fn serve_one(
    drive: &mut CdDrive<RegisterPorts>,
    service: &Service,
    request: Request<'_>,
) {
    let frame = *request.data();
    match block_wire::Request::decode(&frame) {
        Ok(block_wire::Request::Probe { device }) => serve_probe(drive, request, device),
        Ok(block_wire::Request::Read {
            device,
            block,
            count,
        }) => serve_read(drive, service, request, device, block, count),
        Ok(block_wire::Request::Write { .. }) => {
            plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::Unsupported))
        }
        Ok(block_wire::Request::Flush { .. }) => {
            plain_reply(request, &block_wire::Reply::Ack)
        }
        Err(error) => plain_reply(request, &block_wire::Reply::Err(error)),
    }
}

fn serve_probe(drive: &mut CdDrive<RegisterPorts>, request: Request<'_>, device: u32) {
    if device != 0 {
        plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::NotFound));
        return;
    }
    match drive.probe_geometry() {
        Ok(geometry) => {
            let reply = block_wire::Reply::Probe {
                block_count: geometry.block_count,
                block_size: geometry.block_size,
                description: &geometry.description,
            };
            plain_reply(request, &reply);
        }
        Err(fault) => {
            println!("[CDD] probe refused ({fault:?})");
            plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::Device));
        }
    }
}

fn serve_read(
    drive: &mut CdDrive<RegisterPorts>,
    service: &Service,
    request: Request<'_>,
    device: u32,
    block: u64,
    count: u16,
) {
    if device != 0 {
        plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::NotFound));
        return;
    }
    let mut payload = Vec::with_capacity(count as usize * BLOCK_BYTES as usize);
    for index in 0..u64::from(count) {
        let mut sector = vec![0u8; BLOCK_BYTES as usize];
        if let Err(fault) = drive.read_block(block + index, &mut sector) {
            println!("[CDD] read block {} refused ({fault:?})", block + index);
            let _ = drive.end_read();
            plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::Device));
            return;
        }
        payload.extend_from_slice(&sector);
    }
    if let Err(fault) = drive.end_read() {
        println!("[CDD] end of read refused ({fault:?})");
        plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::Device));
        return;
    }
    match service.attach(request.peer(), &payload) {
        Err(_) => plain_reply(request, &block_wire::Reply::Err(block_wire::BlockError::Busy)),
        Ok(object) => {
            let reply = block_wire::Reply::Data { token: object.token() };
            let Ok(frame) = reply.encode() else {
                plain_reply(
                    request,
                    &block_wire::Reply::Err(block_wire::BlockError::Protocol),
                );
                return;
            };
            let _ = request.reply_holding(&frame, object);
        }
    }
}

fn plain_reply(request: Request<'_>, reply: &block_wire::Reply<'_>) {
    let Ok(frame) = reply.encode() else {
        return;
    };
    let _ = request.reply(&frame);
}
