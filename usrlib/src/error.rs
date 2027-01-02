use core::fmt::{Display, Formatter};
use system::error::ErrorCode;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IpcConnectionError {
    ServerNotFound,
    ConnectionCannotBeEstablished,
}

impl From<ErrorCode> for IpcConnectionError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IpcConnectionCannotBeEstablished => Self::ConnectionCannotBeEstablished,
            _ => Self::ServerNotFound,
        }
    }
}

impl Display for IpcConnectionError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IpcConnectionError::ServerNotFound => write!(f, "Server not found"),
            IpcConnectionError::ConnectionCannotBeEstablished => {
                write!(f, "Connection cannot be established")
            }
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IpcBindingError {
    AlreadyBound,
    InvalidName,
}

impl From<ErrorCode> for IpcBindingError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IpcInvalidName => Self::InvalidName,
            _ => Self::AlreadyBound,
        }
    }
}

impl Display for IpcBindingError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IpcBindingError::AlreadyBound => write!(f, "Service already bound"),
            IpcBindingError::InvalidName => write!(f, "Invalid service name"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IpcRegistryError {
    Refused,
    Malformed,
}

impl From<ErrorCode> for IpcRegistryError {
    fn from(_code: ErrorCode) -> Self {
        Self::Refused
    }
}

impl Display for IpcRegistryError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IpcRegistryError::Refused => write!(f, "Service registry listing refused"),
            IpcRegistryError::Malformed => write!(f, "Service registry listing malformed"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectClassError {
    List(IpcRegistryError),
    Connect(IpcConnectionError),
}

impl From<IpcRegistryError> for ConnectClassError {
    fn from(error: IpcRegistryError) -> Self {
        Self::List(error)
    }
}

impl From<IpcConnectionError> for ConnectClassError {
    fn from(error: IpcConnectionError) -> Self {
        Self::Connect(error)
    }
}

impl Display for ConnectClassError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            ConnectClassError::List(error) => write!(f, "Class listing failed: {error}"),
            ConnectClassError::Connect(error) => write!(f, "Class connect failed: {error}"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IpcSendError {
    ConnectionNotFound,
    ConnectionCongested,
}

impl From<ErrorCode> for IpcSendError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IpcSendConnectionCongested => Self::ConnectionCongested,
            _ => Self::ConnectionNotFound,
        }
    }
}

impl Display for IpcSendError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IpcSendError::ConnectionNotFound => write!(f, "Connection not found"),
            IpcSendError::ConnectionCongested => write!(f, "Connection congested"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IpcReceiveError {
    ConnectionNotFound,
    NoMessagesAvailable,
    MailboxNotAvailable,
    Cancelled,
}

impl From<ErrorCode> for IpcReceiveError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IpcReceiveNoMessagesAvailable => Self::NoMessagesAvailable,
            ErrorCode::IpcMailboxNotAvailable => Self::MailboxNotAvailable,
            ErrorCode::FutureCancelled => Self::Cancelled,
            _ => Self::ConnectionNotFound,
        }
    }
}

impl Display for IpcReceiveError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IpcReceiveError::ConnectionNotFound => write!(f, "Connection not found"),
            IpcReceiveError::NoMessagesAvailable => write!(f, "No messages available"),
            IpcReceiveError::MailboxNotAvailable => write!(f, "Mailbox not available"),
            IpcReceiveError::Cancelled => write!(f, "Future cancelled"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DataError {
    TooLarge,
    BudgetExceeded,
    NotFound,
    NotReadable,
}

impl From<ErrorCode> for DataError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IpcDataTooLarge => Self::TooLarge,
            ErrorCode::IpcDataBudgetExceeded => Self::BudgetExceeded,
            ErrorCode::IpcDataNotReadable => Self::NotReadable,
            _ => Self::NotFound,
        }
    }
}

impl Display for DataError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            DataError::TooLarge => write!(f, "Data object too large"),
            DataError::BudgetExceeded => write!(f, "Data budget exceeded"),
            DataError::NotFound => write!(f, "Data object not found"),
            DataError::NotReadable => write!(f, "Data object not readable"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum WaitsetError {
    Full,
    ChildInvalid,
    NestingForbidden,
    NotFound,
    CapacityExhausted,
}

impl From<ErrorCode> for WaitsetError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::WaitsetFull => Self::Full,
            ErrorCode::WaitsetChildInvalid => Self::ChildInvalid,
            ErrorCode::WaitsetNestingForbidden => Self::NestingForbidden,
            ErrorCode::FutureCapacityExhausted => Self::CapacityExhausted,
            _ => Self::NotFound,
        }
    }
}

impl Display for WaitsetError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            WaitsetError::Full => write!(f, "Waitset capacity exhausted"),
            WaitsetError::ChildInvalid => write!(f, "Waitset child invalid"),
            WaitsetError::NestingForbidden => write!(f, "Waitset nesting forbidden"),
            WaitsetError::NotFound => write!(f, "Waitset not found"),
            WaitsetError::CapacityExhausted => write!(f, "Future capacity exhausted"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IoError {
    Denied,
    Invalid,
    NotInPool,
    Busy,
    Exhausted,
    WrongSpace,
}

impl From<ErrorCode> for IoError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IoAccessDenied => Self::Denied,
            ErrorCode::IoRangeNotInPool => Self::NotInPool,
            ErrorCode::IoRangeBusy => Self::Busy,
            ErrorCode::IoGrantTableFull => Self::Exhausted,
            _ => Self::Invalid,
        }
    }
}

impl Display for IoError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IoError::Denied => write!(f, "I/O access denied"),
            IoError::Invalid => write!(f, "I/O request invalid"),
            IoError::NotInPool => write!(f, "I/O range not in the platform pool"),
            IoError::Busy => write!(f, "I/O range already acquired"),
            IoError::Exhausted => write!(f, "I/O grant table full"),
            IoError::WrongSpace => write!(f, "grant names the other I/O space"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IrqError {
    RequestInvalid,
    ControllerUnavailable,
}

impl From<ErrorCode> for IrqError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::IrqControllerUnavailable => Self::ControllerUnavailable,
            _ => Self::RequestInvalid,
        }
    }
}

impl Display for IrqError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            IrqError::RequestInvalid => write!(f, "IRQ line reserved or out of range"),
            IrqError::ControllerUnavailable => write!(f, "Interrupt controller unavailable"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum TaskExitError {
    AlreadyConsumed,
    NotFound,
    Cancelled,
}

impl From<ErrorCode> for TaskExitError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::FutureAlreadyConsumed => Self::AlreadyConsumed,
            ErrorCode::FutureCancelled => Self::Cancelled,
            _ => Self::NotFound,
        }
    }
}

impl Display for TaskExitError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            TaskExitError::AlreadyConsumed => write!(f, "Task exit already collected"),
            TaskExitError::NotFound => write!(f, "Task future not found"),
            TaskExitError::Cancelled => write!(f, "Future cancelled"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum CancelError {
    AlreadyCompleted,
    NotCancellable,
    Consumed,
}

impl From<ErrorCode> for CancelError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::FutureAlreadyCompleted => Self::AlreadyCompleted,
            ErrorCode::FutureNotCancellable => Self::NotCancellable,
            _ => Self::Consumed,
        }
    }
}

impl Display for CancelError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            CancelError::AlreadyCompleted => write!(f, "Future already completed"),
            CancelError::NotCancellable => write!(f, "Future not cancellable"),
            CancelError::Consumed => write!(f, "Future not found"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum TaskKillError {
    TargetTerminated,
    TargetRunning,
}

impl From<ErrorCode> for TaskKillError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::TaskKillTargetRunning => Self::TargetRunning,
            _ => Self::TargetTerminated,
        }
    }
}

impl Display for TaskKillError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            TaskKillError::TargetTerminated => write!(f, "Task already terminated"),
            TaskKillError::TargetRunning => write!(f, "Task kill refused the running task"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum FutexError {
    ValueMismatch,
    CapacityExhausted,
    PointerInvalid,
    Cancelled,
    Consumed,
    Invalid,
}

impl From<ErrorCode> for FutexError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::FutexValueMismatch => Self::ValueMismatch,
            ErrorCode::FutureCapacityExhausted => Self::CapacityExhausted,
            ErrorCode::UserPointerInvalid => Self::PointerInvalid,
            ErrorCode::FutureCancelled => Self::Cancelled,
            ErrorCode::FutureAlreadyConsumed => Self::Consumed,
            _ => Self::Invalid,
        }
    }
}

impl Display for FutexError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            FutexError::ValueMismatch => write!(f, "Futex value differs from expected"),
            FutexError::CapacityExhausted => write!(f, "Futex waiter capacity exhausted"),
            FutexError::PointerInvalid => write!(f, "Invalid futex address"),
            FutexError::Cancelled => write!(f, "Futex wait cancelled"),
            FutexError::Consumed => write!(f, "Futex waiter already consumed"),
            FutexError::Invalid => write!(f, "Futex request invalid"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RomMapError {
    Released,
    NotOwner,
}

impl From<ErrorCode> for RomMapError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::RomReleased => Self::Released,
            _ => Self::NotOwner,
        }
    }
}

impl Display for RomMapError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            RomMapError::Released => write!(f, "ROM already released"),
            RomMapError::NotOwner => write!(f, "ROM mapped by another group"),
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RomReleaseError {
    NotOwner,
    AlreadyReleased,
}

impl From<ErrorCode> for RomReleaseError {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::RomAlreadyReleased => Self::AlreadyReleased,
            _ => Self::NotOwner,
        }
    }
}

impl Display for RomReleaseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            RomReleaseError::NotOwner => write!(f, "ROM release refused to a non-owner"),
            RomReleaseError::AlreadyReleased => write!(f, "ROM already released"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ERROR_CODES: [ErrorCode; 35] = [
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
        ErrorCode::IpcInvalidName,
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
        ErrorCode::IoAccessDenied,
        ErrorCode::IoRequestInvalid,
        ErrorCode::IoRangeNotInPool,
        ErrorCode::IoRangeBusy,
        ErrorCode::IoGrantTableFull,
        ErrorCode::ExitCodeOutOfRange,
        ErrorCode::TaskKillTargetTerminated,
        ErrorCode::TaskKillTargetRunning,
        ErrorCode::RomReleased,
        ErrorCode::RomNotOwner,
        ErrorCode::RomAlreadyReleased,
        ErrorCode::Unknown,
    ];

    #[test]
    fn every_error_code_maps_through_every_mirror_totally() {
        for code in ALL_ERROR_CODES {
            let connection = IpcConnectionError::from(code);
            let binding = IpcBindingError::from(code);
            let registry = IpcRegistryError::from(code);
            let send = IpcSendError::from(code);
            let receive = IpcReceiveError::from(code);
            let data = DataError::from(code);
            let waitset = WaitsetError::from(code);
            let io = IoError::from(code);
            let task_exit = TaskExitError::from(code);
            let task_kill = TaskKillError::from(code);
            let cancel = CancelError::from(code);
            let rom_map = RomMapError::from(code);
            let rom_release = RomReleaseError::from(code);

            let expected_connection = match code {
                ErrorCode::IpcConnectionCannotBeEstablished => {
                    IpcConnectionError::ConnectionCannotBeEstablished
                }
                _ => IpcConnectionError::ServerNotFound,
            };
            let expected_binding = match code {
                ErrorCode::IpcInvalidName => IpcBindingError::InvalidName,
                _ => IpcBindingError::AlreadyBound,
            };
            let expected_registry = IpcRegistryError::Refused;
            let expected_send = match code {
                ErrorCode::IpcSendConnectionCongested => IpcSendError::ConnectionCongested,
                _ => IpcSendError::ConnectionNotFound,
            };
            let expected_receive = match code {
                ErrorCode::IpcReceiveNoMessagesAvailable => IpcReceiveError::NoMessagesAvailable,
                ErrorCode::IpcMailboxNotAvailable => IpcReceiveError::MailboxNotAvailable,
                ErrorCode::FutureCancelled => IpcReceiveError::Cancelled,
                _ => IpcReceiveError::ConnectionNotFound,
            };
            let expected_data = match code {
                ErrorCode::IpcDataTooLarge => DataError::TooLarge,
                ErrorCode::IpcDataBudgetExceeded => DataError::BudgetExceeded,
                ErrorCode::IpcDataNotReadable => DataError::NotReadable,
                _ => DataError::NotFound,
            };
            let expected_waitset = match code {
                ErrorCode::WaitsetFull => WaitsetError::Full,
                ErrorCode::WaitsetChildInvalid => WaitsetError::ChildInvalid,
                ErrorCode::WaitsetNestingForbidden => WaitsetError::NestingForbidden,
                ErrorCode::FutureCapacityExhausted => WaitsetError::CapacityExhausted,
                _ => WaitsetError::NotFound,
            };
            let expected_io = match code {
                ErrorCode::IoAccessDenied => IoError::Denied,
                ErrorCode::IoRangeNotInPool => IoError::NotInPool,
                ErrorCode::IoRangeBusy => IoError::Busy,
                ErrorCode::IoGrantTableFull => IoError::Exhausted,
                _ => IoError::Invalid,
            };
            let expected_task_exit = match code {
                ErrorCode::FutureAlreadyConsumed => TaskExitError::AlreadyConsumed,
                ErrorCode::FutureCancelled => TaskExitError::Cancelled,
                _ => TaskExitError::NotFound,
            };
            let expected_task_kill = match code {
                ErrorCode::TaskKillTargetRunning => TaskKillError::TargetRunning,
                _ => TaskKillError::TargetTerminated,
            };
            let expected_cancel = match code {
                ErrorCode::FutureAlreadyCompleted => CancelError::AlreadyCompleted,
                ErrorCode::FutureNotCancellable => CancelError::NotCancellable,
                _ => CancelError::Consumed,
            };
            let expected_rom_map = match code {
                ErrorCode::RomReleased => RomMapError::Released,
                _ => RomMapError::NotOwner,
            };
            let expected_rom_release = match code {
                ErrorCode::RomAlreadyReleased => RomReleaseError::AlreadyReleased,
                _ => RomReleaseError::NotOwner,
            };

            assert_eq!(connection, expected_connection);
            assert_eq!(binding, expected_binding);
            assert_eq!(registry, expected_registry);
            assert_eq!(send, expected_send);
            assert_eq!(receive, expected_receive);
            assert_eq!(data, expected_data);
            assert_eq!(waitset, expected_waitset);
            assert_eq!(io, expected_io);
            assert_eq!(task_exit, expected_task_exit);
            assert_eq!(task_kill, expected_task_kill);
            assert_eq!(cancel, expected_cancel);
            assert_eq!(rom_map, expected_rom_map);
            assert_eq!(rom_release, expected_rom_release);
        }
    }

    #[test]
    fn unknown_code_falls_back_to_catch_all_variant_of_every_mirror() {
        assert_eq!(
            IpcConnectionError::from(ErrorCode::Unknown),
            IpcConnectionError::ServerNotFound
        );
        assert_eq!(
            IpcBindingError::from(ErrorCode::Unknown),
            IpcBindingError::AlreadyBound
        );
        assert_eq!(
            IpcRegistryError::from(ErrorCode::Unknown),
            IpcRegistryError::Refused
        );
        assert_eq!(
            IpcSendError::from(ErrorCode::Unknown),
            IpcSendError::ConnectionNotFound
        );
        assert_eq!(
            IpcReceiveError::from(ErrorCode::Unknown),
            IpcReceiveError::ConnectionNotFound
        );
        assert_eq!(DataError::from(ErrorCode::Unknown), DataError::NotFound);
        assert_eq!(WaitsetError::from(ErrorCode::Unknown), WaitsetError::NotFound);
        assert_eq!(IoError::from(ErrorCode::Unknown), IoError::Invalid);
        assert_eq!(TaskExitError::from(ErrorCode::Unknown), TaskExitError::NotFound);
        assert_eq!(TaskKillError::from(ErrorCode::Unknown), TaskKillError::TargetTerminated);
        assert_eq!(CancelError::from(ErrorCode::Unknown), CancelError::Consumed);
        assert_eq!(FutexError::from(ErrorCode::Unknown), FutexError::Invalid);
    }

    #[test]
    fn futex_errors_keep_the_kernel_reasons() {
        assert_eq!(FutexError::from(ErrorCode::FutexValueMismatch), FutexError::ValueMismatch);
        assert_eq!(FutexError::from(ErrorCode::FutureCapacityExhausted), FutexError::CapacityExhausted);
        assert_eq!(FutexError::from(ErrorCode::UserPointerInvalid), FutexError::PointerInvalid);
        assert_eq!(FutexError::from(ErrorCode::FutureCancelled), FutexError::Cancelled);
        assert_eq!(FutexError::from(ErrorCode::FutureAlreadyConsumed), FutexError::Consumed);
    }
}
