use crate::clock::CLOCK;
use crate::virt::{PLIC, S_CONTEXT};
use kernel::kernel::kernel;
use kernel::platform::interrupt;
use kernel::syscall::handle_syscall;
use riscv_generic::csr::{read_scause, read_sepc, read_stval, read_time};
use riscv_generic::plic::Plic;

pub use crate::virt::TIMER_IRQ;

const CAUSE_EBREAK: usize = 3;
const CAUSE_S_TIMER: usize = (1 << (usize::BITS - 1)) | 5;
const CAUSE_S_EXTERNAL: usize = (1 << (usize::BITS - 1)) | 9;

#[repr(C)]
pub struct TrapFrame([usize; 32]);

impl TrapFrame {
    pub const A0: usize = 8;
    pub const A1: usize = 9;
    pub const A2: usize = 10;
    pub const A3: usize = 11;
    pub const A7: usize = 15;
    pub const SEPC: usize = 31;

    pub fn get(&self, slot: usize) -> usize {
        self.0[slot]
    }

    pub fn set(&mut self, slot: usize, value: usize) {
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
            let deadline = CLOCK.rearm(read_time());
            let _ = riscv_generic::sbi::set_timer(deadline);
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
