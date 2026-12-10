use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
use crate::platform::portio::{PortIo, PortRange};
use crate::scheduler::SchedulingAlgorithm;

pub trait Platform: Send + Sync + 'static {
    type Cpu: Cpu + Default + 'static;
    type ElfArch: ElfArch + Default + 'static;
    type PortIo: PortIo + Default + 'static;
    type Algorithm: SchedulingAlgorithm + Default + 'static;

    const PORT_POOL: &'static [PortRange];
}
