pub const RAM_SIZE_REG: usize = 0x1f80_1060;
pub const DEBUG_PORT: usize = 0x1f80_2080;
pub const SIO1_IO: usize = 0x1f80_1050;
pub const SIO1_LEN: usize = 0x10;
pub const CD_IO: usize = 0x1f80_1800;
pub const CD_IO_LEN: usize = 0x4;
pub const DPCR: usize = 0x1f80_10f0;
pub const DMA3_IO: usize = 0x1f80_10b0;
pub const DMA3_IO_LEN: usize = 0x0c;
pub const RAM_BASE: usize = 0x8000_0000;
pub const RAM_WINDOW: usize = 8 * 1024 * 1024;

pub const I_STAT: usize = 0x1f80_1070;
pub const I_MASK: usize = 0x1f80_1074;
pub const RCNT2_MODE: usize = 0x1f80_1124;
pub const RCNT2_TARGET: usize = 0x1f80_1128;

pub const ISTAT_RCNT2: u32 = 1 << 6;

pub use psx::TICK_IRQ;
pub const MS_PER_TICK: u32 = 10;
pub const RCNT2_PERIOD: u16 = 42336;
pub const RCNT2_MODE_ONE_SHOT: u16 = 0x21A;
pub const RCNT2_MODE_REGENERATE: u16 = 0x25A;

pub const STATUS_IE: u32 = 1 << 0;
pub const STATUS_IE_SHIFTED: u32 = 1 << 2;

pub const EXC_INTERRUPT: u32 = 0;
pub const EXC_SYSCALL: u32 = 8;
pub const EXC_COP_USABLE: u32 = 11;
pub const CAUSE_BD: u32 = 1 << 31;
