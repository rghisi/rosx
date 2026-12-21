#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), feature(alloc_error_handler))]

extern crate alloc;

pub mod collections;
pub mod elf;
pub mod future;
pub(crate) mod grant_table;
pub mod handle;
pub mod ipc;
pub mod kernel;
pub(crate) mod kernel_cell;
pub(crate) mod kernel_ports;
pub(crate) mod irq_guard;
pub(crate) mod kernel_services;
pub mod kstatsd;
pub(crate) mod lifecycle;
pub mod memory;
pub(crate) mod mmio_authority;
pub mod once;
pub mod panic;
pub mod platform;
pub use platform::platform::Platform;
pub(crate) mod port_authority;
pub mod ports;
pub mod rom;
pub mod scheduler;
pub(crate) mod state;
pub mod syscall;
pub mod task;
pub(crate) mod task_manager;
pub mod task_stack;
