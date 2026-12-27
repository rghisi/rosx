#![no_main]
#![no_std]

mod interrupts;

use riscv_generic_kernel::boot;
use riscv_generic_kernel::cpu::RiscvCpu;
use riscv_generic_kernel::elf_arch::RiscvElfArch;
use core::panic::PanicInfo;
use kernel::platform::io::{IoRange, IoSpace};
use kernel::platform::portio::NoPortIo;
use kernel::scheduler::mlfq_strategy::MlfqStrategy;
use kernel::Platform;

core::arch::global_asm!(include_str!("boot.S"));
core::arch::global_asm!(include_str!("context_switching.S"));
core::arch::global_asm!(include_str!("trap.S"));

struct Riscv32Platform;

impl Platform for Riscv32Platform {
    type Cpu = RiscvCpu;
    type ElfArch = RiscvElfArch;
    type PortIo = NoPortIo;
    type Algorithm = MlfqStrategy;
    type Memory = memory_flat::FlatMemory;
    const IO_POOL: &'static [IoRange] =
        &[IoRange::new(
            IoSpace::Memory,
            riscv_generic_kernel::virt::UART0,
            riscv_generic_kernel::virt::UART0_LEN,
        )];
}

#[cfg_attr(not(test), panic_handler)]
fn panic(info: &PanicInfo) -> ! {
    kernel::panic::handle_panic(info);
}

unsafe extern "C" {
    static kernel_phys_end: u8;
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main(hartid: usize, fdt_ptr: usize) -> ! {
    let image_end = core::ptr::addr_of!(kernel_phys_end) as usize;
    boot::kernel_main::<Riscv32Platform>(interrupts::init, image_end, hartid, fdt_ptr)
}
