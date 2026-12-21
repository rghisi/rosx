use crate::interrupts::SYSTEM_TIME_MS;
use core::sync::atomic::Ordering::Relaxed;
use kernel::platform::cpu::Cpu;
use kernel::platform::portio::{PortIo, PortWidth};
use riscv_generic::csr::{read_sstatus, write_sstatus, SSTATUS_SIE};

pub struct Riscv64 {}

impl Default for Riscv64 {
    fn default() -> Self {
        Self::new()
    }
}

impl Riscv64 {
    pub const fn new() -> Self {
        Riscv64 {}
    }
}

impl Cpu for Riscv64 {
    fn setup(&self) {
        crate::interrupts::enable_timer();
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
        SYSTEM_TIME_MS.load(Relaxed)
    }

    fn halt(&self) {
        unsafe {
            core::arch::asm!("wfi");
        }
    }
}

pub struct RiscvPortIo;

impl Default for RiscvPortIo {
    fn default() -> Self {
        RiscvPortIo
    }
}

impl PortIo for RiscvPortIo {
    fn read(&self, _port: u16, _width: PortWidth) -> u32 {
        panic!("riscv64 has no port-I/O bus");
    }

    fn write(&self, _port: u16, _value: u32, _width: PortWidth) {
        panic!("riscv64 has no port-I/O bus");
    }

    fn read_words(&self, _port: u16, _destination: &mut [u16]) {
        panic!("riscv64 has no port-I/O bus");
    }

    fn write_words(&self, _port: u16, _source: &[u16]) {
        panic!("riscv64 has no port-I/O bus");
    }
}

core::arch::global_asm!(include_str!("context_switching.S"));
core::arch::global_asm!(include_str!("trap.S"));

const FRAME_BYTES: usize = 120;
const FRAME_SLOTS: usize = FRAME_BYTES / core::mem::size_of::<usize>();

unsafe extern "C" {
    pub fn swap_context(store: *mut usize, load: usize);
}
