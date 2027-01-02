#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]

extern crate alloc;

mod cpu;
mod elf_arch;
mod interrupt_controller;
mod interrupts;
mod sio;
mod virt;

use crate::cpu::Mips;
use crate::elf_arch::PsxElfArch;
use crate::virt::{
    CD_IO, CD_IO_LEN, DEBUG_PORT, DMA3_IO, DMA3_IO_LEN, DPCR, RAM_BASE, RAM_SIZE_REG, RAM_WINDOW,
    SIO1_IO, SIO1_LEN,
};
use core::panic::PanicInfo;
use kernel::future::FutureOwner;
use kernel::kernel::Kernel;
use kernel::kprintln;
use kernel::memory::{BlockUse, MemoryBlock, MemoryBlocks};
use kernel::platform::io::{IoRange, IoSpace};
use kernel::platform::output::KernelOutput;
use kernel::platform::portio::NoPortIo;
use kernel::scheduler::mlfq_strategy::MlfqStrategy;
use kernel::Platform;

core::arch::global_asm!(include_str!("boot.S"));

struct PsxPlatform;

impl Platform for PsxPlatform {
    type Cpu = Mips;
    type ElfArch = PsxElfArch;
    type PortIo = NoPortIo;
    type Algorithm = MlfqStrategy;
    type Memory = memory_flat::FlatMemory;
    const IO_POOL: &'static [IoRange] = &[
        IoRange::new(IoSpace::Memory, SIO1_IO, SIO1_LEN),
        IoRange::new(IoSpace::Memory, CD_IO, CD_IO_LEN),
        IoRange::new(IoSpace::Memory, DMA3_IO, DMA3_IO_LEN),
    ];
}

struct PsxConsole;

impl KernelOutput for PsxConsole {
    fn write_str(&self, s: &str) {
        if sio::is_ready() {
            sio::write_str(s);
        } else {
            for byte in s.bytes() {
                unsafe {
                    (DEBUG_PORT as *mut u8).write_volatile(byte);
                }
            }
        }
    }
}

static OUTPUT: PsxConsole = PsxConsole;

const INIT_ARGV: &[u8] = b"init\0rom:init.cfg\0";

unsafe extern "C" {
    static kernel_end: u8;
    static _rom_base: u8;
}

#[cfg_attr(not(test), panic_handler)]
fn panic(info: &PanicInfo) -> ! {
    kernel::panic::handle_panic(info);
}

/// Enable CD-ROM DMA channel 3 while preserving every other DPCR field.
/// See docs/rationale/mips-psx-machine-seams.md.
fn enable_cd_dma() {
    unsafe {
        let dpcr = (DPCR as *const u32).read_volatile();
        (DPCR as *mut u32).write_volatile(dpcr | (1 << 15));
    }
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main() -> ! {
    kernel::platform::output::setup_default_output(&OUTPUT);
    unsafe { crate::cpu::exc_install() };
    let ram = probe_ram();
    kprintln!("[PSX] RAM {ram} bytes at {RAM_BASE:#x}");
    let top = RAM_BASE + ram;
    let rom = rom_window(top);
    let blocks = boot_memory(top, rom);
    sio::init();
    enable_cd_dma();
    kernel::kernel::bootstrap(&blocks, &OUTPUT);
    kprintln!("[KERNEL] Initializing");
    let files = kernel::rom::validate(rom)
        .unwrap_or_else(|error| panic!("the region at _rom_base is not a ROM image: {error:?}"));
    kprintln!(
        "[ROM] addr={:#x} size={} files={files}",
        rom.as_ptr() as usize,
        rom.len()
    );
    kernel::rom::init(rom);
    let mut kernel = Kernel::new::<PsxPlatform>();
    interrupts::init();
    kernel.setup();
    let _ = kernel.schedule_function("[K] Kstatsd", kernel::kstatsd::main, FutureOwner::Kernel);
    let _ = kernel.schedule_function("[K] Kpiped", kernel::kpiped::main, FutureOwner::Kernel);
    let init_elf =
        kernel::rom::program("init").unwrap_or_else(|| panic!("the ROM carries no init"));
    if let Err(error) = kernel.load_elf_program("init", init_elf, INIT_ARGV.to_vec(), FutureOwner::Kernel) {
        panic!("init ELF rejected: {error:?}");
    }
    kprintln!("[KERNEL] Starting");
    kernel.start();
    panic!("[KERNEL] Crashed spectacularly, should never reached here.");
}

/// Measures the ROM the runner packed at the linker's `_rom_base` — the
/// region runs leniently to the top of RAM, the walk stops at the last
/// declared byte, and the cold boot leaves zeros past the ROM. The parse
/// allocates, and the allocator needs the bootstrapped manager, so the
/// length comes from the pure walk and `kernel::rom::validate` re-parses
/// the exact slice after bootstrap. docs/rationale/mips-psx-machine-seams.md
fn rom_window(top: usize) -> &'static [u8] {
    let base = core::ptr::addr_of!(_rom_base) as usize;
    let lenient = unsafe { core::slice::from_raw_parts(base as *const u8, top - base) };
    let exact = psx::rom::exact_len(lenient)
        .unwrap_or_else(|| panic!("the region at _rom_base is not a ROM image"));
    unsafe { core::slice::from_raw_parts(base as *const u8, exact) }
}

/// Ask the emulator for the largest RAM the machine may present, then size
/// RAM by aliasing: a write above the real size lands back at the base.
/// The probe saves and restores every word it touches; a hit at `step`
/// names the size, and no hit is the emulator's maximum, whose size is
/// only ever 2 MiB or the window. See docs/rationale/mips-psx-machine-seams.md.
fn probe_ram() -> usize {
    const SENTINEL_A: u32 = 0x5a5a_0001;
    const SENTINEL_B: u32 = 0x5a5a_0002;
    unsafe {
        (RAM_SIZE_REG as *mut u32).write_volatile(0x0000_0f00);
        let base = RAM_BASE as *mut u32;
        let saved_base = base.read_volatile();
        base.write_volatile(SENTINEL_A);
        for step in [RAM_WINDOW / 4, RAM_WINDOW / 2] {
            let probe = (RAM_BASE + step) as *mut u32;
            let saved = probe.read_volatile();
            probe.write_volatile(SENTINEL_B);
            let aliased = base.read_volatile() == SENTINEL_B;
            probe.write_volatile(saved);
            if aliased {
                base.write_volatile(saved_base);
                return step;
            }
        }
        base.write_volatile(saved_base);
        RAM_WINDOW
    }
}

fn boot_memory(top: usize, rom: &[u8]) -> MemoryBlocks {
    let rom_base = rom.as_ptr() as usize;
    let cursor = (core::ptr::addr_of!(kernel_end) as usize + 15) & !15;
    let mut blocks = empty_blocks();
    if cursor < rom_base {
        push_free(&mut blocks, cursor, rom_base - cursor);
    }
    push_held(&mut blocks, rom_base, rom.len());
    let after_rom = rom_base + rom.len();
    if after_rom < top {
        push_free(&mut blocks, after_rom, top - after_rom);
    }
    blocks
}

fn push_free(blocks: &mut MemoryBlocks, start: usize, size: usize) {
    push(blocks, MemoryBlock::free(start, size));
}

fn push_held(blocks: &mut MemoryBlocks, start: usize, size: usize) {
    push(
        blocks,
        MemoryBlock {
            start,
            size,
            use_: BlockUse::Held,
        },
    );
}

fn push(blocks: &mut MemoryBlocks, block: MemoryBlock) {
    if blocks.count >= kernel::memory::MAX_MEMORY_BLOCKS {
        panic!("the boot memory map needs more than {} blocks", kernel::memory::MAX_MEMORY_BLOCKS);
    }
    blocks.blocks[blocks.count] = block;
    blocks.count += 1;
}

fn empty_blocks() -> MemoryBlocks {
    MemoryBlocks {
        blocks: core::array::from_fn(|_| MemoryBlock::free(0, 0)),
        count: 0,
    }
}
