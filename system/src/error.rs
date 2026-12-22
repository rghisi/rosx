pub const ERROR_BIT: usize = 1 << 31;

pub const fn is_token(raw: usize) -> bool {
    raw < ERROR_BIT
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u32)]
pub enum ErrorCode {
    IpcServerNotFound = 0x0101,
    IpcConnectionCannotBeEstablished = 0x0102,
    IpcAlreadyBound = 0x0103,
    IpcSendConnectionNotFound = 0x0104,
    IpcSendConnectionCongested = 0x0105,
    IpcReceiveConnectionNotFound = 0x0106,
    IpcReceiveNoMessagesAvailable = 0x0107,
    IpcMailboxNotAvailable = 0x0108,
    IpcDataTooLarge = 0x0109,
    IpcDataBudgetExceeded = 0x010A,
    IpcDataNotFound = 0x010B,
    IpcDataNotReadable = 0x010C,
    ElfArgumentLimitExceeded = 0x0201,
    ElfArgumentBlobMalformed = 0x0202,
    WaitsetFull = 0x0301,
    WaitsetChildInvalid = 0x0302,
    WaitsetNestingForbidden = 0x0303,
    WaitsetNotFound = 0x0304,
    WaitsetLeafRequired = 0x0305,
    FutureCapacityExhausted = 0x0401,
    FutureAlreadyConsumed = 0x0402,
    FutureAlreadyCompleted = 0x0403,
    FutureNotCancellable = 0x0404,
    FutureCancelled = 0x0405,
    PortAccessDenied = 0x0501,
    PortRequestInvalid = 0x0502,
    PortRangeNotInPool = 0x0503,
    PortRangeBusy = 0x0504,
    PortGrantTableFull = 0x0505,
    MmioAccessDenied = 0x0506,
    MmioRequestInvalid = 0x0507,
    MmioRangeNotInPool = 0x0508,
    MmioRangeBusy = 0x0509,
    MmioGrantTableFull = 0x050A,
    ExitCodeOutOfRange = 0x0601,
    IrqRequestInvalid = 0x0701,
    IrqControllerUnavailable = 0x0702,
    TaskKillTargetTerminated = 0x0801,
    TaskKillTargetRunning = 0x0802,
    RomReleased = 0x0901,
    RomNotOwner = 0x0902,
    RomAlreadyReleased = 0x0903,
    UserPointerInvalid = 0x0A01,
    UserTextNotUtf8 = 0x0A02,
    Unknown = 0x7FFF_FFFF,
}

impl ErrorCode {
    pub const fn to_reg(self) -> usize {
        ERROR_BIT | (self as u32 as usize)
    }

    pub fn from_code(raw: usize) -> ErrorCode {
        match raw & (ERROR_BIT - 1) {
            0x0101 => ErrorCode::IpcServerNotFound,
            0x0102 => ErrorCode::IpcConnectionCannotBeEstablished,
            0x0103 => ErrorCode::IpcAlreadyBound,
            0x0104 => ErrorCode::IpcSendConnectionNotFound,
            0x0105 => ErrorCode::IpcSendConnectionCongested,
            0x0106 => ErrorCode::IpcReceiveConnectionNotFound,
            0x0107 => ErrorCode::IpcReceiveNoMessagesAvailable,
            0x0108 => ErrorCode::IpcMailboxNotAvailable,
            0x0109 => ErrorCode::IpcDataTooLarge,
            0x010A => ErrorCode::IpcDataBudgetExceeded,
            0x010B => ErrorCode::IpcDataNotFound,
            0x010C => ErrorCode::IpcDataNotReadable,
            0x0201 => ErrorCode::ElfArgumentLimitExceeded,
            0x0202 => ErrorCode::ElfArgumentBlobMalformed,
            0x0301 => ErrorCode::WaitsetFull,
            0x0302 => ErrorCode::WaitsetChildInvalid,
            0x0303 => ErrorCode::WaitsetNestingForbidden,
            0x0304 => ErrorCode::WaitsetNotFound,
            0x0305 => ErrorCode::WaitsetLeafRequired,
            0x0401 => ErrorCode::FutureCapacityExhausted,
            0x0402 => ErrorCode::FutureAlreadyConsumed,
            0x0403 => ErrorCode::FutureAlreadyCompleted,
            0x0404 => ErrorCode::FutureNotCancellable,
            0x0405 => ErrorCode::FutureCancelled,
            0x0501 => ErrorCode::PortAccessDenied,
            0x0502 => ErrorCode::PortRequestInvalid,
            0x0503 => ErrorCode::PortRangeNotInPool,
            0x0504 => ErrorCode::PortRangeBusy,
            0x0505 => ErrorCode::PortGrantTableFull,
            0x0506 => ErrorCode::MmioAccessDenied,
            0x0507 => ErrorCode::MmioRequestInvalid,
            0x0508 => ErrorCode::MmioRangeNotInPool,
            0x0509 => ErrorCode::MmioRangeBusy,
            0x050A => ErrorCode::MmioGrantTableFull,
            0x0601 => ErrorCode::ExitCodeOutOfRange,
            0x0701 => ErrorCode::IrqRequestInvalid,
            0x0702 => ErrorCode::IrqControllerUnavailable,
            0x0801 => ErrorCode::TaskKillTargetTerminated,
            0x0802 => ErrorCode::TaskKillTargetRunning,
            0x0901 => ErrorCode::RomReleased,
            0x0902 => ErrorCode::RomNotOwner,
            0x0903 => ErrorCode::RomAlreadyReleased,
            0x0A01 => ErrorCode::UserPointerInvalid,
            0x0A02 => ErrorCode::UserTextNotUtf8,
            _ => ErrorCode::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ERROR_CODES: [ErrorCode; 45] = [
        ErrorCode::IpcServerNotFound,
        ErrorCode::IpcConnectionCannotBeEstablished,
        ErrorCode::IpcAlreadyBound,
        ErrorCode::IpcSendConnectionNotFound,
        ErrorCode::IpcSendConnectionCongested,
        ErrorCode::IpcReceiveConnectionNotFound,
        ErrorCode::IpcReceiveNoMessagesAvailable,
        ErrorCode::IpcMailboxNotAvailable,
        ErrorCode::IpcDataTooLarge,
        ErrorCode::IpcDataBudgetExceeded,
        ErrorCode::IpcDataNotFound,
        ErrorCode::IpcDataNotReadable,
        ErrorCode::ElfArgumentLimitExceeded,
        ErrorCode::ElfArgumentBlobMalformed,
        ErrorCode::WaitsetFull,
        ErrorCode::WaitsetChildInvalid,
        ErrorCode::WaitsetNestingForbidden,
        ErrorCode::WaitsetNotFound,
        ErrorCode::WaitsetLeafRequired,
        ErrorCode::FutureCapacityExhausted,
        ErrorCode::FutureAlreadyConsumed,
        ErrorCode::FutureAlreadyCompleted,
        ErrorCode::FutureNotCancellable,
        ErrorCode::FutureCancelled,
        ErrorCode::PortAccessDenied,
        ErrorCode::PortRequestInvalid,
        ErrorCode::PortRangeNotInPool,
        ErrorCode::PortRangeBusy,
        ErrorCode::PortGrantTableFull,
        ErrorCode::MmioAccessDenied,
        ErrorCode::MmioRequestInvalid,
        ErrorCode::MmioRangeNotInPool,
        ErrorCode::MmioRangeBusy,
        ErrorCode::MmioGrantTableFull,
        ErrorCode::ExitCodeOutOfRange,
        ErrorCode::IrqRequestInvalid,
        ErrorCode::IrqControllerUnavailable,
        ErrorCode::TaskKillTargetTerminated,
        ErrorCode::TaskKillTargetRunning,
        ErrorCode::RomReleased,
        ErrorCode::RomNotOwner,
        ErrorCode::RomAlreadyReleased,
        ErrorCode::UserPointerInvalid,
        ErrorCode::UserTextNotUtf8,
        ErrorCode::Unknown,
    ];

    #[test]
    fn every_error_code_variant_roundtrips_through_the_register_codec() {
        for code in ALL_ERROR_CODES {
            let raw = code.to_reg();
            assert_ne!(raw & ERROR_BIT, 0);
            assert!(!is_token(raw));
            assert_eq!(ErrorCode::from_code(raw), code);
        }
    }

    #[test]
    fn from_code_is_total_and_decodes_unmatched_payloads_to_unknown() {
        assert_eq!(ErrorCode::from_code(0x1234), ErrorCode::Unknown);
        assert_eq!(ErrorCode::from_code(0x0001_0000), ErrorCode::Unknown);
        assert_eq!(ErrorCode::from_code(usize::MAX), ErrorCode::Unknown);
        assert_eq!(ErrorCode::from_code(ERROR_BIT | 0x1234), ErrorCode::Unknown);
    }

    #[test]
    fn is_token_rejects_high_bit_garbage_and_exec_sentinel() {
        assert!(!is_token(1usize << 40));
        assert!(!is_token(u64::MAX as usize));
    }
}
