use kernel::elf::ElfError;
use kernel::platform::elf::ElfArch;
use psx::got::{self, GotError};

const R_MIPS_REL32: u64 = 3;

#[derive(Default)]
pub struct PsxElfArch;

impl ElfArch for PsxElfArch {
    /// Writes `addend + base` into the relocated word. The kernel's REL path
    /// hands over the implicit addend — the word's current value — and the
    /// slot lives at `base + offset` inside the loaded image; the pointer is
    /// the image the loader just wrote, and the bounds were checked by the
    /// kernel before the call. See `docs/rationale/mips-psx-machine-seams.md`.
    fn apply_relocation(&self, base: usize, offset: usize, info: u64, addend: i64) {
        if info & 0xff != R_MIPS_REL32 {
            panic!("psx: relocation type {} is not R_MIPS_REL32", info & 0xff);
        }
        let patched = (addend as u32).wrapping_add(base as u32);
        let slot = (base + offset) as *mut u32;
        unsafe {
            slot.write_unaligned(patched);
        }
    }

    fn image_loaded(&self, _base: usize, _len: usize) {}

    fn fixup_dynamic(
        &self,
        image: &mut [u8],
        base: usize,
        dynamic_offset: usize,
        dynamic_size: usize,
    ) -> Result<(), ElfError> {
        match got::rebase(image, base, dynamic_offset, dynamic_size) {
            Ok(()) => Ok(()),
            Err(GotError::Malformed) => Err(ElfError::MalformedSegment),
            Err(GotError::GlobalGot) => Err(ElfError::UnsupportedGlobalGot),
        }
    }
}
