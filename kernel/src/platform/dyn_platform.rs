use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
use crate::platform::platform::Platform;
use crate::platform::portio::{PortIo, PortRange, PortWidth};
use crate::scheduler::algorithm::SchedulingAlgorithm;
use crate::task::{TaskHandle, YieldReason};

pub struct DynCpu(pub &'static dyn Cpu);

impl Cpu for DynCpu {
    fn setup(&self) {
        self.0.setup()
    }
    fn enable_interrupts(&self) {
        self.0.enable_interrupts()
    }
    fn disable_interrupts(&self) {
        self.0.disable_interrupts()
    }
    fn are_interrupts_enabled(&self) -> bool {
        self.0.are_interrupts_enabled()
    }
    fn initialize_stack(
        &self,
        stack_pointer: usize,
        entry_point: usize,
        param1: usize,
        param2: usize,
    ) -> usize {
        self.0.initialize_stack(stack_pointer, entry_point, param1, param2)
    }
    fn swap_context(
        &self,
        state: *mut usize,
        stack_pointer_to_store: *mut usize,
        stack_pointer_to_load: usize,
    ) {
        self.0.swap_context(state, stack_pointer_to_store, stack_pointer_to_load)
    }
    fn get_system_time(&self) -> u64 {
        self.0.get_system_time()
    }
    fn halt(&self) {
        self.0.halt()
    }
}

pub struct DynElfArch(pub &'static dyn ElfArch);

impl ElfArch for DynElfArch {
    fn apply_relocation(&self, base: usize, offset: usize, info: u64, addend: i64) {
        self.0.apply_relocation(base, offset, info, addend)
    }
}

pub struct DynPortIo(pub &'static dyn PortIo);

impl PortIo for DynPortIo {
    fn read(&self, port: u16, width: PortWidth) -> u32 {
        self.0.read(port, width)
    }
    fn write(&self, port: u16, value: u32, width: PortWidth) {
        self.0.write(port, value, width)
    }
    fn read_words(&self, port: u16, destination: &mut [u16]) {
        self.0.read_words(port, destination)
    }
    fn write_words(&self, port: u16, source: &[u16]) {
        self.0.write_words(port, source)
    }
}

pub struct DynAlgorithm;

impl SchedulingAlgorithm for DynAlgorithm {
    fn pick_next(&mut self) -> Option<TaskHandle> {
        todo!()
    }
    fn record_yield(&mut self, _handle: TaskHandle, _yield_reason: YieldReason) {
        todo!()
    }
    fn requeue_after_run(&mut self, _handle: TaskHandle) {
        todo!()
    }
    fn push_ready(&mut self, _handle: TaskHandle) {
        todo!()
    }
    fn should_preempt(&mut self) -> bool {
        todo!()
    }
    fn on_task_start(&mut self, _handle: TaskHandle) {
        todo!()
    }
}

pub struct DynPlatform;

impl Platform for DynPlatform {
    type Cpu = DynCpu;
    type ElfArch = DynElfArch;
    type PortIo = DynPortIo;
    type Algorithm = DynAlgorithm;
    const PORT_POOL: &'static [PortRange] = &[];
}
