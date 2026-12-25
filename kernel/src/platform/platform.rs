use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
use crate::platform::io::IoRange;
use crate::platform::memory::MemoryModel;
use crate::platform::portio::PortIo;
use crate::scheduler::algorithm::SchedulingAlgorithm;

pub trait Platform {
    type Cpu: Cpu + Default + 'static;
    type ElfArch: ElfArch + Default + 'static;
    type PortIo: PortIo + Default + 'static;
    type Algorithm: SchedulingAlgorithm + Default + Send + 'static;
    type Memory: MemoryModel + 'static;
    const IO_POOL: &'static [IoRange];
}
