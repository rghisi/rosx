use riscv_generic_kernel::interrupt_controller::PlicController;
use riscv_generic_kernel::virt::{PLIC, S_CONTEXT};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use kernel::kernel::{kernel, request_resched};
use kernel::platform::interrupt;
use kernel::syscall::handle_syscall;
use riscv_generic::csr::{
    read_scause, read_sepc, read_sie, read_stval, read_time, write_sie, SIE_SEIE,
    SIE_STIE,
};
use riscv_generic::plic::Plic;

const TICK_RATE_HZ: u64 = 100;
const MS_PER_TICK: u64 = 10;
const TIMER_IRQ: u32 = 0;
const CAUSE_EBREAK: usize = 3;
const CAUSE_S_TIMER: usize = 0x8000_0000_0000_0005;
const CAUSE_S_EXTERNAL: usize = 0x8000_0000_0000_0009;

pub(crate) static SYSTEM_TIME_MS: AtomicU64 = AtomicU64::new(0);
static TIMEBASE_HZ: AtomicU64 = AtomicU64::new(0);
static NEXT_DEADLINE: AtomicU64 = AtomicU64::new(0);

pub fn init(timebase_hz: u64) {
    TIMEBASE_HZ.store(timebase_hz, Relaxed);
    interrupt::install::<PlicController>();
    let _ = interrupt::register_handler(TIMER_IRQ, timer_handler);
}

pub fn enable_timer() {
    write_sie(read_sie() | SIE_STIE | SIE_SEIE);
    let deadline = read_time().wrapping_add(tick_delta());
    NEXT_DEADLINE.store(deadline, Relaxed);
    let _ = riscv_generic::sbi::set_timer(deadline);
}

fn tick_delta() -> u64 {
    let timebase = TIMEBASE_HZ.load(Relaxed);
    let delta = timebase / TICK_RATE_HZ;
    if delta == 0 {
        panic!("the FDT timebase {timebase} is too small for a {TICK_RATE_HZ} Hz tick");
    }
    delta
}

fn arm_timer() {
    let now = read_time();
    let next = NEXT_DEADLINE.load(Relaxed).wrapping_add(tick_delta());
    let deadline = if next <= now {
        now.wrapping_add(tick_delta())
    } else {
        next
    };
    NEXT_DEADLINE.store(deadline, Relaxed);
    let _ = riscv_generic::sbi::set_timer(deadline);
}

fn timer_handler(_irq: u32) {
    SYSTEM_TIME_MS.fetch_add(MS_PER_TICK, Relaxed);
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
