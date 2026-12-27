use crate::interrupt_controller::PsxInterruptController;
use crate::virt::{
    CAUSE_BD, EXC_COP_USABLE, EXC_INTERRUPT, EXC_SYSCALL, I_MASK, I_STAT, ISTAT_RCNT2,
    MS_PER_TICK, RCNT2_MODE, RCNT2_MODE_ONE_SHOT, RCNT2_MODE_REGENERATE, RCNT2_PERIOD,
    RCNT2_TARGET, STATUS_IE_SHIFTED, TICK_IRQ,
};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use kernel::kernel::{kernel, request_resched};
use kernel::platform::interrupt;
use kernel::syscall::handle_syscall;
use psx::llsc::{self, LlSc};

static SYSTEM_TIME_HIGH: AtomicU32 = AtomicU32::new(0);
static SYSTEM_TIME_LOW: AtomicU32 = AtomicU32::new(0);
static ISTAT_KEEP: AtomicBool = AtomicBool::new(false);
#[unsafe(no_mangle)]
static LLSC_LINK: AtomicUsize = AtomicUsize::new(usize::MAX);

pub(crate) fn system_time_ms() -> u64 {
    loop {
        let high = SYSTEM_TIME_HIGH.load(Relaxed);
        let low = SYSTEM_TIME_LOW.load(Relaxed);
        let high_again = SYSTEM_TIME_HIGH.load(Relaxed);
        if high == high_again {
            return ((high as u64) << 32) | low as u64;
        }
    }
}

/// Frame layout and dispatch pinned in
/// docs/rationale/mips-psx-machine-seams.md.
///
/// # Safety
/// `frame` is the 37-word trap frame `exc_handler` built on the
/// interrupted task's stack.
#[unsafe(no_mangle)]
extern "C" fn exc_dispatch(frame: *mut TrapFrame) {
    let frame = unsafe { &mut *frame };
    let cause = frame.get(TrapFrame::CAUSE);
    let cause_word = cause as u32;
    let exc = (cause_word >> 2) & 0x1f;
    if cause & CAUSE_BD as usize != 0 && exc != EXC_INTERRUPT {
        panic!("psx: fault in a branch delay slot, cause={cause:#x}");
    }
    let ce = (cause_word >> 28) & 0xf;
    if exc != EXC_COP_USABLE || ce != 0 {
        LLSC_LINK.store(usize::MAX, Relaxed);
    }
    match exc {
        EXC_INTERRUPT => {
            let istat = unsafe { (I_STAT as *const u32).read_volatile() };
            let masked = unsafe { (I_MASK as *const u32).read_volatile() };
            for line in 0..16 {
                if istat & masked & (1 << line) != 0 {
                    interrupt::dispatch_irq(line);
                }
            }
            kernel().maybe_resched();
        }
        EXC_SYSCALL => {
            let number = frame.get(TrapFrame::V0);
            let arg1 = frame.get(TrapFrame::A0);
            let arg2 = frame.get(TrapFrame::A1);
            let arg3 = frame.get(TrapFrame::A2);
            let arg4 = frame.get(TrapFrame::A3);
            let result = handle_syscall(number, arg1, arg2, arg3, arg4);
            frame.set(TrapFrame::V0, result);
            frame.set(TrapFrame::EPC, frame.get(TrapFrame::EPC) + 4);
            frame.set(
                TrapFrame::STATUS,
                frame.get(TrapFrame::STATUS) | STATUS_IE_SHIFTED as usize,
            );
            kernel().maybe_resched();
        }
        EXC_COP_USABLE if ce == 0 => handle_llsc(frame),
        other => {
            panic!(
                "psx: exception code {other} at epc={:#x}",
                frame.get(TrapFrame::EPC)
            );
        }
    }
}

/// Emulates `ll`/`sc` with one link flag that every other exception and
/// every context switch clears; the words live in flat kernel-mapped memory.
/// docs/rationale/mips-psx-machine-seams.md
///
/// # Safety
/// Only from `exc_dispatch`, for a cop-0 trap whose EPC names the ll/sc.
fn handle_llsc(frame: &mut TrapFrame) {
    let epc = frame.get(TrapFrame::EPC);
    let word = unsafe { (epc as *const u32).read_unaligned() };
    match llsc::classify(word) {
        LlSc::LoadLinked { rt, rs, offset } => {
            let address = frame.read_reg(rs as usize).wrapping_add(offset as usize);
            let value = unsafe { (address as *const u32).read_unaligned() };
            frame.write_reg(rt as usize, value as usize);
            LLSC_LINK.store(address, Relaxed);
        }
        LlSc::StoreConditional { rt, rs, offset } => {
            let address = frame.read_reg(rs as usize).wrapping_add(offset as usize);
            let held = LLSC_LINK.load(Relaxed) == address;
            LLSC_LINK.store(usize::MAX, Relaxed);
            if held {
                let value = frame.read_reg(rt as usize);
                unsafe { (address as *mut u32).write_unaligned(value as u32) };
                frame.write_reg(rt as usize, 1);
            } else {
                frame.write_reg(rt as usize, 0);
            }
        }
        LlSc::Neither => {
            panic!("psx: coprocessor-unusable trap on instruction {word:#010x} at epc={epc:#x}")
        }
    }
    frame.set(TrapFrame::EPC, epc + 4);
}

#[repr(C)]
struct TrapFrame([usize; 37]);

impl TrapFrame {
    const V0: usize = 2;
    const A0: usize = 4;
    const A1: usize = 5;
    const A2: usize = 6;
    const A3: usize = 7;
    const CAUSE: usize = 34;
    const EPC: usize = 35;
    const STATUS: usize = 36;
    const FRAME_BYTES: usize = 148;

    fn get(&self, slot: usize) -> usize {
        self.0[slot]
    }

    fn set(&mut self, slot: usize, value: usize) {
        self.0[slot] = value;
    }

    fn read_reg(&self, index: usize) -> usize {
        match index {
            0 => 0,
            26 | 27 => panic!("psx: ${index} is kernel scratch and has no frame slot"),
            29 => core::ptr::addr_of!(self.0) as usize + Self::FRAME_BYTES,
            1..=25 | 28 | 30 | 31 => self.0[index],
            _ => panic!("psx: register {index} is not a MIPS I register"),
        }
    }

    fn write_reg(&mut self, index: usize, value: usize) {
        match index {
            0 => {}
            26 | 27 | 29 => panic!("psx: ${index} has no writable frame slot"),
            1..=25 | 28 | 30 | 31 => self.0[index] = value,
            _ => panic!("psx: register {index} is not a MIPS I register"),
        }
    }
}

pub fn init() {
    ISTAT_KEEP.store(calibrate_istat(), Relaxed);
    interrupt::install::<PsxInterruptController>();
    let _ = interrupt::register_handler(TICK_IRQ, tick_handler);
}

pub fn enable_tick() {
    unsafe {
        (RCNT2_MODE as *mut u16).write_volatile(0);
        (RCNT2_TARGET as *mut u16).write_volatile(RCNT2_PERIOD);
        (RCNT2_MODE as *mut u16).write_volatile(RCNT2_MODE_REGENERATE);
    }
    let _ = interrupt::unmask(TICK_IRQ);
}

/// I_STAT clear semantics are settled by this probe, once, at boot;
/// docs/rationale/mips-psx-machine-seams.md.
///
/// # Safety
/// Runs before any interrupt is enabled; the counter returns to its
/// production mode before returning.
fn calibrate_istat() -> bool {
    unsafe {
        (RCNT2_MODE as *mut u16).write_volatile(0);
        (RCNT2_TARGET as *mut u16).write_volatile(RCNT2_PERIOD);
        (RCNT2_MODE as *mut u16).write_volatile(RCNT2_MODE_ONE_SHOT);
        let mut budget: u64 = 300_000_000;
        loop {
            if (I_STAT as *const u32).read_volatile() & ISTAT_RCNT2 != 0 {
                break;
            }
            budget -= 1;
            if budget == 0 {
                panic!("psx: root counter 2 never set its I_STAT bit");
            }
            core::hint::spin_loop();
        }
        (I_STAT as *mut u32).write_volatile(ISTAT_RCNT2);
        let keep = (I_STAT as *const u32).read_volatile() & ISTAT_RCNT2 != 0;
        (I_STAT as *mut u32).write_volatile(if keep { !ISTAT_RCNT2 } else { ISTAT_RCNT2 });
        keep
    }
}

pub(crate) fn clear_istat_bit(irq: u32) {
    let bit = 1 << irq;
    let keep = ISTAT_KEEP.load(Relaxed);
    unsafe {
        (I_STAT as *mut u32).write_volatile(if keep { !bit } else { bit });
    }
}

fn tick_handler(_irq: u32) {
    let n = TICK_COUNT.fetch_add(1, Relaxed) + 1;
    let high = SYSTEM_TIME_HIGH.load(Relaxed);
    let low = SYSTEM_TIME_LOW.load(Relaxed);
    let (sum, carry) = low.overflowing_add(MS_PER_TICK);
    SYSTEM_TIME_LOW.store(sum, Relaxed);
    SYSTEM_TIME_HIGH.store(high.wrapping_add(carry as u32), Relaxed);
    if n % 500 == 0 {
        kernel::kprintln!(
            "[TICKS] tick #{n}, scheduler time {} ms",
            ((high as u64) << 32 | low as u64) + MS_PER_TICK as u64
        );
    }
    request_resched();
}

static TICK_COUNT: AtomicU32 = AtomicU32::new(0);
