use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
use crate::platform::mmio::MmioRange;
use crate::platform::portio::{PortIo, PortRange};
use crate::scheduler::algorithm::SchedulingAlgorithm;

pub trait Platform {
    type Cpu: Cpu + Default + 'static;
    type ElfArch: ElfArch + Default + 'static;
    type PortIo: PortIo + Default + 'static;
    type Algorithm: SchedulingAlgorithm + Default + Send + 'static;
    const PORT_POOL: &'static [PortRange];
    const MMIO_POOL: &'static [MmioRange];
}
