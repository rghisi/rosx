use riscv_generic_kernel::interrupt_controller::PlicController;
use riscv_generic_kernel::virt::{PLIC, S_CONTEXT};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kernel::kernel::{kernel, request_resched};
use kernel::platform::interrupt;
use kernel::syscall::handle_syscall;
use riscv_generic::csr::{
    read_scause, read_sepc, read_sie, read_stval, read_time, write_sie, SIE_SEIE, SIE_STIE,
};
use riscv_generic::plic::Plic;
use riscv_generic::tick;

const TICK_RATE_HZ: u32 = 100;
const MS_PER_TICK: u64 = 10;
const TIMER_IRQ: u32 = 0;
const CAUSE_EBREAK: usize = 3;
const CAUSE_S_TIMER: usize = 0x8000_0005;
const CAUSE_S_EXTERNAL: usize = 0x8000_0009;

static SYSTEM_TIME_HIGH: AtomicU32 = AtomicU32::new(0);
static SYSTEM_TIME_LOW: AtomicU32 = AtomicU32::new(0);
static TIMEBASE_HZ: AtomicU32 = AtomicU32::new(0);
static NEXT_DEADLINE_HIGH: AtomicU32 = AtomicU32::new(0);
static NEXT_DEADLINE_LOW: AtomicU32 = AtomicU32::new(0);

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

fn store_deadline(value: u64) {
    NEXT_DEADLINE_LOW.store(value as u32, Relaxed);
    NEXT_DEADLINE_HIGH.store((value >> 32) as u32, Relaxed);
}

pub fn init(timebase_hz: u64) {
    TIMEBASE_HZ.store(timebase_hz as u32, Relaxed);
    interrupt::install::<PlicController>();
    let _ = interrupt::register_handler(TIMER_IRQ, timer_handler);
}

pub fn enable_timer() {
    write_sie(read_sie() | SIE_STIE | SIE_SEIE);
    let next = read_time().wrapping_add(tick_delta());
    store_deadline(next);
    let _ = riscv_generic::sbi::set_timer(next);
}

fn tick_delta() -> u64 {
    let timebase = TIMEBASE_HZ.load(Relaxed) as u64;
    let delta = timebase / TICK_RATE_HZ as u64;
    if delta == 0 {
        panic!("the FDT timebase {timebase} is too small for a {TICK_RATE_HZ} Hz tick");
    }
    delta
}

fn arm_timer() {
    let now = read_time();
    let next = tick::wrapping_add(
        NEXT_DEADLINE_HIGH.load(Relaxed),
        NEXT_DEADLINE_LOW.load(Relaxed),
        tick_delta(),
    );
    let (now_high, now_low) = ((now >> 32) as u32, now as u32);
    let deadline = if tick::le(next.0, next.1, now_high, now_low) {
        now.wrapping_add(tick_delta())
    } else {
        ((next.0 as u64) << 32) | next.1 as u64
    };
    store_deadline(deadline);
    let _ = riscv_generic::sbi::set_timer(deadline);
}

fn timer_handler(_irq: u32) {
    let high = SYSTEM_TIME_HIGH.load(Relaxed);
    let low = SYSTEM_TIME_LOW.load(Relaxed);
    let (next_high, next_low) = tick::wrapping_add(high, low, MS_PER_TICK);
    SYSTEM_TIME_LOW.store(next_low, Relaxed);
    SYSTEM_TIME_HIGH.store(next_high, Relaxed);
    request_resched();
}

#[repr(C)]
struct TrapFrame([usize; 32]);

impl TrapFrame {
    const A0: usize = 8;
    const A1: usize = 9;
    const A2: usize = 10;
    const A3: usize = 11;
    const A7: usize = 15;
    const SEPC: usize = 31;

    fn get(&self, slot: usize) -> usize {
        self.0[slot]
    }

    fn set(&mut self, slot: usize, value: usize) {
        self.0[slot] = value;
    }
}

#[unsafe(no_mangle)]
extern "C" fn trap_dispatch(frame: *mut TrapFrame) {
    let frame = unsafe { &mut *frame };
    let scause = read_scause();
    match scause {
        CAUSE_EBREAK => {
            let result = handle_syscall(frame.get(TrapFrame::A7), frame.get(TrapFrame::A0), frame.get(TrapFrame::A1), frame.get(TrapFrame::A2), frame.get(TrapFrame::A3));
            frame.set(TrapFrame::A0, result);
            let sepc = frame.get(TrapFrame::SEPC);
            let instruction = unsafe { core::ptr::read_unaligned(sepc as *const u32) };
            let length = if instruction & 3 == 3 { 4 } else { 2 };
            frame.set(TrapFrame::SEPC, sepc + length);
            kernel().maybe_resched();
        }
        CAUSE_S_TIMER => {
            interrupt::dispatch_irq(TIMER_IRQ);
            arm_timer();
            kernel().maybe_resched();
        }
        CAUSE_S_EXTERNAL => {
            let plic = unsafe { Plic::new(PLIC) };
            if let Ok(source) = plic.claim(S_CONTEXT) {
                if source != 0 {
                    interrupt::dispatch_irq(source);
                }
            }
        }
        _ => {
            panic!(
                "trap scause={scause:#x} sepc={:#x} stval={:#x}",
                read_sepc(),
                read_stval()
            );
        }
    }
}
