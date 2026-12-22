use kernel::platform::io::{IoRange, IoSpace};

pub const X86_PORT_POOL: &[IoRange] = &[
    IoRange::new(IoSpace::Port, 0x1F0, 0x8),
    IoRange::new(IoSpace::Port, 0x3F6, 0x1),
    IoRange::new(IoSpace::Port, 0x280, 0x180),
    IoRange::new(IoSpace::Port, 0xCF8, 0x8),
    IoRange::new(IoSpace::Port, 0xC000, 0x4000),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(entry: &IoRange, base: usize, len: usize) -> bool {
        entry.base <= base && base + len <= entry.base + entry.len
    }

    #[test]
    fn every_x86_pool_entry_names_the_port_space() {
        for entry in X86_PORT_POOL {
            assert_eq!(entry.space, IoSpace::Port, "{entry:?}");
        }
    }

    #[test]
    fn the_x86_pool_pins_its_exact_contents() {
        let pinned: &[IoRange] = &[
            IoRange::new(IoSpace::Port, 0x1F0, 0x8),
            IoRange::new(IoSpace::Port, 0x3F6, 0x1),
            IoRange::new(IoSpace::Port, 0x280, 0x180),
            IoRange::new(IoSpace::Port, 0xCF8, 0x8),
            IoRange::new(IoSpace::Port, 0xC000, 0x4000),
        ];
        assert_eq!(X86_PORT_POOL, pinned);
    }

    #[test]
    fn every_known_caller_span_is_covered_by_some_pool_entry() {
        let callers: &[IoRange] = &[
            IoRange::new(IoSpace::Port, 0x1F0, 0x8),
            IoRange::new(IoSpace::Port, 0x3F6, 0x1),
            IoRange::new(IoSpace::Port, 0x280, 0x20),
            IoRange::new(IoSpace::Port, 0x300, 0x20),
            IoRange::new(IoSpace::Port, 0xCF8, 0x8),
        ];
        for caller in callers {
            assert!(
                X86_PORT_POOL
                    .iter()
                    .any(|entry| covers(entry, caller.base, caller.len)),
                "{caller:?} is in no pool entry"
            );
        }
    }
}
