use kernel::platform::elf::ElfArch;

#[derive(Default)]
pub struct PsxElfArch;

impl ElfArch for PsxElfArch {
    fn apply_relocation(&self, _base: usize, _offset: usize, _info: u64, _addend: i64) {
        panic!("psx: ELF relocation arrives with M3 (R_MIPS_REL32 and the local GOT rebase)");
    }

    fn image_loaded(&self, _base: usize, _len: usize) {}
}
