use super::user_memory::{UserAddr, UserMemory};
use system::error::ErrorCode;
use system::rom::RomRef;
use system::syscall_numbers::SyscallNum;

use super::Decoded;
pub(crate) trait RomHost {
    fn map(&self) -> Result<RomRef, ErrorCode>;

    fn release(&self) -> Result<usize, ErrorCode>;
}

pub(crate) enum Request {
    Map {
        out_ptr: UserAddr,
    },
    Release,
}


pub(crate) fn decode(request: SyscallNum, arg1: usize, _arg2: usize, _arg3: usize) -> Decoded<Request> {
    match request {
        SyscallNum::RomMap => Decoded::Request(Request::Map { out_ptr: UserAddr(arg1) }),
        SyscallNum::RomRelease => Decoded::Request(Request::Release),
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: RomHost>(host: &H, user: &impl UserMemory, request: Request) -> usize {
    match request {
        Request::Map { out_ptr } => match host.map() {
            Ok(view) => match user.write_rom_ref(out_ptr, view) {
                Ok(()) => 0,
                Err(error) => error.to_reg(),
            },
            Err(error) => error.to_reg(),
        },
        Request::Release => match host.release() {
            Ok(bytes) => bytes,
            Err(error) => error.to_reg(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syscall::user_memory::tests::FakeUserMemory;
    use core::cell::RefCell;
    use std::string::{String, ToString};
    use std::vec::Vec;

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        maps: RefCell<Vec<Result<RomRef, ErrorCode>>>,
        releases: RefCell<Vec<Result<usize, ErrorCode>>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                maps: RefCell::new(Vec::new()),
                releases: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }
    }

    impl RomHost for FakeHost {
        fn map(&self) -> Result<RomRef, ErrorCode> {
            self.record("map".into());
            self.maps.borrow_mut().remove(0)
        }

        fn release(&self) -> Result<usize, ErrorCode> {
            self.record("release".into());
            self.releases.borrow_mut().remove(0)
        }
    }

    #[test]
    fn decode_turns_both_rom_calls_into_requests() {
        assert!(matches!(decode(SyscallNum::RomMap, 0x900, 0, 0), Decoded::Request(Request::Map { out_ptr: UserAddr(0x900) })));
        assert!(matches!(decode(SyscallNum::RomRelease, 0, 0, 0), Decoded::Request(Request::Release)));
    }

    #[test]
    fn map_writes_the_view_through_user_memory_and_answers_zero() {
        let host = FakeHost::new();
        host.maps.borrow_mut().push(Ok(RomRef { start: 0x1000, len: 64 }));
        let fake = FakeUserMemory::new();
        let at = fake.alloc(16);
        let value = handle(&host, &fake, Request::Map { out_ptr: UserAddr(at) });
        assert_eq!(value, 0);
        let mut written = vec![0u8; 16];
        written[0..8].copy_from_slice(&0x1000u64.to_le_bytes());
        written[8..16].copy_from_slice(&64u64.to_le_bytes());
        assert_eq!(fake.writes(), vec![(at, written.clone())]);
        assert_eq!(fake.bytes_at(at, written.len()), written);
        assert_eq!(host.calls(), vec!["map".to_string()]);
    }

    #[test]
    fn map_answers_the_host_error_without_writing() {
        let host = FakeHost::new();
        host.maps.borrow_mut().push(Err(ErrorCode::RomNotOwner));
        let fake = FakeUserMemory::new();
        let sentinel = fake.alloc(16);
        fake.put_bytes(sentinel, &[0xAA; 16]);
        let value = handle(&host, &fake, Request::Map { out_ptr: UserAddr(sentinel) });
        assert_eq!(value, ErrorCode::RomNotOwner.to_reg());
        assert!(fake.writes().is_empty());
        assert_eq!(fake.bytes_at(sentinel, 16), [0xAA; 16]);
    }

    #[test]
    fn release_answers_the_host_bytes_or_error() {
        let host = FakeHost::new();
        host.releases.borrow_mut().push(Ok(4096));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Release), 4096);

        let host = FakeHost::new();
        host.releases.borrow_mut().push(Err(ErrorCode::RomNotOwner));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Release), ErrorCode::RomNotOwner.to_reg());
        assert_eq!(host.calls(), vec!["release".to_string()]);
    }
}
