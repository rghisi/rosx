use kernel::platform::elf::ElfArch;

const R_RISCV_RELATIVE: u64 = 3;

#[derive(Default)]
pub struct Riscv64ElfArch;

impl ElfArch for Riscv64ElfArch {
    fn apply_relocation(&self, base: usize, offset: usize, info: u64, addend: i64) {
        if info & 0xffffffff == R_RISCV_RELATIVE {
            let patch_addr = (base + offset) as *mut u64;
            let value = (base as i64 + addend) as u64;
            unsafe {
                core::ptr::write(patch_addr, value);
            }
        }
    }

    fn image_loaded(&self, _base: usize, _len: usize) {
        unsafe {
            core::arch::asm!("fence.i");
        }
    }
}
