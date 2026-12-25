#![no_main]
#![no_std]

extern crate alloc;

use core::panic::PanicInfo;
use kernel::kprintln;
use kernel::memory::{BlockUse, MemoryBlock, MemoryBlocks};
use kernel::platform::output::KernelOutput;
use riscv_generic::fdt::{self, MemoryRegion};

core::arch::global_asm!(include_str!("boot.S"));

struct SbiConsole;

impl KernelOutput for SbiConsole {
    fn write_str(&self, s: &str) {
        for byte in s.bytes() {
            let _ = riscv_generic::sbi::console_putchar(byte);
        }
    }
}

static OUTPUT: SbiConsole = SbiConsole;

#[cfg_attr(not(test), panic_handler)]
fn panic(info: &PanicInfo) -> ! {
    kernel::panic::handle_panic(info);
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main(hartid: usize, fdt_ptr: usize) -> ! {
    kernel::platform::output::setup_default_output(&OUTPUT);
    let blob = fdt_blob(fdt_ptr);
    let tree = fdt::parse(blob).unwrap_or_else(|error| {
        panic!("hart {hartid}: the FDT at {fdt_ptr:#x} was rejected: {error:?}")
    });
    let blocks = memory_blocks(&tree);
    kernel::kernel::bootstrap(&blocks, &OUTPUT);
    kprintln!("[KERNEL] Initializing");
    let initrd = tree
        .initrd()
        .unwrap_or_else(|| panic!("the FDT carries no initrd window"));
    let rom = unsafe { window_at(initrd.start, initrd.size) };
    let files = kernel::rom::validate(rom)
        .unwrap_or_else(|error| panic!("initrd is not a ROM image: {error:?}"));
    kprintln!(
        "[ROM] addr={:#x} size={} files={}",
        initrd.start,
        initrd.size,
        files
    );
    let _ = riscv_generic::sbi::shutdown();
    panic!("[KERNEL] the firmware refused to shutdown");
}

unsafe extern "C" {
    static kernel_phys_end: u8;
}

const MAX_RESERVED_REGIONS: usize = 16;

/// A raw window of flat physical RAM the firmware holds for the reader:
/// the FDT at a1 until the boot parses it, the initrd until `RomRelease`.
/// See docs/rationale/riscv-machine-seams.md.
///
/// # Safety
/// Callers take `start`/`len` from the FDT; the firmware never reclaims them.
unsafe fn window_at(start: u64, len: u64) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(start as *const u8, len as usize) }
}

fn fdt_blob(fdt_ptr: usize) -> &'static [u8] {
    let header = unsafe { window_at(fdt_ptr as u64, 8) };
    let size = fdt::declared_totalsize(header)
        .unwrap_or_else(|| panic!("the FDT header at {fdt_ptr:#x} is too short"));
    unsafe { window_at(fdt_ptr as u64, size as u64) }
}

fn memory_blocks(tree: &fdt::DeviceTree<'_>) -> MemoryBlocks {
    let memory = tree
        .memory()
        .unwrap_or_else(|| panic!("the FDT carries no memory region"));
    let top = memory.start as usize + memory.size as usize;
    let image_end = core::ptr::addr_of!(kernel_phys_end) as usize;
    let cursor = image_end.max(memory.start as usize);
    let mut blocks = empty_blocks();
    let initrd = tree.initrd();
    if let Some(initrd) = initrd {
        push_held(&mut blocks, initrd.start, initrd.size);
    }
    let mut reserved: [MemoryRegion; MAX_RESERVED_REGIONS] =
        [MemoryRegion { start: 0, size: 0 }; MAX_RESERVED_REGIONS];
    let mut reserved_count = 0;
    if let Some(initrd) = initrd {
        reserved[reserved_count] = MemoryRegion {
            start: initrd.start,
            size: initrd.size,
        };
        reserved_count += 1;
    }
    for region in tree.reserved() {
        if (region.start as usize) >= top || region.size == 0 {
            continue;
        }
        if reserved_count == reserved.len() {
            panic!("the FDT needs more than {} reserved regions", reserved.len());
        }
        reserved[reserved_count] = *region;
        reserved_count += 1;
    }
    reserved[..reserved_count].sort_unstable_by_key(|region| region.start);
    let mut spans = [(0, 0); MAX_RESERVED_REGIONS + 2];
    let span_count =
        riscv_generic::memmap::free_spans(top, cursor, &reserved[..reserved_count], &mut spans);
    if span_count == spans.len() {
        panic!(
            "the memory map needs more than {} free spans",
            MAX_RESERVED_REGIONS + 1
        );
    }
    for &(start, size) in &spans[..span_count] {
        push_free(&mut blocks, start, size);
    }
    blocks
}

fn push_free(blocks: &mut MemoryBlocks, start: usize, size: usize) {
    let block = MemoryBlock::free(start, size);
    push(blocks, block);
}

fn push_held(blocks: &mut MemoryBlocks, start: u64, size: u64) {
    push(
        blocks,
        MemoryBlock {
            start: start as usize,
            size: size as usize,
            use_: BlockUse::Held,
        },
    );
}

fn push(blocks: &mut MemoryBlocks, block: MemoryBlock) {
    if blocks.count >= kernel::memory::MAX_MEMORY_BLOCKS {
        panic!("the FDT needs more than {} memory blocks", kernel::memory::MAX_MEMORY_BLOCKS);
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
