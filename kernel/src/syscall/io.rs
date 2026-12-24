use super::user_memory::{UserAddr, UserMemory};
use system::error::ErrorCode;
use system::io::IoGrant;
use system::syscall_numbers::SyscallNum;

use super::Decoded;

pub(crate) trait IoHost {
    fn acquire(&self, raw_base: usize, raw_len: usize) -> Result<IoGrant, ErrorCode>;

    fn release(&self, raw_base: usize, raw_len: usize) -> Result<(), ErrorCode>;
}

pub(crate) enum Request {
    Acquire {
        raw_base: usize,
        raw_len: usize,
        out_ptr: UserAddr,
    },
    Release {
        raw_base: usize,
        raw_len: usize,
    },
}

pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, arg3: usize) -> Decoded<Request> {
    match request {
        SyscallNum::IoAcquire => Decoded::Request(Request::Acquire { raw_base: arg1, raw_len: arg2, out_ptr: UserAddr(arg3) }),
        SyscallNum::IoRelease => Decoded::Request(Request::Release { raw_base: arg1, raw_len: arg2 }),
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: IoHost>(host: &H, user: &impl UserMemory, request: Request) -> usize {
    match request {
        Request::Acquire { raw_base, raw_len, out_ptr } => {
            if out_ptr.0 == 0 {
                return ErrorCode::IoRequestInvalid.to_reg();
            }
            match host.acquire(raw_base, raw_len) {
                Ok(grant) => match user.write_io_grant(out_ptr, grant) {
                    Ok(()) => 0,
                    Err(error) => error.to_reg(),
                },
                Err(error) => error.to_reg(),
            }
        }
        Request::Release { raw_base, raw_len } => match host.release(raw_base, raw_len) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syscall::user_memory::tests::FakeUserMemory;
    use core::cell::RefCell;
    use std::format;
    use std::string::{String, ToString};
    use std::vec::Vec;

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        acquire_results: RefCell<Vec<Result<IoGrant, ErrorCode>>>,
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

    impl IoHost for FakeHost {
        fn acquire(&self, raw_base: usize, raw_len: usize) -> Result<IoGrant, ErrorCode> {
            self.calls.borrow_mut().push(format!("acquire {raw_base} {raw_len}"));
            self.acquire_results.borrow_mut().remove(0)
        }

        fn release(&self, raw_base: usize, raw_len: usize) -> Result<(), ErrorCode> {
            self.calls.borrow_mut().push(format!("release {raw_base} {raw_len}"));
            self.release_results.borrow_mut().remove(0)
        }
    }

    fn grant(base: usize, space: usize) -> IoGrant {
        IoGrant { base, space }
    }

    #[test]
    fn decode_turns_every_io_call_into_a_request() {
        assert!(matches!(
            decode(SyscallNum::IoAcquire, 0x1000_0000, 0x100, 0x900),
            Decoded::Request(Request::Acquire { raw_base: 0x1000_0000, raw_len: 0x100, out_ptr: UserAddr(0x900) })
        ));
        assert!(matches!(
            decode(SyscallNum::IoRelease, 0x1000_0000, 0x100, 0),
            Decoded::Request(Request::Release { raw_base: 0x1000_0000, raw_len: 0x100 })
        ));
    }

    #[test]
    fn acquire_writes_the_grant_through_the_out_pointer_and_answers_zero() {
        let host = FakeHost::new();
        host.acquire_results.borrow_mut().push(Ok(grant(0x1000_0000, 1)));
        let fake = FakeUserMemory::new();
        let at = fake.alloc(16);
        let value = handle(&host, &fake, Request::Acquire { raw_base: 0x1000_0000, raw_len: 0x100, out_ptr: UserAddr(at) });
        assert_eq!(value, 0);
        let expected_grant = grant(0x1000_0000, 1);
        let expected: Vec<u8> = [expected_grant.base, expected_grant.space].iter().flat_map(|word| word.to_le_bytes()).collect();
        assert_eq!(fake.bytes_at(at, core::mem::size_of::<IoGrant>()), expected);
        assert_eq!(host.calls(), vec!["acquire 268435456 256".to_string()]);
    }

    #[test]
    fn acquire_with_a_null_out_pointer_grants_nothing() {
        let host = FakeHost::new();
        let value = handle(&host, &FakeUserMemory::new(), Request::Acquire { raw_base: 0x1000_0000, raw_len: 0x100, out_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::IoRequestInvalid.to_reg());
        assert!(host.calls().is_empty());
    }

    #[test]
    fn acquire_answers_the_error_without_touching_the_out_pointer() {
        let host = FakeHost::new();
        host.acquire_results.borrow_mut().push(Err(ErrorCode::IoRangeNotInPool));
        let fake = FakeUserMemory::new();
        let at = fake.alloc(16);
        let value = handle(&host, &fake, Request::Acquire { raw_base: 0x2000_0000, raw_len: 0x10, out_ptr: UserAddr(at) });
        assert_eq!(value, ErrorCode::IoRangeNotInPool.to_reg());
        assert!(fake.writes().is_empty());
    }

    #[test]
    fn release_answers_zero_or_the_error() {
        let host = FakeHost::new();
        host.release_results.borrow_mut().push(Ok(()));
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::Release { raw_base: 0x1000_0000, raw_len: 0x100 }),
            0
        );

        let host = FakeHost::new();
        host.release_results.borrow_mut().push(Err(ErrorCode::IoAccessDenied));
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::Release { raw_base: 0x1000_0000, raw_len: 0x100 }),
            ErrorCode::IoAccessDenied.to_reg()
        );
    }
}
