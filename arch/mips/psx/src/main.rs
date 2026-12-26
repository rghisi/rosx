#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]

extern crate alloc;

mod cpu;
mod elf_arch;
mod interrupt_controller;
mod interrupts;
mod virt;

use crate::cpu::Mips;
use crate::elf_arch::PsxElfArch;
use crate::virt::{DEBUG_PORT, RAM_BASE, RAM_SIZE_REG, RAM_WINDOW};
use core::panic::PanicInfo;
use kernel::future::FutureOwner;
use kernel::kernel::Kernel;
use kernel::kprintln;
use kernel::memory::{MemoryBlock, MemoryBlocks};
use kernel::platform::io::IoRange;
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
    const IO_POOL: &'static [IoRange] = &[];
}

struct DebugPortConsole;

impl KernelOutput for DebugPortConsole {
    fn write_str(&self, s: &str) {
        for byte in s.bytes() {
            unsafe {
                (DEBUG_PORT as *mut u8).write_volatile(byte);
            }
        }
    }
}

static OUTPUT: DebugPortConsole = DebugPortConsole;

unsafe extern "C" {
    static kernel_end: u8;
}

#[cfg_attr(not(test), panic_handler)]
fn panic(info: &PanicInfo) -> ! {
    kernel::panic::handle_panic(info);
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main() -> ! {
    kernel::platform::output::setup_default_output(&OUTPUT);
    unsafe { crate::cpu::exc_install() };
    let ram = probe_ram();
    kprintln!("[PSX] RAM {ram} bytes at {RAM_BASE:#x}");
    let blocks = boot_memory(ram);
    kernel::kernel::bootstrap(&blocks, &OUTPUT);
    kprintln!("[KERNEL] Initializing");
    let mut kernel = Kernel::new::<PsxPlatform>();
    interrupts::init();
    kernel.setup();
    let _ = kernel.schedule_function("[K] Kstatsd", kernel::kstatsd::main, FutureOwner::Kernel);
    let _ = kernel.schedule_function("[K] Kpiped", kernel::kpiped::main, FutureOwner::Kernel);
    kprintln!("[KERNEL] Starting");
    kernel.start();
    panic!("[KERNEL] Crashed spectacularly, should never reached here.");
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

fn boot_memory(ram: usize) -> MemoryBlocks {
    let top = RAM_BASE + ram;
    let cursor = (core::ptr::addr_of!(kernel_end) as usize + 15) & !15;
    let mut blocks = MemoryBlocks {
        blocks: core::array::from_fn(|_| MemoryBlock::free(0, 0)),
        count: 0,
    };
    blocks.blocks[0] = MemoryBlock::free(cursor, top - cursor);
    blocks.count = 1;
    blocks
}
