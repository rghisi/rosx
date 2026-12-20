use super::Decoded;
use system::error::ErrorCode;
use system::syscall_numbers::SyscallNum;

pub(crate) trait MmioHost {
    fn acquire(&self, raw_base: usize, raw_len: usize) -> Result<usize, ErrorCode>;

    fn release(&self, raw_base: usize, raw_len: usize) -> Result<(), ErrorCode>;
}

pub(crate) enum Request {
    Acquire {
        raw_base: usize,
        raw_len: usize,
    },
    Release {
        raw_base: usize,
        raw_len: usize,
    },
}

pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, _arg3: usize) -> Decoded<Request> {
    match request {
        SyscallNum::MmioAcquire => Decoded::Request(Request::Acquire { raw_base: arg1, raw_len: arg2 }),
        SyscallNum::MmioRelease => Decoded::Request(Request::Release { raw_base: arg1, raw_len: arg2 }),
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: MmioHost>(host: &H, request: Request) -> usize {
    match request {
        Request::Acquire { raw_base, raw_len } => match host.acquire(raw_base, raw_len) {
            Ok(base) => base,
            Err(error) => error.to_reg(),
        },
        Request::Release { raw_base, raw_len } => match host.release(raw_base, raw_len) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use std::format;
    use std::string::{String, ToString};
    use std::vec::Vec;

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        acquire_results: RefCell<Vec<Result<usize, ErrorCode>>>,
        release_results: RefCell<Vec<Result<(), ErrorCode>>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                acquire_results: RefCell::new(Vec::new()),
                release_results: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl MmioHost for FakeHost {
        fn acquire(&self, raw_base: usize, raw_len: usize) -> Result<usize, ErrorCode> {
            self.calls.borrow_mut().push(format!("acquire {raw_base} {raw_len}"));
            self.acquire_results.borrow_mut().remove(0)
        }

        fn release(&self, raw_base: usize, raw_len: usize) -> Result<(), ErrorCode> {
            self.calls.borrow_mut().push(format!("release {raw_base} {raw_len}"));
            self.release_results.borrow_mut().remove(0)
        }
    }

    #[test]
    fn decode_turns_every_mmio_call_into_a_request() {
        assert!(matches!(
            decode(SyscallNum::MmioAcquire, 0x1000_0000, 0x100, 0),
            Decoded::Request(Request::Acquire { raw_base: 0x1000_0000, raw_len: 0x100 })
        ));
        assert!(matches!(
            decode(SyscallNum::MmioRelease, 0x1000_0000, 0x100, 0),
            Decoded::Request(Request::Release { raw_base: 0x1000_0000, raw_len: 0x100 })
        ));
    }

    #[test]
    fn acquire_answers_the_granted_base_or_the_error() {
        let host = FakeHost::new();
        host.acquire_results.borrow_mut().push(Ok(0x1000_0000));
        assert_eq!(
            handle(&host, Request::Acquire { raw_base: 0x1000_0000, raw_len: 0x100 }),
            0x1000_0000
        );

        let host = FakeHost::new();
        host.acquire_results.borrow_mut().push(Err(ErrorCode::MmioRangeNotInPool));
        assert_eq!(
            handle(&host, Request::Acquire { raw_base: 0x2000_0000, raw_len: 0x10 }),
            ErrorCode::MmioRangeNotInPool.to_reg()
        );
        assert_eq!(
            host.calls(),
            vec!["acquire 536870912 16".to_string()]
        );
    }

    #[test]
    fn release_answers_zero_or_the_error() {
        let host = FakeHost::new();
        host.release_results.borrow_mut().push(Ok(()));
        assert_eq!(
            handle(&host, Request::Release { raw_base: 0x1000_0000, raw_len: 0x100 }),
            0
        );

        let host = FakeHost::new();
        host.release_results.borrow_mut().push(Err(ErrorCode::MmioAccessDenied));
        assert_eq!(
            handle(&host, Request::Release { raw_base: 0x1000_0000, raw_len: 0x100 }),
            ErrorCode::MmioAccessDenied.to_reg()
        );
    }
}
