use kernel::platform::elf::ElfArch;

const R_RISCV_RELATIVE: u64 = 3;

#[derive(Default)]
pub struct RiscvElfArch;

impl ElfArch for RiscvElfArch {
    fn apply_relocation(&self, base: usize, offset: usize, info: u64, addend: i64) {
        if info & 0xffffffff == R_RISCV_RELATIVE {
            let patch_addr = (base + offset) as *mut usize;
            let value = (base as i64 + addend) as usize;
            unsafe {
                core::ptr::write(patch_addr, value);
            }
        }
    }

    fn image_loaded(&self, _base: usize, _len: usize) {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        unsafe {
            core::arch::asm!("fence.i");
        }
    }
}
