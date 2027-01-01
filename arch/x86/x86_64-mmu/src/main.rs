#![no_main]
#![no_std]
#![feature(abi_x86_interrupt)]

extern crate alloc;
mod cpu;
mod gdt;
mod interrupts;

use crate::cpu::X86_64;
use core::panic::PanicInfo;
use kernel::platform::output::MultiplexOutput;
use kernel::Platform;
use kernel::platform::io::IoRange;
use kernel::scheduler::mlfq_strategy::MlfqStrategy;
use kernel::future::FutureOwner;
use kernel::kernel::Kernel;
use kernel::kprintln;
use kernel::panic::handle_panic;
use rosx_boot_common::pagetable::{fill_identity_map, ENTRIES_PER_TABLE, TABLES_PER_SET};
use x86_64::registers::control::{Cr3, Cr3Flags};
use x86_64::structures::paging::PhysFrame;
use x86_64::PhysAddr;
use x86_64_generic::boot_info::{boot_info_initrd, boot_info_memory};
use x86_64_generic::elf_arch::X86_64ElfArch;
use x86_generic::debug_console::QemuDebugConsole;
use x86_generic::port::X86PortIo;

core::arch::global_asm!(include_str!("boot.S"));

static VGA_OUTPUT: x86_generic::vga_buffer::VgaOutput = x86_generic::vga_buffer::VgaOutput;
pub static QEMU_OUTPUT: QemuDebugConsole = QemuDebugConsole;
static OUTPUTS: &[&dyn kernel::platform::output::KernelOutput] = &[&VGA_OUTPUT, &QEMU_OUTPUT];

static MULTIPLEXED_OUTPUT: MultiplexOutput = MultiplexOutput::new(OUTPUTS);

const INIT_ARGV: &[u8] = b"init\0rom:init.cfg\0";

const HIGHER_HALF_WINDOW: u64 = 0xFFFF_8000_0000_0000;

#[repr(align(4096))]
struct TableSet([[u64; ENTRIES_PER_TABLE]; TABLES_PER_SET]);

static mut TABLES: TableSet = TableSet([[0; ENTRIES_PER_TABLE]; TABLES_PER_SET]);

/// Builds the port's own six-table identity set in `.bss` and loads CR3
/// with interrupts off; the read-back must equal the computed root, or the
/// kernel panics naming both. The mappings equal the loader's by
/// construction: the same `fill_identity_map` fills them. See
/// `docs/rationale/x86-64-mmu-kernel-tables.md`.
fn install_kernel_tables() -> u64 {
    unsafe {
        let tables = core::ptr::addr_of_mut!(TABLES);
        let root = tables as usize as u64 - HIGHER_HALF_WINDOW;
        fill_identity_map(&mut (*tables).0, root);
        Cr3::write(
            PhysFrame::containing_address(PhysAddr::new(root)),
            Cr3Flags::empty(),
        );
        let (frame, _) = Cr3::read();
        let loaded = frame.start_address().as_u64();
        if loaded != root {
            panic!("CR3 holds {loaded:#x}, the kernel loaded {root:#x}: the tables did not take");
        }
        loaded
    }
}

struct X86_64Platform;

impl Platform for X86_64Platform {
    type Cpu = X86_64;
    type ElfArch = X86_64ElfArch;
    type PortIo = X86PortIo;
    type Algorithm = MlfqStrategy;
    type Memory = memory_flat::FlatMemory;
    const IO_POOL: &'static [IoRange] = x86_generic::pool::X86_PORT_POOL;
}

#[cfg_attr(not(test), panic_handler)]
fn panic(info: &PanicInfo) -> ! {
    handle_panic(info);
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main(loader_magic: u64, loader_info: u64) -> ! {
    x86_generic::vga_buffer::init(0);
    kernel::platform::output::setup_default_output(&MULTIPLEXED_OUTPUT);
    interrupts::init_fault_handlers();
    let memory_blocks = if loader_magic == u64::from(system::boot_info::BOOT_INFO_MAGIC) {
        boot_info_memory(
            loader_info as usize,
            core::ptr::addr_of!(kernel_phys_end) as usize,
        )
    } else {
        panic!("unknown boot magic: {loader_magic:#x}: the only supported loader is the RosX stage chain");
    };
    kernel::kernel::bootstrap(&memory_blocks, &MULTIPLEXED_OUTPUT);
    kprintln!("[KERNEL] Initializing");
    let tables_root = install_kernel_tables();
    kprintln!("[MMU] tables root={tables_root:#x}");
    let mut kernel = Kernel::new::<X86_64Platform>();
    kernel.setup();
    let initrd = boot_info_initrd(loader_info as usize);
    let files = kernel::rom::validate(initrd)
        .unwrap_or_else(|error| panic!("initrd is not a ROM image: {error:?}"));
    kprintln!(
        "[ROM] addr={:#x} size={} files={}",
        initrd.as_ptr() as usize,
        initrd.len(),
        files
    );
    kernel::rom::init(initrd);
    let _ = kernel.schedule_function("[K] Kstatsd", kernel::kstatsd::main, FutureOwner::Kernel);
    let _ = kernel.schedule_function("[K] Kpiped", kernel::kpiped::main, FutureOwner::Kernel);
    let init_elf = kernel::rom::program("init").unwrap_or_else(|| panic!("initrd carries no init"));
    if let Err(error) = kernel.load_elf_program("init", init_elf, INIT_ARGV.to_vec(), FutureOwner::Kernel) {
        panic!("init ELF rejected: {error:?}");
    }

    kprintln!("[KERNEL] Starting");
    kernel.start();
    panic!("[KERNEL] Crashed spectacularly, should never reached here.");
}

unsafe extern "C" {
    static kernel_phys_end: u8;
}
