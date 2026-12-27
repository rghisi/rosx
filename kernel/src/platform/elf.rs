use crate::elf::ElfError;

pub trait ElfArch {
    fn apply_relocation(&self, base: usize, offset: usize, info: u64, addend: i64);

    fn image_loaded(&self, base: usize, len: usize);

    fn fixup_dynamic(
        &self,
        _image: &mut [u8],
        _base: usize,
        _dynamic_offset: usize,
        _dynamic_size: usize,
    ) -> Result<(), ElfError> {
        Ok(())
    }
}
