#[cfg(target_arch = "x86_64")]
#[path = "x86_64.rs"]
mod implementation;

#[cfg(target_arch = "x86")]
#[path = "x86_32.rs"]
mod implementation;

#[cfg(target_arch = "riscv64")]
#[path = "riscv64.rs"]
mod implementation;

#[cfg(target_arch = "riscv32")]
#[path = "riscv32.rs"]
mod implementation;

#[cfg(target_arch = "mips")]
#[path = "mips.rs"]
mod implementation;

pub use implementation::raw_syscall;
