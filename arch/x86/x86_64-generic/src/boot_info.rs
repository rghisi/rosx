use kernel::kprintln;
use kernel::memory::{MemoryBlock, MemoryBlocks};
use kernel::platform::bootinfo::MemoryMapFacts;
use system::boot_info::BootArch;

pub fn boot_info_initrd(address: usize) -> &'static [u8] {
    match unsafe { kernel::platform::bootinfo::initrd(address, BootArch::X86_64) } {
        Ok(Some(slice)) => slice,
        Ok(None) => panic!("no initrd (INITRD.BIN missing on the boot volume)"),
        Err(error) => panic!("initrd refused: {error:?}"),
    }
}

pub fn boot_info_memory(address: usize, kernel_end: usize) -> MemoryBlocks {
    boot_info_memory_with_facts(address, kernel_end).0
}

/// Validates and decodes the frozen boot-info map through the existing unsafe consumer.
/// See docs/rationale/x86-bootinfo-consumer.md.
pub fn boot_info_memory_with_facts(
    address: usize,
    kernel_end: usize,
) -> (MemoryBlocks, MemoryMapFacts) {
    let mut blocks = empty_blocks();
    let facts = match unsafe {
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
            facts
        }
        Err(error) => panic!("boot info at {address:#x} refused: {error:?}"),
    };
    (blocks, facts)
}

pub fn ensure_complete_memory_map(facts: &MemoryMapFacts) -> Result<(), usize> {
    if facts.dropped == 0 {
        Ok(())
    } else {
        Err(facts.dropped)
    }
}

fn empty_blocks() -> MemoryBlocks {
    MemoryBlocks {
        blocks: core::array::from_fn(|_| MemoryBlock::free(0, 0)),
        count: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(dropped: usize) -> MemoryMapFacts {
        MemoryMapFacts {
            regions: 0,
            usable_bytes: 0,
            accepted: 0,
            held: 0,
            clipped: 0,
            dropped,
        }
    }

    #[test]
    fn a_complete_map_is_accepted() {
        assert_eq!(ensure_complete_memory_map(&facts(0)), Ok(()));
    }

    #[test]
    fn a_dropped_region_is_rejected() {
        assert_eq!(ensure_complete_memory_map(&facts(1)), Err(1));
    }
}
