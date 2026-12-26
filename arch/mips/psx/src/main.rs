#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]

use core::panic::PanicInfo;

core::arch::global_asm!(include_str!("boot.S"));

const RAM_SIZE_REG: usize = 0x1f80_1060;
const DEBUG_PORT: usize = 0x1f80_2080;
const EXIT_PORT: usize = 0x1f80_2082;
const RAM_BASE: usize = 0x8000_0000;
const RAM_WINDOW: usize = 8 * 1024 * 1024;

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    put_str("ROSX-PSX panic at line ");
    match info.location() {
        Some(location) => put_dec(location.line() as u32),
        None => put_str("?"),
    }
    put_str("\n");
    exit(0xdd);
}

#[unsafe(no_mangle)]
extern "C" fn kernel_main() -> ! {
    let ram = probe_ram();
    put_str("ROSX-PSX boot\n");
    put_str("RAM ");
    put_dec((ram / (1024 * 1024)) as u32);
    put_str(" MiB\n");
    exit(0);
}

/// Ask the emulator for the largest RAM the machine may present, then size
/// RAM by aliasing: a write above the real size lands back at the base.
/// The probe saves and restores every word it touches; a hit at `step`
/// names the size, and no hit is the emulator's maximum, whose size is
/// only ever 2 MiB or the window. See docs/rationale/mips-psx-machine-seams.md.
fn probe_ram() -> usize {
    const SENTINEL_A: u32 = 0x5a5a_0001;
    const SENTINEL_B: u32 = 0x5a5a_0002;
    unsafe {
        (RAM_SIZE_REG as *mut u32).write_volatile(0x0000_0f00);
        let base = RAM_BASE as *mut u32;
        let saved_base = base.read_volatile();
        base.write_volatile(SENTINEL_A);
        for step in [RAM_WINDOW / 4, RAM_WINDOW / 2] {
            let probe = (RAM_BASE + step) as *mut u32;
            let saved = probe.read_volatile();
            probe.write_volatile(SENTINEL_B);
            let aliased = base.read_volatile() == SENTINEL_B;
            probe.write_volatile(saved);
            if aliased {
                base.write_volatile(saved_base);
                return step;
            }
        }
        base.write_volatile(saved_base);
        RAM_WINDOW
    }
}

/// One byte to the emulator's debug port: line-buffered, flushed on '\n',
/// and a partial line is lost when the guest exits — verdicts end with '\n'.
/// See docs/rationale/mips-psx-machine-seams.md.
///
/// # Safety
/// The address is the pinned emulator's console port; nothing else maps it.
unsafe fn put_byte(b: u8) {
    unsafe {
        (DEBUG_PORT as *mut u8).write_volatile(b);
    }
}

fn put_str(s: &str) {
    for b in s.bytes() {
        unsafe { put_byte(b) };
    }
}

fn put_dec(v: u32) {
    let mut buf = [0u8; 10];
    let mut n = v;
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    put_str(core::str::from_utf8(&buf[i..]).unwrap());
}

fn exit(code: u16) -> ! {
    unsafe {
        (EXIT_PORT as *mut u16).write_volatile(code);
    }
    loop {
        core::hint::spin_loop();
    }
}
