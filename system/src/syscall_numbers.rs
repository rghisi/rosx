#[repr(usize)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SyscallNum {
    Print = 0,
    TimerStart = 1,
    Spawn = 2,
    Yield = 3,
    Exit = 4,
    WaitFuture = 5,
    IsFutureCompleted = 6,
    Alloc = 7,
    Dealloc = 8,
    LoadElf = 10,
    IpcConnect = 11,
    IpcDisconnect = 12,
    IpcBind = 15,
    IpcSendMessage = 20,
    IpcReceiveMessage = 22,
    IpcAcceptMessage = 23,
    IpcDataWrite = 24,
    IpcDataRead = 25,
    IpcDataRelease = 26,
    WaitsetCreate = 28,
    WaitsetAttach = 29,
    WaitsetDetach = 30,
    WaitsetWait = 31,
    WaitsetDrop = 32,
    PortIn = 33,
    PortOut = 34,
    PortInBlock = 35,
    PortOutBlock = 36,
    Now = 37,
    IrqSubscribe = 40,
    IrqClear = 41,
    Kill = 42,
    RomMap = 43,
    RomRelease = 44,
    FutureCancel = 45,
    IpcListClasses = 48,
    IpcListServices = 49,
    IoAcquire = 50,
    IoRelease = 51,
    FutexWait = 52,
    FutexWake = 53,
}

impl TryFrom<usize> for SyscallNum {
    type Error = ();

    fn try_from(v: usize) -> Result<Self, ()> {
        match v {
            0 => Ok(Self::Print),
            1 => Ok(Self::TimerStart),
            2 => Ok(Self::Spawn),
            3 => Ok(Self::Yield),
            4 => Ok(Self::Exit),
            5 => Ok(Self::WaitFuture),
            6 => Ok(Self::IsFutureCompleted),
            7 => Ok(Self::Alloc),
            8 => Ok(Self::Dealloc),
            10 => Ok(Self::LoadElf),
            11 => Ok(Self::IpcConnect),
            12 => Ok(Self::IpcDisconnect),
            15 => Ok(Self::IpcBind),
            20 => Ok(Self::IpcSendMessage),
            22 => Ok(Self::IpcReceiveMessage),
            23 => Ok(Self::IpcAcceptMessage),
            24 => Ok(Self::IpcDataWrite),
            25 => Ok(Self::IpcDataRead),
            26 => Ok(Self::IpcDataRelease),
            28 => Ok(Self::WaitsetCreate),
            29 => Ok(Self::WaitsetAttach),
            30 => Ok(Self::WaitsetDetach),
            31 => Ok(Self::WaitsetWait),
            32 => Ok(Self::WaitsetDrop),
            33 => Ok(Self::PortIn),
            34 => Ok(Self::PortOut),
            35 => Ok(Self::PortInBlock),
            36 => Ok(Self::PortOutBlock),
            37 => Ok(Self::Now),
            40 => Ok(Self::IrqSubscribe),
            41 => Ok(Self::IrqClear),
            42 => Ok(Self::Kill),
            43 => Ok(Self::RomMap),
            44 => Ok(Self::RomRelease),
            45 => Ok(Self::FutureCancel),
            48 => Ok(Self::IpcListClasses),
            49 => Ok(Self::IpcListServices),
            50 => Ok(Self::IoAcquire),
            51 => Ok(Self::IoRelease),
            52 => Ok(Self::FutexWait),
            53 => Ok(Self::FutexWake),
            _ => Err(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_read_char_number_stays_retired() {
        assert!(SyscallNum::try_from(9usize).is_err());
    }

    #[test]
    fn rom_read_number_stays_retired() {
        assert!(SyscallNum::try_from(27usize).is_err());
    }

    #[test]
    fn the_split_acquire_release_numbers_stay_retired() {
        assert!(SyscallNum::try_from(38usize).is_err());
        assert!(SyscallNum::try_from(39usize).is_err());
        assert!(SyscallNum::try_from(46usize).is_err());
        assert!(SyscallNum::try_from(47usize).is_err());
    }

    #[test]
    fn every_live_number_round_trips_through_try_from() {
        let live = [
            SyscallNum::Print,
            SyscallNum::TimerStart,
            SyscallNum::Spawn,
            SyscallNum::Yield,
            SyscallNum::Exit,
            SyscallNum::WaitFuture,
            SyscallNum::IsFutureCompleted,
            SyscallNum::Alloc,
            SyscallNum::Dealloc,
            SyscallNum::LoadElf,
            SyscallNum::IpcConnect,
            SyscallNum::IpcDisconnect,
            SyscallNum::IpcBind,
            SyscallNum::IpcSendMessage,
            SyscallNum::IpcReceiveMessage,
            SyscallNum::IpcAcceptMessage,
            SyscallNum::IpcDataWrite,
            SyscallNum::IpcDataRead,
            SyscallNum::IpcDataRelease,
            SyscallNum::WaitsetCreate,
            SyscallNum::WaitsetAttach,
            SyscallNum::WaitsetDetach,
            SyscallNum::WaitsetWait,
            SyscallNum::WaitsetDrop,
            SyscallNum::PortIn,
            SyscallNum::PortOut,
            SyscallNum::PortInBlock,
            SyscallNum::PortOutBlock,
            SyscallNum::Now,
            SyscallNum::IrqSubscribe,
            SyscallNum::IrqClear,
            SyscallNum::Kill,
            SyscallNum::RomMap,
            SyscallNum::RomRelease,
            SyscallNum::FutureCancel,
            SyscallNum::IpcListClasses,
            SyscallNum::IpcListServices,
            SyscallNum::IoAcquire,
            SyscallNum::IoRelease,
            SyscallNum::FutexWait,
            SyscallNum::FutexWake,
        ];
        for number in live {
            assert_eq!(SyscallNum::try_from(number as usize).unwrap(), number);
        }
    }
}
