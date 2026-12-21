#![no_main]
#![no_std]
#![feature(abi_x86_interrupt)]

extern crate alloc;

mod cpu;
mod elf_arch;
mod interrupts;

use kernel::Platform;
use kernel::platform::mmio::MmioRange;
use kernel::platform::portio::PortRange;
use kernel::scheduler::mlfq_strategy::MlfqStrategy;

struct X86_32Platform;

impl Platform for X86_32Platform {
    type Cpu = cpu::X86_32;
    type ElfArch = elf_arch::X86_32ElfArch;
    type PortIo = x86_generic::port::X86PortIo;
    type Algorithm = MlfqStrategy;
    const PORT_POOL: &'static [PortRange] = x86_generic::port::X86_PORT_POOL;
    const MMIO_POOL: &'static [MmioRange] = &[];
}

use core::panic::PanicInfo;
use kernel::platform::output::MultiplexOutput;
use kernel::memory::{MemoryBlock, MemoryBlocks};
use kernel::panic::handle_panic;

core::arch::global_asm!(include_str!("boot.S"));

static DEBUG_CONSOLE: x86_generic::debug_console::QemuDebugConsole = x86_generic::debug_console::QemuDebugConsole;
static VGA_OUTPUT: x86_generic::vga_buffer::VgaOutput = x86_generic::vga_buffer::VgaOutput;
static OUTPUTS: &[&dyn kernel::platform::output::KernelOutput] = &[&VGA_OUTPUT, &DEBUG_CONSOLE];
static MULTIPLEXED_OUTPUT: MultiplexOutput = MultiplexOutput::new(OUTPUTS);

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    handle_panic(info);
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main(loader_magic: u32, loader_info: u32) -> ! {
    x86_generic::vga_buffer::init(0);
    kernel::platform::output::setup_default_output(&MULTIPLEXED_OUTPUT);
    let memory_blocks = if loader_magic == system::boot_info::BOOT_INFO_MAGIC {
        boot_info_memory(loader_info as usize)
    } else {
        panic!("unknown boot magic: {loader_magic:#010x}: the only supported loader is the RosX stage chain");
    };
    kernel::kernel::bootstrap(&memory_blocks, &MULTIPLEXED_OUTPUT);
    kernel::kprintln!("[KERNEL] Initializing");

    let mut kernel = kernel::kernel::Kernel::new::<X86_32Platform>();
    kernel.setup();
    let initrd = boot_info_initrd(loader_info as usize);
    let files = kernel::rom::validate(initrd)
        .unwrap_or_else(|error| panic!("initrd is not a ROM image: {error:?}"));
    kernel::kprintln!(
        "[ROM] addr={:#x} size={} files={}",
        initrd.as_ptr() as usize,
        initrd.len(),
        files
    );
    kernel::rom::init(initrd);
    let _ = kernel.schedule_function("[K] Kstatsd", kernel::kstatsd::main, kernel::future::FutureOwner::Kernel);
    let _ = kernel.schedule_function("[K] Kpiped", kernel::kpiped::main, kernel::future::FutureOwner::Kernel);
    let init_elf = kernel::rom::program("init").unwrap_or_else(|| panic!("initrd carries no init"));
    let boot_plan = system::boot_plan::BootPlan::new()
        .service("rom:atad", ata_protocol::wire::SERVICE_NAME)
        .service("rom:blockd", block_protocol::manager::wire::SERVICE_NAME)
        .run("rom:attach", &["ATA"])
        .service("rom:vfsd", vfs_protocol::wire::SERVICE_NAME)
        .service("rom:inputd", input_protocol::wire::SERVICE_NAME)
        .service("rom:ps2d", input_protocol::wire::SOURCE_NAME_PS2KEYBOARD)
        .run("rom:mount", &["ata0d0p0", "/"])
        .conf("/init.cfg")
        .service("/srv/pcid", pci_protocol::wire::SERVICE_NAME)
        .service("/srv/ne2kd", "NE2K")
        .handoff("/bin/shell", &[])
        .handoff("rom:shell", &[]);
    if let Err(error) = kernel.load_elf_program("init", init_elf, boot_plan.encode(), kernel::future::FutureOwner::Kernel) {
        panic!("init ELF rejected: {error:?}");
    }
    kernel::kprintln!("[KERNEL] Starting");
    kernel.start();
    panic!("[KERNEL] Crashed spectacularly, should never reached here.");
}

unsafe extern "C" {
    static kernel_end: u8;
}

fn boot_info_initrd(address: usize) -> &'static [u8] {
    match unsafe {
        kernel::platform::bootinfo::initrd(address, system::boot_info::BootArch::X86_32)
    } {
        Ok(Some(slice)) => slice,
        Ok(None) => panic!("no initrd (INITRD.BIN missing on the boot volume)"),
        Err(error) => panic!("initrd refused: {error:?}"),
    }
}

fn boot_info_memory(address: usize) -> MemoryBlocks {
    let safe_start = core::ptr::addr_of!(kernel_end) as usize;
    let mut blocks = empty_blocks();
    match unsafe {
        kernel::platform::bootinfo::usable_blocks(
            address,
            system::boot_info::BootArch::X86_32,
            safe_start,
            &mut blocks,
        )
    } {
        Ok(facts) => {
            kernel::kprintln!(
                "[BOOTINFO] regions={} usable={:#x} blocks={} held={} clipped={} dropped={}",
                facts.regions, facts.usable_bytes, facts.accepted, facts.held, facts.clipped, facts.dropped
            );
            if facts.dropped > 0 {
                kernel::kprintln!(
                    "[BOOTINFO] warning: {} usable regions dropped for addressability or the {}-block cap",
                    facts.dropped, kernel::memory::MAX_MEMORY_BLOCKS
                );
            }
        }
        Err(error) => panic!("boot info at {address:#x} refused: {error:?}"),
    }
    blocks
}

fn empty_blocks() -> MemoryBlocks {
    MemoryBlocks {
        blocks: core::array::from_fn(|_| MemoryBlock::free(0, 0)),
        count: 0,
    }
}

