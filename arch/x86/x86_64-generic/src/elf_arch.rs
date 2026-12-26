use kernel::platform::elf::ElfArch;

const R_X86_64_RELATIVE: u64 = 8;

#[derive(Default)]
pub struct X86_64ElfArch;

impl ElfArch for X86_64ElfArch {
    /// The ELF loader guarantees `offset` lies within the loaded image at the
    /// RELA entry's target, so the one-word write below stays inside the image.
    /// See docs/rationale/elf64-relative-relocation.md.
    fn apply_relocation(&self, base: usize, offset: usize, info: u64, addend: i64) {
        if info & 0xffffffff == R_X86_64_RELATIVE {
            let patch_addr = (base + offset) as *mut u64;
            let value = (base as i64 + addend) as u64;
            unsafe {
                core::ptr::write(patch_addr, value);
            }
        }
    }

    fn image_loaded(&self, _base: usize, _len: usize) {}
}
