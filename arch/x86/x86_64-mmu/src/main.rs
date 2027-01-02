#![no_main]
#![no_std]
#![feature(abi_x86_interrupt)]

extern crate alloc;
mod cpu;
mod gdt;
mod interrupts;
mod page_guard;

use crate::cpu::X86_64;
use core::panic::PanicInfo;
use kernel::platform::output::MultiplexOutput;
use kernel::Platform;
use kernel::platform::io::IoRange;
use kernel::scheduler::mlfq_strategy::MlfqStrategy;
use kernel::future::FutureOwner;
use kernel::kernel::Kernel;
use kernel::kprintln;
use kernel::memory::{BlockUse, MemoryBlocks};
use kernel::panic::handle_panic;
use rosx_boot_common::pagetable::{ENTRIES_PER_TABLE, PAGE_TABLE_BYTES};
use x86_64::registers::control::{Cr0, Cr0Flags, Cr3, Cr3Flags};
use x86_64::structures::paging::PhysFrame;
use x86_64::PhysAddr;
use x86_64_generic::boot_info::{
    boot_info_initrd, boot_info_memory_with_facts, ensure_complete_memory_map,
};
use x86_64_generic::pagetable::{self, BASE_TABLE_COUNT};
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

const TWO_MIB: usize = 2 * 1024 * 1024;

#[derive(Copy, Clone)]
struct TableRegion {
    root: u64,
    leaves: usize,
    mapped_2mib: usize,
}

fn reserve_table_region(blocks: &mut MemoryBlocks) -> TableRegion {
    let mapped_end = blocks.blocks[..blocks.count]
        .iter()
        .map(|block| (block.start + block.size) as u64)
        .max()
        .unwrap_or(0);
    let mapped_2mib = (mapped_end.saturating_add(TWO_MIB as u64 - 1) / TWO_MIB as u64).max(1) as usize;
    let leaves = pagetable::leaf_table_count(mapped_2mib)
        .unwrap_or_else(|error| panic!("cannot allocate the requested leaf tables: {error:?}"));
    let bytes = pagetable::table_bytes(mapped_2mib)
        .unwrap_or_else(|error| panic!("cannot size the requested tables: {error:?}"));
    let (index, block) = blocks.blocks[..blocks.count]
        .iter()
        .enumerate()
        .filter(|(_, block)| block.use_ == BlockUse::Free)
        .max_by_key(|(_, block)| block.size)
        .map(|(index, block)| (index, *block))
        .unwrap_or_else(|| panic!("no usable block can hold the kernel page tables"));
    let block_end = block
        .start
        .checked_add(block.size)
        .expect("the usable block end overflows");
    let root = block_end
        .checked_sub(bytes)
        .map(|value| value & !(PAGE_TABLE_BYTES - 1))
        .expect("the largest usable block is too small for the kernel page tables");
    if root < block.start {
        panic!("the kernel page tables do not fit in the largest usable block");
    }
    let remaining = root - block.start;
    if remaining == 0 {
        for slot in index..blocks.count - 1 {
            blocks.blocks[slot] = blocks.blocks[slot + 1];
        }
        blocks.count -= 1;
    } else {
        blocks.blocks[index].size = remaining;
    }
    kprintln!("[MMU] reserve root={root:#x} bytes={bytes} leaves={leaves} mapped_2mib={mapped_2mib}");
    TableRegion {
        root: root as u64,
        leaves,
        mapped_2mib,
    }
}

/// Builds and installs the reserved tables with interrupts off; CR3 and CR0.WP
/// are read back. See docs/rationale/x86-64-mmu-kernel-tables.md.
fn install_kernel_tables(region: TableRegion) -> u64 {
    let text_start_phys = core::ptr::addr_of!(text_start) as u64 - HIGHER_HALF_WINDOW;
    let text_end_phys = core::ptr::addr_of!(text_end) as u64 - HIGHER_HALF_WINDOW;
    let rodata_start_phys = core::ptr::addr_of!(rodata_start) as u64 - HIGHER_HALF_WINDOW;
    let rodata_end_phys = core::ptr::addr_of!(rodata_end) as u64 - HIGHER_HALF_WINDOW;
    assert!(text_end_phys >= text_start_phys && rodata_end_phys >= rodata_start_phys);
    let read_only = [(text_start_phys, text_end_phys), (rodata_start_phys, rodata_end_phys)];
    let table_count = BASE_TABLE_COUNT + region.leaves;
    unsafe {
        let tables = core::slice::from_raw_parts_mut(
            (region.root + HIGHER_HALF_WINDOW) as *mut u64,
            table_count * ENTRIES_PER_TABLE,
        );
        pagetable::build_identity_tables(tables, region.root, region.mapped_2mib, &read_only)
            .unwrap_or_else(|error| panic!("cannot build the kernel page tables: {error:?}"));
        Cr3::write(
            PhysFrame::containing_address(PhysAddr::new(region.root)),
            Cr3Flags::empty(),
        );
        let (frame, _) = Cr3::read();
        let loaded = frame.start_address().as_u64();
        if loaded != region.root {
            panic!("CR3 holds {loaded:#x}, the kernel loaded {:#x}: the tables did not take", region.root);
        }
        Cr0::write(Cr0::read() | Cr0Flags::WRITE_PROTECT);
        if !Cr0::read().contains(Cr0Flags::WRITE_PROTECT) {
            panic!("CR0.WP did not take");
        }
        page_guard::set_tables(region.root, region.mapped_2mib);
        region.root
    }
}

struct X86_64Platform;

impl Platform for X86_64Platform {
    type Cpu = X86_64;
    type ElfArch = X86_64ElfArch;
    type PortIo = X86PortIo;
    type Algorithm = MlfqStrategy;
    type Memory = memory_guarded::GuardedMemory<page_guard::X86PageGuard>;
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
    let (mut memory_blocks, boot_facts) = if loader_magic == u64::from(system::boot_info::BOOT_INFO_MAGIC) {
        boot_info_memory_with_facts(
            loader_info as usize,
            core::ptr::addr_of!(kernel_phys_end) as usize,
        )
    } else {
        panic!("unknown boot magic: {loader_magic:#x}: the only supported loader is the RosX stage chain");
    };
    if let Err(dropped) = ensure_complete_memory_map(&boot_facts) {
        panic!("boot info dropped {dropped} regions; refusing an incomplete memory map");
    }
    let table_region = reserve_table_region(&mut memory_blocks);
    kernel::kernel::bootstrap(&memory_blocks, &MULTIPLEXED_OUTPUT);
    kprintln!("[KERNEL] Initializing");
    let tables_root = install_kernel_tables(table_region);
    page_guard::guard_boot_stack(core::ptr::addr_of!(boot_stack_guard) as usize);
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
    static text_start: u8;
    static text_end: u8;
    static rodata_start: u8;
    static rodata_end: u8;
    static boot_stack_guard: u8;
}
