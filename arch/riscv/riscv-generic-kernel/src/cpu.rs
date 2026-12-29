use crate::clock::CLOCK;
use kernel::platform::cpu::Cpu;
use riscv_generic::csr::{
    read_sie, read_sstatus, read_time, write_sie, write_sstatus, SIE_SEIE, SIE_STIE, SSTATUS_SIE,
};

pub struct RiscvCpu {}

impl Default for RiscvCpu {
    fn default() -> Self {
        Self::new()
    }
}

impl RiscvCpu {
    pub const fn new() -> Self {
        RiscvCpu {}
    }
}

impl Cpu for RiscvCpu {
    fn setup(&self) {
        write_sie(read_sie() | SIE_STIE | SIE_SEIE);
        let deadline = CLOCK.begin(read_time());
        let _ = riscv_generic::sbi::set_timer(deadline);
    }

    fn enable_interrupts(&self) {
        write_sstatus(read_sstatus() | SSTATUS_SIE);
    }

    fn disable_interrupts(&self) {
        write_sstatus(read_sstatus() & !SSTATUS_SIE);
    }

    fn are_interrupts_enabled(&self) -> bool {
        read_sstatus() & SSTATUS_SIE != 0
    }

    fn initialize_stack(
        &self,
        stack_pointer: usize,
        entry_point: usize,
        param1: usize,
        param2: usize,
    ) -> usize {
        let frame = (stack_pointer & !0xF) - FRAME_BYTES;
        let slots = unsafe { core::slice::from_raw_parts_mut(frame as *mut usize, FRAME_SLOTS) };
        slots[0] = entry_point;
        slots[1..13].fill(0);
        slots[13] = param1;
        slots[14] = param2;
        frame
    }

    #[inline(always)]
    fn swap_context(
        &self,
        state: *mut usize,
        stack_pointer_to_store: *mut usize,
        stack_pointer_to_load: usize,
    ) {
        unsafe {
            core::arch::asm!("/* {0} */", in(reg) state, options(nomem, nostack, preserves_flags));
            swap_context(stack_pointer_to_store, stack_pointer_to_load);
        }
    }

    #[inline(always)]
    fn get_system_time(&self) -> u64 {
        CLOCK.system_time_ms()
    }

    fn halt(&self) {
        unsafe {
            core::arch::asm!("wfi");
        }
    }
}

const FRAME_BYTES: usize = 15 * core::mem::size_of::<usize>();
const FRAME_SLOTS: usize = FRAME_BYTES / core::mem::size_of::<usize>();

unsafe extern "C" {
    pub fn swap_context(store: *mut usize, load: usize);
}
