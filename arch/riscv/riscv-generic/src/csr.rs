pub const SSTATUS: usize = 0x100;
pub const SSCRATCH: usize = 0x140;
pub const SEPC: usize = 0x141;
pub const SIP: usize = 0x144;
pub const SIE: usize = 0x104;
pub const STVEC: usize = 0x105;
pub const SCTIMECMP: usize = 0x14D;
pub const SATP: usize = 0x180;

pub const SSTATUS_SIE: usize = 1 << 1;
pub const SSTATUS_SPIE: usize = 1 << 5;
pub const SIE_SEIE: usize = 1 << 9;
pub const SIP_SSIP: usize = 1 << 1;
pub const SIP_STIP: usize = 1 << 5;

pub const SATP_MODE_BARE: usize = 0;

pub fn with_sie_set(mask: usize) -> usize {
    mask | SSTATUS_SIE
}

pub fn with_sie_clear(mask: usize) -> usize {
    mask & !SSTATUS_SIE
}

pub fn with_spie_set(mask: usize) -> usize {
    mask | SSTATUS_SPIE
}

pub fn sip_pending_software(mask: usize) -> bool {
    mask & SIP_SSIP != 0
}

pub fn sip_pending_timer(mask: usize) -> bool {
    mask & SIP_STIP != 0
}

/// One supervisor CSR pair. The CSR address is an instruction immediate, so
/// each accessor is generated per address; the M-mode CSRs are not reachable
/// from S-mode at all. See docs/rationale/riscv-machine-seams.md.
macro_rules! supervisor_csr {
    ($read:ident, $write:ident, $address:literal) => {
        #[cfg(target_arch = "riscv64")]
        pub fn $read() -> usize {
            let value: usize;
            unsafe {
                core::arch::asm!(concat!("csrr ", stringify!($address), ", {0}"), out(reg) value);
            }
            value
        }

        #[cfg(target_arch = "riscv64")]
        pub fn $write(value: usize) {
            unsafe {
                core::arch::asm!(concat!("csrw ", stringify!($address), ", {0}"), in(reg) value);
            }
        }
    };
}

supervisor_csr!(read_sstatus, write_sstatus, 0x100);
supervisor_csr!(read_sscratch, write_sscratch, 0x140);
supervisor_csr!(read_sepc, write_sepc, 0x141);
supervisor_csr!(read_sip, write_sip, 0x144);
supervisor_csr!(read_sie, write_sie, 0x104);
supervisor_csr!(read_stvec, write_stvec, 0x105);
supervisor_csr!(read_stimecmp, write_stimecmp, 0x14D);
supervisor_csr!(read_satp, write_satp, 0x180);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sie_helpers_touch_only_the_sie_bit() {
        assert_eq!(with_sie_set(0), SSTATUS_SIE);
        assert_eq!(with_sie_set(SSTATUS_SPIE), SSTATUS_SIE | SSTATUS_SPIE);
        assert_eq!(with_sie_clear(SSTATUS_SIE | SSTATUS_SPIE), SSTATUS_SPIE);
        assert_eq!(with_sie_clear(0), 0);
    }

    #[test]
    fn the_spie_helper_touches_only_the_spie_bit() {
        assert_eq!(with_spie_set(0), SSTATUS_SPIE);
        assert_eq!(with_spie_set(SSTATUS_SIE), SSTATUS_SIE | SSTATUS_SPIE);
    }

    #[test]
    fn the_sip_predicates_read_only_their_own_bits() {
        assert!(sip_pending_software(SIP_SSIP));
        assert!(!sip_pending_software(SIP_STIP));
        assert!(sip_pending_timer(SIP_STIP));
        assert!(!sip_pending_timer(SIP_SSIP));
    }

    #[test]
    fn the_csr_addresses_are_the_supervisor_set() {
        assert_eq!(SSTATUS, 0x100);
        assert_eq!(SSCRATCH, 0x140);
        assert_eq!(SEPC, 0x141);
        assert_eq!(SIP, 0x144);
        assert_eq!(SIE, 0x104);
        assert_eq!(STVEC, 0x105);
        assert_eq!(SCTIMECMP, 0x14D);
        assert_eq!(SATP, 0x180);
    }
}
