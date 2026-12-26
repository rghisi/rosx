use kernel::kprintln;
use kernel::memory::{MemoryBlock, MemoryBlocks};
use system::boot_info::BootArch;

pub fn boot_info_initrd(address: usize) -> &'static [u8] {
    match unsafe { kernel::platform::bootinfo::initrd(address, BootArch::X86_64) } {
        Ok(Some(slice)) => slice,
        Ok(None) => panic!("no initrd (INITRD.BIN missing on the boot volume)"),
        Err(error) => panic!("initrd refused: {error:?}"),
    }
}

pub fn boot_info_memory(address: usize, kernel_end: usize) -> MemoryBlocks {
    let mut blocks = empty_blocks();
    match unsafe {
        kernel::platform::bootinfo::usable_blocks(
            address,
            BootArch::X86_64,
            kernel_end,
            &mut blocks,
        )
    } {
        Ok(facts) => {
            kprintln!(
                "[BOOTINFO] regions={} usable={:#x} blocks={} held={} clipped={} dropped={}",
                facts.regions, facts.usable_bytes, facts.accepted, facts.held, facts.clipped, facts.dropped
            );
            if facts.dropped > 0 {
                kprintln!(
                    "[BOOTINFO] warning: {} usable regions dropped for addressability or the {}-block cap",
                    facts.dropped, kernel::memory::MAX_MEMORY_BLOCKS
                );
            }
        }
        Err(error) => panic!("boot info at {address:#x} refused: {error:?}"),
    }
    blocks
}

fn empty_blocks() -> MemoryBlocks {
    MemoryBlocks {
        blocks: core::array::from_fn(|_| MemoryBlock::free(0, 0)),
        count: 0,
    }
}
