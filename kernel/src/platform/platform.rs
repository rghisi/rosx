use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
use crate::platform::portio::{PortIo, PortRange};
use crate::scheduler::algorithm::SchedulingAlgorithm;

pub trait Platform {
    type Cpu: Cpu + 'static;
    type ElfArch: ElfArch + 'static;
    type PortIo: PortIo + 'static;
    type Algorithm: SchedulingAlgorithm + Send + 'static;

    const PORT_POOL: &'static [PortRange];
}