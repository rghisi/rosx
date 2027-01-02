use crate::future::waitset::AttachError;
use crate::future::{Future, FutureReport};
use crate::handle::FutureHandle;
use crate::kernel::CancelError;
use super::user_memory::{UserAddr, UserMemory};
use alloc::boxed::Box;
use system::error::ErrorCode;
use system::syscall_numbers::SyscallNum;
use system::waitset::WaitEvent;

use super::Decoded;
pub(crate) trait FuturesHost {
    fn is_waitset(&self, handle: FutureHandle) -> bool;

    fn wait_future(&self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, ()>;

    fn is_completed(&self, handle: FutureHandle) -> bool;

    fn wait_waitset(&self, set: FutureHandle) -> Result<WaitEvent, ()>;

    fn create_waitset(&self) -> Option<FutureHandle>;

    fn attach(&self, set: FutureHandle, child: FutureHandle, tag: u32) -> Result<(), AttachError>;

    fn detach(&self, set: FutureHandle, child: FutureHandle) -> Result<(), AttachError>;

    fn drop_waitset(&self, set: FutureHandle);

    fn timer_start(&self, millis: u64) -> Option<FutureHandle>;

    fn futex_wait(&self, at: UserAddr) -> Option<FutureHandle>;

    fn futex_wake(&self, at: UserAddr, count: usize) -> usize;

    fn cancel(&self, handle: FutureHandle) -> Result<(), CancelError>;
}

pub(crate) enum Request {
    WaitFuture {
        handle: FutureHandle,
        out_ptr: UserAddr,
    },
    IsCompleted {
        handle: FutureHandle,
    },
    CreateWaitset,
    Attach {
        set: FutureHandle,
        child: FutureHandle,
        tag: u32,
    },
    Detach {
        set: FutureHandle,
        child: FutureHandle,
    },
    WaitWaitset {
        set: FutureHandle,
        out_ptr: UserAddr,
    },
    DropWaitset {
        set: FutureHandle,
    },
    TimerStart {
        millis: u64,
    },
    FutexWait {
        at: UserAddr,
        expected: u32,
    },
    FutexWake {
        at: UserAddr,
        count: usize,
    },
    Cancel {
        handle: FutureHandle,
    },
}


pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, arg3: usize) -> Decoded<Request> {
    match request {
        SyscallNum::WaitFuture => match FutureHandle::from_packed(arg1) {
            Some(handle) => Decoded::Request(Request::WaitFuture { handle, out_ptr: UserAddr(arg2) }),
            None => Decoded::Reply(0),
        },
        SyscallNum::IsFutureCompleted => match FutureHandle::from_packed(arg1) {
            Some(handle) => Decoded::Request(Request::IsCompleted { handle }),
            None => Decoded::Reply(0),
        },
        SyscallNum::WaitsetCreate => Decoded::Request(Request::CreateWaitset),
        SyscallNum::WaitsetAttach => {
            let Some(set) = FutureHandle::from_packed(arg1) else {
                return Decoded::Reply(ErrorCode::WaitsetNotFound.to_reg());
            };
            let Some(child) = FutureHandle::from_packed(arg2) else {
                return Decoded::Reply(ErrorCode::WaitsetChildInvalid.to_reg());
            };
            Decoded::Request(Request::Attach { set, child, tag: arg3 as u32 })
        }
        SyscallNum::WaitsetDetach => {
            let Some(set) = FutureHandle::from_packed(arg1) else {
                return Decoded::Reply(ErrorCode::WaitsetNotFound.to_reg());
            };
            let Some(child) = FutureHandle::from_packed(arg2) else {
                return Decoded::Reply(ErrorCode::WaitsetChildInvalid.to_reg());
            };
            Decoded::Request(Request::Detach { set, child })
        }
        SyscallNum::WaitsetWait => match FutureHandle::from_packed(arg1) {
            Some(set) => Decoded::Request(Request::WaitWaitset { set, out_ptr: UserAddr(arg2) }),
            None => Decoded::Reply(ErrorCode::WaitsetNotFound.to_reg()),
        },
        SyscallNum::WaitsetDrop => match FutureHandle::from_packed(arg1) {
            Some(set) => Decoded::Request(Request::DropWaitset { set }),
            None => Decoded::Reply(0),
        },
        SyscallNum::TimerStart => Decoded::Request(Request::TimerStart { millis: arg1 as u64 }),
        SyscallNum::FutexWait => Decoded::Request(Request::FutexWait {
            at: UserAddr(arg1),
            expected: arg2 as u32,
        }),
        SyscallNum::FutexWake => Decoded::Request(Request::FutexWake {
            at: UserAddr(arg1),
            count: arg2,
        }),
        SyscallNum::FutureCancel => match FutureHandle::from_packed(arg1) {
            Some(handle) => Decoded::Request(Request::Cancel { handle }),
            None => Decoded::Reply(ErrorCode::FutureAlreadyConsumed.to_reg()),
        },
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: FuturesHost>(host: &H, user: &impl UserMemory, request: Request) -> usize {
    match request {
        Request::WaitFuture { handle, out_ptr } => {
            if host.is_waitset(handle) {
                return ErrorCode::WaitsetLeafRequired.to_reg();
            }
            let Ok(future) = host.wait_future(handle) else {
                return ErrorCode::FutureAlreadyConsumed.to_reg();
            };
            match future.report() {
                FutureReport::Message(message) if out_ptr.0 != 0 => match user.write_message(out_ptr, &message) {
                    Ok(()) => 0,
                    Err(error) => error.to_reg(),
                },
                FutureReport::Message(_) => 0,
                FutureReport::Status(status) if out_ptr.0 != 0 => match user.write_i32(out_ptr, status) {
                    Ok(()) => 0,
                    Err(error) => error.to_reg(),
                },
                FutureReport::Status(_) => 0,
                FutureReport::Failed(code) => code.to_reg(),
                FutureReport::Nothing => 0,
            }
        }
        Request::IsCompleted { handle } => {
            if host.is_completed(handle) {
                1
            } else {
                0
            }
        }
        Request::CreateWaitset => match host.create_waitset() {
            Some(handle) => handle.pack(),
            None => ErrorCode::FutureCapacityExhausted.to_reg(),
        },
        Request::Attach { set, child, tag } => match host.attach(set, child, tag) {
            Ok(()) => 0,
            Err(error) => attach_error(error).to_reg(),
        },
        Request::Detach { set, child } => match host.detach(set, child) {
            Ok(()) => 0,
            Err(error) => attach_error(error).to_reg(),
        },
        Request::WaitWaitset { set, out_ptr } => match host.wait_waitset(set) {
            Ok(event) if out_ptr.0 != 0 => match user.write_wait_event(out_ptr, event) {
                Ok(()) => 0,
                Err(error) => error.to_reg(),
            },
            Ok(_) => 0,
            Err(_) => ErrorCode::WaitsetNotFound.to_reg(),
        },
        Request::DropWaitset { set } => {
            host.drop_waitset(set);
            0
        }
        Request::TimerStart { millis } => match host.timer_start(millis) {
            Some(handle) => handle.pack(),
            None => ErrorCode::FutureCapacityExhausted.to_reg(),
        },
        Request::FutexWait { at, expected } => {
            let actual = match user.read_u32(at) {
                Ok(value) => value,
                Err(error) => return error.to_reg(),
            };
            if actual != expected {
                return ErrorCode::FutexValueMismatch.to_reg();
            }
            match host.futex_wait(at) {
                Some(handle) => handle.pack(),
                None => ErrorCode::FutureCapacityExhausted.to_reg(),
            }
        }
        Request::FutexWake { at, count } => {
            if let Err(error) = user.read_u32(at) {
                return error.to_reg();
            }
            host.futex_wake(at, count)
        }
        Request::Cancel { handle } => match host.cancel(handle) {
            Ok(()) => 0,
            Err(error) => cancel_error(error).to_reg(),
        },
    }
}

fn attach_error(error: AttachError) -> ErrorCode {
    match error {
        AttachError::ParentNotFound => ErrorCode::WaitsetNotFound,
        AttachError::ChildInvalid => ErrorCode::WaitsetChildInvalid,
        AttachError::NestingForbidden => ErrorCode::WaitsetNestingForbidden,
        AttachError::Full => ErrorCode::WaitsetFull,
    }
}

fn cancel_error(error: CancelError) -> ErrorCode {
    match error {
        CancelError::Consumed => ErrorCode::FutureAlreadyConsumed,
        CancelError::NotCancellable => ErrorCode::FutureNotCancellable,
        CancelError::AlreadyCompleted => ErrorCode::FutureAlreadyCompleted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syscall::user_memory::tests::FakeUserMemory;
    use crate::task::TaskHandle;
    use core::any::Any;
    use core::cell::RefCell;
    use std::format;
    use std::string::String;
    use std::vec::Vec;
    use system::ipc::Message;
    use system::ipc::MESSAGE_PAYLOAD_BYTES;

    struct ReportingFuture {
        outcome: FutureReport,
    }

    impl Future for ReportingFuture {
        fn is_completed(&self) -> bool {
            true
        }

        fn owner(&self) -> TaskHandle {
            TaskHandle::new(1, 0)
        }

        fn report(&self) -> FutureReport {
            self.outcome
        }

        fn as_any(&self) -> &dyn Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }

        fn into_any(self: Box<Self>) -> Box<dyn Any + Send + Sync> {
            self
        }
    }

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        waitsets: Vec<FutureHandle>,
        completed: Vec<FutureHandle>,
        delivered: RefCell<Vec<Result<Box<dyn Future + Send + Sync>, ()>>>,
        events: RefCell<Vec<Result<WaitEvent, ()>>>,
        created: RefCell<Vec<Option<FutureHandle>>>,
        attach_results: RefCell<Vec<Result<(), AttachError>>>,
        timers: RefCell<Vec<(u64, Option<FutureHandle>)>>,
        futex_waits: RefCell<Vec<Option<FutureHandle>>>,
        futex_wakes: RefCell<Vec<usize>>,
        cancels: RefCell<Vec<Result<(), CancelError>>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                waitsets: Vec::new(),
                completed: Vec::new(),
                delivered: RefCell::new(Vec::new()),
                events: RefCell::new(Vec::new()),
                created: RefCell::new(Vec::new()),
                attach_results: RefCell::new(Vec::new()),
                timers: RefCell::new(Vec::new()),
                futex_waits: RefCell::new(Vec::new()),
                futex_wakes: RefCell::new(Vec::new()),
                cancels: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }

        fn deliver(&self, outcome: FutureReport) {
            self.delivered.borrow_mut().push(Ok(Box::new(ReportingFuture { outcome })));
        }
    }

    impl FuturesHost for FakeHost {
        fn is_waitset(&self, handle: FutureHandle) -> bool {
            self.record(format!("is_waitset {}", handle.pack()));
            self.waitsets.contains(&handle)
        }

        fn wait_future(&self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, ()> {
            self.record(format!("wait_future {}", handle.pack()));
            self.delivered.borrow_mut().remove(0)
        }

        fn is_completed(&self, handle: FutureHandle) -> bool {
            self.record(format!("is_completed {}", handle.pack()));
            self.completed.contains(&handle)
        }

        fn wait_waitset(&self, set: FutureHandle) -> Result<WaitEvent, ()> {
            self.record(format!("wait_waitset {}", set.pack()));
            self.events.borrow_mut().remove(0)
        }

        fn create_waitset(&self) -> Option<FutureHandle> {
            self.record("create_waitset".into());
            self.created.borrow_mut().remove(0)
        }

        fn attach(&self, set: FutureHandle, child: FutureHandle, tag: u32) -> Result<(), AttachError> {
            self.record(format!("attach {} {} {}", set.pack(), child.pack(), tag));
            self.attach_results.borrow_mut().remove(0)
        }

        fn detach(&self, set: FutureHandle, child: FutureHandle) -> Result<(), AttachError> {
            self.record(format!("detach {} {}", set.pack(), child.pack()));
            self.attach_results.borrow_mut().remove(0)
        }

        fn drop_waitset(&self, set: FutureHandle) {
            self.record(format!("drop_waitset {}", set.pack()));
        }

        fn timer_start(&self, millis: u64) -> Option<FutureHandle> {
            self.record(format!("timer_start {millis}"));
            self.timers.borrow_mut().remove(0).1
        }

        fn futex_wait(&self, at: UserAddr) -> Option<FutureHandle> {
            self.record(format!("futex_wait {}", at.0));
            self.futex_waits.borrow_mut().remove(0)
        }

        fn futex_wake(&self, at: UserAddr, count: usize) -> usize {
            self.record(format!("futex_wake {} {}", at.0, count));
            self.futex_wakes.borrow_mut().remove(0)
        }

        fn cancel(&self, handle: FutureHandle) -> Result<(), CancelError> {
            self.record(format!("cancel {}", handle.pack()));
            self.cancels.borrow_mut().remove(0)
        }
    }

    fn handle_at(index: u16) -> FutureHandle {
        FutureHandle::from_packed(index as usize).unwrap()
    }

    const NOT_A_TOKEN: usize = system::error::ERROR_BIT | 1;
    const SHAPED_BUT_ABSENT: usize = 0x7FFF_FFFF;

    #[test]
    fn decode_answers_invalid_handles_without_a_request() {
        assert!(matches!(decode(SyscallNum::IsFutureCompleted, NOT_A_TOKEN, 0, 0), Decoded::Reply(0)));
        assert!(matches!(
            decode(SyscallNum::WaitsetAttach, 0, NOT_A_TOKEN, 0),
            Decoded::Reply(value) if value == ErrorCode::WaitsetChildInvalid.to_reg()
        ));
        assert!(matches!(
            decode(SyscallNum::WaitsetDetach, 0, NOT_A_TOKEN, 0),
            Decoded::Reply(value) if value == ErrorCode::WaitsetChildInvalid.to_reg()
        ));
        assert!(matches!(
            decode(SyscallNum::WaitsetWait, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::WaitsetNotFound.to_reg()
        ));
        assert!(matches!(decode(SyscallNum::WaitsetDrop, NOT_A_TOKEN, 0, 0), Decoded::Reply(0)));
        assert!(matches!(decode(SyscallNum::WaitsetAttach, SHAPED_BUT_ABSENT, SHAPED_BUT_ABSENT, 3), Decoded::Request(Request::Attach { .. })));
    }

    #[test]
    fn wait_future_asks_the_registry_before_it_blocks() {
        let host = FakeHost { waitsets: vec![handle_at(3)], ..FakeHost::new() };
        let value = handle(&host, &FakeUserMemory::new(), Request::WaitFuture { handle: handle_at(3), out_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::WaitsetLeafRequired.to_reg());
        assert_eq!(host.calls(), vec![format!("is_waitset {}", handle_at(3).pack())]);
    }

    #[test]
    fn wait_future_of_a_consumed_future_reports_already_consumed() {
        let host = FakeHost::new();
        host.delivered.borrow_mut().push(Err(()));
        let value = handle(&host, &FakeUserMemory::new(), Request::WaitFuture { handle: handle_at(4), out_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::FutureAlreadyConsumed.to_reg());
        assert_eq!(
            host.calls(),
            vec![format!("is_waitset {}", handle_at(4).pack()), format!("wait_future {}", handle_at(4).pack())]
        );
    }

    #[test]
    fn wait_future_writes_a_message_only_with_an_out_pointer() {
        let message = Message::new(7, &[0x11; MESSAGE_PAYLOAD_BYTES]);

        let host = FakeHost::new();
        host.deliver(FutureReport::Message(message));
        let fake = FakeUserMemory::new();
        let at = fake.alloc(core::mem::size_of::<Message>());
        assert_eq!(handle(&host, &fake, Request::WaitFuture { handle: handle_at(5), out_ptr: UserAddr(at) }), 0);
        let mut written = vec![0u8; core::mem::size_of::<Message>()];
        written[0..4].copy_from_slice(&7u32.to_le_bytes());
        written[4..].copy_from_slice(&[0x11; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(fake.writes(), vec![(at, written.clone())]);
        assert_eq!(fake.bytes_at(at, written.len()), written);

        let host = FakeHost::new();
        host.deliver(FutureReport::Message(message));
        let fake = FakeUserMemory::new();
        assert_eq!(handle(&host, &fake, Request::WaitFuture { handle: handle_at(5), out_ptr: UserAddr(0) }), 0);
        assert!(fake.writes().is_empty());
        assert_eq!(
            host.calls(),
            vec![format!("is_waitset {}", handle_at(5).pack()), format!("wait_future {}", handle_at(5).pack())]
        );
    }

    #[test]
    fn wait_future_writes_a_status_but_a_failure_writes_nothing() {
        let host = FakeHost::new();
        host.deliver(FutureReport::Status(-3));
        let fake = FakeUserMemory::new();
        let at = fake.alloc(4);
        let value = handle(&host, &fake, Request::WaitFuture { handle: handle_at(6), out_ptr: UserAddr(at) });
        assert_eq!(value, 0);
        assert_eq!(fake.writes(), vec![(at, (-3i32).to_le_bytes().to_vec())]);

        let host = FakeHost::new();
        host.deliver(FutureReport::Failed(ErrorCode::IpcReceiveNoMessagesAvailable));
        let fake = FakeUserMemory::new();
        let sentinel = fake.alloc(4);
        fake.put_bytes(sentinel, &(-9i32).to_le_bytes());
        let value = handle(&host, &fake, Request::WaitFuture { handle: handle_at(6), out_ptr: UserAddr(sentinel) });
        assert_eq!(value, ErrorCode::IpcReceiveNoMessagesAvailable.to_reg());
        assert!(fake.writes().is_empty());
        assert_eq!(fake.bytes_at(sentinel, 4), (-9i32).to_le_bytes());
    }

    #[test]
    fn wait_future_of_a_bare_future_returns_zero() {
        let host = FakeHost::new();
        host.deliver(FutureReport::Nothing);
        let value = handle(&host, &FakeUserMemory::new(), Request::WaitFuture { handle: handle_at(7), out_ptr: UserAddr(0) });
        assert_eq!(value, 0);
    }

    #[test]
    fn is_completed_answers_the_host() {
        let host = FakeHost { completed: vec![handle_at(8)], ..FakeHost::new() };
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::IsCompleted { handle: handle_at(8) }), 1);
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::IsCompleted { handle: handle_at(9) }), 0);
    }

    #[test]
    fn create_waitset_packs_or_reports_capacity() {
        let host = FakeHost::new();
        host.created.borrow_mut().push(Some(handle_at(10)));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::CreateWaitset), handle_at(10).pack());

        let host = FakeHost::new();
        host.created.borrow_mut().push(None);
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::CreateWaitset), ErrorCode::FutureCapacityExhausted.to_reg());
    }

    #[test]
    fn attach_and_detach_map_every_error() {
        let cases: [(fn() -> AttachError, ErrorCode); 4] = [
            (|| AttachError::ParentNotFound, ErrorCode::WaitsetNotFound),
            (|| AttachError::ChildInvalid, ErrorCode::WaitsetChildInvalid),
            (|| AttachError::NestingForbidden, ErrorCode::WaitsetNestingForbidden),
            (|| AttachError::Full, ErrorCode::WaitsetFull),
        ];
        for (make_error, code) in cases {
            let host = FakeHost::new();
            host.attach_results.borrow_mut().push(Err(make_error()));
            assert_eq!(
                handle(&host, &FakeUserMemory::new(), Request::Attach { set: handle_at(11), child: handle_at(12), tag: 7 }),
                code.to_reg()
            );
            host.attach_results.borrow_mut().push(Err(make_error()));
            assert_eq!(
                handle(&host, &FakeUserMemory::new(), Request::Detach { set: handle_at(11), child: handle_at(12) }),
                code.to_reg()
            );
        }
        let host = FakeHost::new();
        host.attach_results.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Attach { set: handle_at(11), child: handle_at(12), tag: 7 }), 0);
        assert_eq!(host.calls(), vec!["attach 11 12 7".to_string()]);

        let host = FakeHost::new();
        host.attach_results.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Detach { set: handle_at(11), child: handle_at(12) }), 0);
        assert_eq!(host.calls(), vec!["detach 11 12".to_string()]);
    }

    #[test]
    fn wait_waitset_writes_the_event_only_with_an_out_pointer() {
        let event = WaitEvent { child: 0x22, tag: 5 };

        let host = FakeHost::new();
        host.events.borrow_mut().push(Ok(event));
        let fake = FakeUserMemory::new();
        let at = fake.alloc(8);
        let value = handle(&host, &fake, Request::WaitWaitset { set: handle_at(13), out_ptr: UserAddr(at) });
        assert_eq!(value, 0);
        let mut written = vec![0u8; 8];
        written[0..4].copy_from_slice(&0x22u32.to_le_bytes());
        written[4..8].copy_from_slice(&5u32.to_le_bytes());
        assert_eq!(fake.writes(), vec![(at, written.clone())]);
        assert_eq!(fake.bytes_at(at, written.len()), written);

        let host = FakeHost::new();
        host.events.borrow_mut().push(Ok(event));
        let fake = FakeUserMemory::new();
        let value = handle(&host, &fake, Request::WaitWaitset { set: handle_at(13), out_ptr: UserAddr(0) });
        assert_eq!(value, 0);
        assert!(fake.writes().is_empty());

        let host = FakeHost::new();
        host.events.borrow_mut().push(Err(()));
        let value = handle(&host, &FakeUserMemory::new(), Request::WaitWaitset { set: handle_at(13), out_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::WaitsetNotFound.to_reg());
    }

    #[test]
    fn drop_waitset_answers_zero_through_the_host() {
        let host = FakeHost::new();
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::DropWaitset { set: handle_at(14) }), 0);
        assert_eq!(host.calls(), vec![format!("drop_waitset {}", handle_at(14).pack())]);
    }

    #[test]
    fn futex_wait_checks_the_value_before_registering() {
        let host = FakeHost::new();
        let fake = FakeUserMemory::new();
        let at = fake.alloc(8);
        fake.store(at, 9u32);

        assert_eq!(
            handle(&host, &fake, Request::FutexWait { at: UserAddr(at), expected: 4 }),
            ErrorCode::FutexValueMismatch.to_reg()
        );
        assert!(host.calls().is_empty());

        host.futex_waits.borrow_mut().push(Some(handle_at(20)));
        assert_eq!(
            handle(&host, &fake, Request::FutexWait { at: UserAddr(at), expected: 9 }),
            handle_at(20).pack()
        );
        assert_eq!(host.calls(), vec![format!("futex_wait {at}")]);
    }

    #[test]
    fn futex_wait_reports_capacity_and_invalid_addresses() {
        let host = FakeHost::new();
        let fake = FakeUserMemory::new();
        let at = fake.alloc(8);
        fake.store(at, 9u32);
        host.futex_waits.borrow_mut().push(None);
        assert_eq!(
            handle(&host, &fake, Request::FutexWait { at: UserAddr(at), expected: 9 }),
            ErrorCode::FutureCapacityExhausted.to_reg()
        );
        assert_eq!(
            handle(&host, &fake, Request::FutexWait { at: UserAddr(0), expected: 9 }),
            ErrorCode::UserPointerInvalid.to_reg()
        );
    }

    #[test]
    fn futex_wake_validates_the_word_and_returns_the_host_count() {
        let host = FakeHost::new();
        let fake = FakeUserMemory::new();
        let at = fake.alloc(8);
        fake.store(at, 9u32);
        host.futex_wakes.borrow_mut().push(0);
        assert_eq!(handle(&host, &fake, Request::FutexWake { at: UserAddr(at), count: 3 }), 0);
        assert_eq!(host.calls(), vec![format!("futex_wake {at} 3")]);
        assert_eq!(
            handle(&host, &fake, Request::FutexWake { at: UserAddr(0), count: 3 }),
            ErrorCode::UserPointerInvalid.to_reg()
        );
    }

    #[test]
    fn decode_carries_any_millis_without_rejection() {
        assert!(matches!(decode(SyscallNum::TimerStart, 0, 0, 0), Decoded::Request(Request::TimerStart { millis: 0 })));
        assert!(matches!(
            decode(SyscallNum::TimerStart, 50, 0, 0),
            Decoded::Request(Request::TimerStart { millis: 50 })
        ));
        assert!(matches!(
            decode(SyscallNum::TimerStart, u64::MAX as usize, 0, 0),
            Decoded::Request(Request::TimerStart { millis: u64::MAX })
        ));
    }

    #[test]
    fn timer_start_packs_the_handle_or_reports_capacity() {
        let host = FakeHost::new();
        host.timers.borrow_mut().push((50, Some(handle_at(15))));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::TimerStart { millis: 50 }), handle_at(15).pack());
        assert_eq!(host.calls(), vec!["timer_start 50".to_string()]);

        let host = FakeHost::new();
        host.timers.borrow_mut().push((0, None));
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::TimerStart { millis: 0 }),
            ErrorCode::FutureCapacityExhausted.to_reg()
        );
        assert_eq!(host.calls(), vec!["timer_start 0".to_string()]);
    }

    #[test]
    fn decode_answers_an_invalid_cancel_handle_with_already_consumed() {
        assert!(matches!(
            decode(SyscallNum::FutureCancel, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::FutureAlreadyConsumed.to_reg()
        ));
        let handle = handle_at(16);
        assert!(matches!(
            decode(SyscallNum::FutureCancel, handle.pack(), 0, 0),
            Decoded::Request(Request::Cancel { handle: decoded }) if decoded == handle
        ));
    }

    #[test]
    fn cancel_maps_every_answer() {
        let host = FakeHost::new();
        host.cancels.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Cancel { handle: handle_at(16) }), 0);
        assert_eq!(host.calls(), vec![format!("cancel {}", handle_at(16).pack())]);

        let cases: [(fn() -> CancelError, ErrorCode); 3] = [
            (|| CancelError::Consumed, ErrorCode::FutureAlreadyConsumed),
            (|| CancelError::NotCancellable, ErrorCode::FutureNotCancellable),
            (|| CancelError::AlreadyCompleted, ErrorCode::FutureAlreadyCompleted),
        ];
        for (make_error, code) in cases {
            let host = FakeHost::new();
            host.cancels.borrow_mut().push(Err(make_error()));
            assert_eq!(
                handle(&host, &FakeUserMemory::new(), Request::Cancel { handle: handle_at(17) }),
                code.to_reg()
            );
        }
    }
}
