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
pub const SIE_STIE: usize = 1 << 5;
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

macro_rules! supervisor_csr {
    ($read:ident, $write:ident, $csr:ident) => {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        pub fn $read() -> usize {
            let value: usize;
            unsafe {
                core::arch::asm!(concat!("csrr {0}, ", stringify!($csr)), out(reg) value);
            }
            value
        }

        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        pub fn $write(value: usize) {
            unsafe {
                core::arch::asm!(concat!("csrw ", stringify!($csr), ", {0}"), in(reg) value);
            }
        }
    };
}

supervisor_csr!(read_sstatus, write_sstatus, sstatus);
supervisor_csr!(read_sscratch, write_sscratch, sscratch);
supervisor_csr!(read_sepc, write_sepc, sepc);
supervisor_csr!(read_sip, write_sip, sip);
supervisor_csr!(read_sie, write_sie, sie);
supervisor_csr!(read_stvec, write_stvec, stvec);
supervisor_csr!(read_stimecmp, write_stimecmp, stimecmp);
supervisor_csr!(read_satp, write_satp, satp);

macro_rules! supervisor_csr_read {
    ($read:ident, $csr:ident) => {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        pub fn $read() -> usize {
            let value: usize;
            unsafe {
                core::arch::asm!(concat!("csrr {0}, ", stringify!($csr)), out(reg) value);
            }
            value
        }
    };
}

supervisor_csr_read!(read_scause, scause);
supervisor_csr_read!(read_stval, stval);

/// The free-running `time` CSR: the platform timebase counter the SBI timer
/// derives from. See docs/rationale/riscv-machine-seams.md.
///
/// # Safety
/// `time` is a read-only counter every hart exposes once the firmware has
/// delegated the counter; reading it cannot fault or block.
#[cfg(target_arch = "riscv64")]
pub fn read_time() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("csrr {0}, time", out(reg) value);
    }
    value
}

/// The free-running `time` CSR, widened for RV32's 32-bit counter: read
/// `timeh`, `time`, `timeh` again and retry when the halves disagree.
/// See docs/rationale/riscv-machine-seams.md.
///
/// # Safety
/// Read-only counters the firmware has delegated; reading cannot fault.
#[cfg(target_arch = "riscv32")]
pub fn read_time() -> u64 {
    loop {
        let high: u32;
        let low: u32;
        let high_again: u32;
        unsafe {
            core::arch::asm!("csrr {0}, timeh", out(reg) high);
            core::arch::asm!("csrr {0}, time", out(reg) low);
            core::arch::asm!("csrr {0}, timeh", out(reg) high_again);
        }
        if high == high_again {
            return ((high as u64) << 32) | low as u64;
        }
    }
}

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
