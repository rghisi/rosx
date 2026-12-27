use crate::interrupts::system_time_ms;
use crate::virt::STATUS_IE;
use kernel::platform::cpu::Cpu;

pub struct Mips;

impl Default for Mips {
    fn default() -> Self {
        Self::new()
    }
}

impl Mips {
    pub const fn new() -> Self {
        Mips {}
    }
}

impl Cpu for Mips {
    fn setup(&self) {
        crate::interrupts::enable_tick();
    }

    fn enable_interrupts(&self) {
        unsafe { write_status(read_status() | STATUS_IE) };
    }

    fn disable_interrupts(&self) {
        unsafe { write_status(read_status() & !STATUS_IE) };
    }

    fn are_interrupts_enabled(&self) -> bool {
        unsafe { read_status() & STATUS_IE != 0 }
    }

    fn initialize_stack(
        &self,
        stack_pointer: usize,
        entry_point: usize,
        param1: usize,
        param2: usize,
    ) -> usize {
        let frame = (stack_pointer & !0xF) - FRAME_BYTES;
        let slots =
            unsafe { core::slice::from_raw_parts_mut(frame as *mut usize, FRAME_SLOTS) };
        slots[0] = entry_point;
        slots[1..10].fill(0);
        slots[10] = param1;
        slots[11] = param2;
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
        system_time_ms()
    }

    fn halt(&self) {
        loop {
            core::hint::spin_loop();
        }
    }
}

core::arch::global_asm!(include_str!("context_switching.S"));
core::arch::global_asm!(include_str!("trap.S"));

const FRAME_BYTES: usize = 48;
const FRAME_SLOTS: usize = FRAME_BYTES / core::mem::size_of::<usize>();

unsafe extern "C" {
    pub fn swap_context(store: *mut usize, load: usize);
    pub fn exc_install();
    pub fn read_status() -> u32;
    pub fn write_status(value: u32);
}
