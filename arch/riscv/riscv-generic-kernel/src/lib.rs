#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod boot;
pub mod clock;
pub mod elf_arch;
pub mod interrupt_controller;
pub mod virt;

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub mod cpu;
#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub mod timer;
#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub mod trap;
