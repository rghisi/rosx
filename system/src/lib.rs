#![cfg_attr(not(test), no_std)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod args;
pub mod boot_disk;
pub mod boot_info;
pub mod syscall_numbers;
pub mod io;
pub mod ipc;
pub mod ipc_registry;
pub mod error;
pub mod exit;
pub mod irq;
pub mod kstats;
pub mod pipe;
#[cfg(feature = "alloc")]
pub mod rom;
pub mod waitset;

