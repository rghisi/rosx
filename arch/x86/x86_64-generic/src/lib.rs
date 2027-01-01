#![cfg_attr(not(test), no_std)]

pub mod apic;
pub mod boot_info;
pub mod elf_arch;
pub mod interrupt_controller;
pub mod pagetable;
