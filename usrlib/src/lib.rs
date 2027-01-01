#![cfg_attr(all(not(test), feature = "runtime"), feature(lang_items))]
#![cfg_attr(all(not(test), feature = "runtime"), allow(internal_features))]
#![cfg_attr(target_arch = "mips", feature(asm_experimental_arch))]
#![cfg_attr(not(test), no_std)]

extern crate alloc;

#[cfg(all(feature = "runtime", not(test)))]
mod runtime;
#[cfg(all(feature = "runtime", not(test)))]
pub use runtime::{args, argc, argv};
pub mod allocator;
pub mod out;
pub mod arch;
pub mod error;
pub mod exit;
pub mod handle;
pub mod help;
pub mod ipc;
pub mod io;
pub mod random;
pub mod rom;
pub mod stdio;
pub mod sync;
pub mod syscall;
mod input;
