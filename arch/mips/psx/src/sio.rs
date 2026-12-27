use core::sync::atomic::{AtomicBool, Ordering};

const DATA: *mut u8 = 0x1f80_1050 as *mut u8;
const STAT: *mut u8 = 0x1f80_1054 as *mut u8;
const MODE: *mut u16 = 0x1f80_1058 as *mut u16;
const CTRL: *mut u16 = 0x1f80_105a as *mut u16;
const BAUD: *mut u16 = 0x1f80_105e as *mut u16;

const SR_TXRDY: u8 = 0x01;
const CR_TXEN: u16 = 0x0001;
const CR_DTR: u16 = 0x0002;
const CR_RXEN: u16 = 0x0004;
const CR_RTS: u16 = 0x0020;
const CR_RESET: u16 = 0x0040;

const RESET_SPINS: u32 = 1_000;
const TX_SPIN_LIMIT: u32 = 100_000;

static SIO_READY: AtomicBool = AtomicBool::new(false);

pub fn is_ready() -> bool {
    SIO_READY.load(Ordering::Relaxed)
}

/// Reset SIO1, then bring it up for the console: Raw mode at the default baud,
/// transmit and receive enabled with DTR and RTS asserted. Reset leaves the
/// transmit-ready flags set, so a DATA write reaches the emulator's SIO1 peer
/// directly. One unsafe block wraps the whole register sequence; every access
/// is device state. docs/rationale/mips-psx-machine-seams.md
pub fn init() {
    unsafe {
        CTRL.write_volatile(CR_RESET);
        for _ in 0..RESET_SPINS {
            core::hint::spin_loop();
        }
        MODE.write_volatile(0);
        BAUD.write_volatile(0);
        CTRL.write_volatile(CR_TXEN | CR_DTR | CR_RXEN | CR_RTS);
    }
    SIO_READY.store(true, Ordering::Relaxed);
}

/// Polling transmit for the console: wait, bounded, for the transmit-ready
/// flag and drop the byte on exhaustion, because an unbounded spin would wedge
/// an IF=0 kernel. In Raw mode the flag stays set after bring-up, so the wait
/// exits at once in the normal case. docs/rationale/mips-psx-machine-seams.md
pub fn write_str(s: &str) {
    for byte in s.bytes() {
        let mut ready = false;
        let mut spins = 0;
        unsafe {
            while spins <= TX_SPIN_LIMIT {
                if STAT.read_volatile() & SR_TXRDY != 0 {
                    ready = true;
                    break;
                }
                spins += 1;
                core::hint::spin_loop();
            }
            if ready {
                DATA.write_volatile(byte);
            }
        }
    }
}
