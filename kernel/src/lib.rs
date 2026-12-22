#![cfg_attr(not(test), no_std)]
#![cfg_attr(all(not(test), target_os = "none"), feature(alloc_error_handler))]

extern crate alloc;

pub mod collections;
pub mod elf;
pub mod future;
pub(crate) mod grant_table;
pub mod handle;
pub mod ipc;
pub(crate) mod io_authority;
pub mod kernel;
pub(crate) mod kernel_cell;
pub(crate) mod kernel_ports;
pub(crate) mod irq_guard;
pub(crate) mod kernel_services;
pub mod kpiped;
pub mod kstatsd;
pub(crate) mod lifecycle;
pub mod memory;
pub mod once;
pub mod panic;
pub mod platform;
pub use platform::platform::Platform;
pub mod ports;
pub mod rom;
pub mod scheduler;
pub(crate) mod state;
pub mod syscall;
pub mod task;
pub(crate) mod task_manager;
pub mod task_stack;
