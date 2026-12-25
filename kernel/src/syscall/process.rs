use crate::elf::ElfError;
use crate::handle::FutureHandle;
use crate::lifecycle::KillError;
use crate::task::{first_argument, validate_arguments_blob};
use super::user_memory::{UserAddr, UserMemError, UserMemory};
use alloc::vec;
use alloc::vec::Vec;
use system::error::ErrorCode;
use system::syscall_numbers::SyscallNum;

use super::Decoded;
pub(crate) trait ProcessHost {
    fn print(&self, text: &str);

    fn now(&self) -> u64;

    fn spawn(&self, entry: usize, argument: usize) -> Option<FutureHandle>;

    fn task_yield(&self);

    fn terminate(&self, status: i32) -> !;

    fn load_elf(&self, name: &str, elf: &[u8], arguments_blob: Vec<u8>) -> Result<FutureHandle, ElfError>;

    fn kill(&self, completion: FutureHandle) -> Result<(), KillError>;
}

pub(crate) enum Request {
    Print {
        text_ptr: UserAddr,
        len: usize,
    },
    Now,
    Spawn {
        entry: usize,
        argument: usize,
    },
    Yield,
    Exit {
        status: i32,
    },
    LoadElf {
        elf_ptr: UserAddr,
        elf_len: usize,
        blob_ptr: UserAddr,
        blob_len: usize,
    },
    Kill {
        completion: FutureHandle,
    },
}


pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, arg3: usize, arg4: usize) -> Decoded<Request> {
    match request {
        SyscallNum::Print => Decoded::Request(Request::Print { text_ptr: UserAddr(arg1), len: arg2 }),
        SyscallNum::Now => Decoded::Request(Request::Now),
        SyscallNum::Spawn => Decoded::Request(Request::Spawn { entry: arg1, argument: arg2 }),
        SyscallNum::Yield => Decoded::Request(Request::Yield),
        SyscallNum::Exit => match system::exit::status_for_exit_request(arg1 as u32) {
            Some(status) => Decoded::Request(Request::Exit { status }),
            None => Decoded::Reply(ErrorCode::ExitCodeOutOfRange.to_reg()),
        },
        SyscallNum::LoadElf => {
            if arg1 == 0 {
                Decoded::Reply(u64::MAX as usize)
            } else {
                Decoded::Request(Request::LoadElf { elf_ptr: UserAddr(arg1), elf_len: arg2, blob_ptr: UserAddr(arg3), blob_len: arg4 })
            }
        }
        SyscallNum::Kill => match FutureHandle::from_packed(arg1) {
            Some(completion) => Decoded::Request(Request::Kill { completion }),
            None => Decoded::Reply(ErrorCode::TaskKillTargetTerminated.to_reg()),
        },
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: ProcessHost>(host: &H, user: &impl UserMemory, request: Request) -> usize {
    match request {
        Request::Print { text_ptr, len } => match print_text(host, user, text_ptr, len) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
        Request::Now => host.now() as usize,
        Request::Spawn { entry, argument } => match host.spawn(entry, argument) {
            Some(handle) => handle.pack(),
            None => u64::MAX as usize,
        },
        Request::Yield => {
            host.task_yield();
            0
        }
        Request::Exit { status } => host.terminate(status),
        Request::LoadElf { elf_ptr, elf_len, blob_ptr, blob_len } => {
            let elf_bytes: &[u8] = match user.read_image(elf_ptr, elf_len) {
                Ok(bytes) => bytes,
                Err(error) => return error.to_reg(),
            };
            if blob_len > system::args::MAX_ARGUMENT_BYTES {
                return ErrorCode::ElfArgumentLimitExceeded.to_reg();
            }
            if blob_ptr.0 == 0 || blob_len == 0 {
                return ErrorCode::ElfArgumentBlobMalformed.to_reg();
            }
            let mut blob = vec![0u8; blob_len];
            if let Err(error) = user.copy_in(blob_ptr, &mut blob) {
                return error.to_reg();
            }
            if let Err(code) = validate_arguments_blob(&blob) {
                return code.to_reg();
            }
            let Some(name) = first_argument(&blob) else {
                return ErrorCode::ElfArgumentBlobMalformed.to_reg();
            };
            match host.load_elf(name, elf_bytes, blob.clone()) {
                Ok(handle) => handle.pack(),
                Err(_) => u64::MAX as usize,
            }
        }
        Request::Kill { completion } => match host.kill(completion) {
            Ok(()) => 0,
            Err(KillError::TargetTerminated) => ErrorCode::TaskKillTargetTerminated.to_reg(),
            Err(KillError::TargetRunning) => ErrorCode::TaskKillTargetRunning.to_reg(),
        },
    }
}

const PRINT_CHUNK_BYTES: usize = 128;
const REPLACEMENT_CHAR: &str = "\u{FFFD}";

fn print_text<H: ProcessHost>(host: &H, user: &impl UserMemory, text_ptr: UserAddr, len: usize) -> Result<(), UserMemError> {
    if len == 0 {
        host.print("");
        return Ok(());
    }
    user.validate_span(text_ptr, len)?;
    let mut buffer = [0u8; PRINT_CHUNK_BYTES];
    let mut carried: usize = 0;
    let mut offset: usize = 0;
    while offset < len {
        let remaining = len - offset;
        let want = core::cmp::min(PRINT_CHUNK_BYTES - carried, remaining);
        let chunk_at = text_ptr.0.checked_add(offset).ok_or(UserMemError::InvalidAddress)?;
        user.copy_in(UserAddr(chunk_at), &mut buffer[carried..carried + want])?;
        let filled = carried + want;
        let mut pos: usize = 0;
        while pos < filled {
            match core::str::from_utf8(&buffer[pos..filled]) {
                Ok(text) => {
                    host.print(text);
                    carried = 0;
                    pos = filled;
                }
                Err(error) => {
                    let valid = pos + error.valid_up_to();
                    let prefix = core::str::from_utf8(&buffer[pos..valid]).unwrap_or(REPLACEMENT_CHAR);
                    if !prefix.is_empty() {
                        host.print(prefix);
                    }
                    match error.error_len() {
                        Some(invalid) => {
                            host.print(REPLACEMENT_CHAR);
                            carried = 0;
                            pos = valid + invalid;
                        }
                        None => {
                            buffer.copy_within(valid..filled, 0);
                            carried = filled - valid;
                            pos = filled;
                        }
                    }
                }
            }
        }
        offset += want;
    }
    if carried > 0 {
        host.print(REPLACEMENT_CHAR);
    }
    Ok(())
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
        spawns: RefCell<Vec<Option<FutureHandle>>>,
        loads: RefCell<Vec<Result<FutureHandle, ElfError>>>,
        elfs: RefCell<Vec<Vec<u8>>>,
        kills: RefCell<Vec<Result<(), KillError>>>,
        clock: u64,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                spawns: RefCell::new(Vec::new()),
                loads: RefCell::new(Vec::new()),
                elfs: RefCell::new(Vec::new()),
                kills: RefCell::new(Vec::new()),
                clock: 1234,
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }
    }

    impl ProcessHost for FakeHost {
        fn print(&self, text: &str) {
            self.record(format!("print {text}"));
        }

        fn now(&self) -> u64 {
            self.record("now".into());
            self.clock
        }

        fn spawn(&self, entry: usize, argument: usize) -> Option<FutureHandle> {
            self.record(format!("spawn {entry} {argument}"));
            self.spawns.borrow_mut().remove(0)
        }

        fn task_yield(&self) {
            self.record("yield".into());
        }

        fn terminate(&self, status: i32) -> ! {
            self.record(format!("terminate {status}"));
            panic!("fake-host-terminate {status}");
        }

        fn load_elf(&self, name: &str, elf: &[u8], arguments_blob: Vec<u8>) -> Result<FutureHandle, ElfError> {
            self.record(format!("load_elf {name} elf={} blob={}", elf.len(), arguments_blob.len()));
            self.elfs.borrow_mut().push(elf.to_vec());
            self.loads.borrow_mut().remove(0)
        }

        fn kill(&self, completion: FutureHandle) -> Result<(), KillError> {
            self.record(format!("kill {}", completion.pack()));
            self.kills.borrow_mut().remove(0)
        }
    }

    const NOT_A_TOKEN: usize = system::error::ERROR_BIT | 1;
    const SHAPED_BUT_ABSENT: usize = 0x7FFF_FFFF;

    #[test]
    fn decode_answers_the_register_only_rejections() {
        assert!(matches!(decode(SyscallNum::Now, 0, 0, 0, 0), Decoded::Request(Request::Now)));
        assert!(matches!(decode(SyscallNum::Yield, 0, 0, 0, 0), Decoded::Request(Request::Yield)));
        assert!(matches!(decode(SyscallNum::Print, 0x900, 5, 0, 0), Decoded::Request(Request::Print { text_ptr: UserAddr(0x900), len: 5 })));
        assert!(matches!(decode(SyscallNum::Spawn, 0x1000, 0x2000, 0, 0), Decoded::Request(Request::Spawn { entry: 0x1000, argument: 0x2000 })));
    }

    #[test]
    fn decode_answers_out_of_range_exit_and_null_elf_cell_and_untokenized_kill() {
        assert!(matches!(
            decode(SyscallNum::Exit, 0x100_0000, 0, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::ExitCodeOutOfRange.to_reg()
        ));
        assert!(matches!(decode(SyscallNum::Exit, 7, 0, 0, 0), Decoded::Request(Request::Exit { status }) if status == 7));
        assert!(matches!(decode(SyscallNum::LoadElf, 0, 0, 0, 0), Decoded::Reply(value) if value == u64::MAX as usize));
        assert!(matches!(
            decode(SyscallNum::Kill, NOT_A_TOKEN, 0, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::TaskKillTargetTerminated.to_reg()
        ));
    }

    #[test]
    fn print_reads_then_prints_and_now_and_yield_pass_through() {
        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        fake.put_bytes(text, b"hello");
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(text), len: 5 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["print hello".to_string()]);

        let host = FakeHost::new();
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Now), 1234);
        let host = FakeHost::new();
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Yield), 0);
        assert_eq!(host.calls(), vec!["yield".to_string()]);
    }

    #[test]
    fn print_passes_zero_length_and_multibyte_text_through_unchanged() {
        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(text), len: 0 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["print ".to_string()]);

        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        fake.put_bytes(text, "héllo".as_bytes());
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(text), len: 6 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["print héllo".to_string()]);
    }

    #[test]
    fn print_replaces_an_invalid_byte_and_a_truncated_tail_with_the_replacement_char() {
        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        fake.put_bytes(text, b"ab\xFFcd");
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(text), len: 5 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["print ab".to_string(), "print \u{FFFD}".to_string(), "print cd".to_string()]);

        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        fake.put_bytes(text, b"abc\xC3");
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(text), len: 4 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["print abc".to_string(), "print \u{FFFD}".to_string()]);
    }

    #[test]
    fn print_loses_nothing_when_a_code_point_splits_across_two_calls() {
        let fake = FakeUserMemory::new();
        let head = fake.alloc(8);
        fake.put_bytes(head, b"ab\xC3");
        let host = FakeHost::new();
        assert_eq!(handle(&host, &fake, Request::Print { text_ptr: UserAddr(head), len: 3 }), 0);

        let tail = fake.alloc(16);
        fake.put_bytes(tail, b"\xA9 rest\n");
        assert_eq!(handle(&host, &fake, Request::Print { text_ptr: UserAddr(tail), len: 7 }), 0);

        let printed: String = host.calls().iter().map(|call| call.strip_prefix("print ").unwrap_or(call.as_str()).to_string()).collect();
        assert_eq!(printed, format!("ab\u{FFFD}\u{FFFD} rest\n"), "every byte of both calls reaches the console; a stateless Print cannot rejoin the split code point, so each fragment carries its own replacement char");
    }

    #[test]
    fn print_matches_the_lossy_conversion_across_a_chunk_boundary() {
        let mut input: Vec<u8> = vec![b'a'; 127];
        input.extend_from_slice(b"\xC3\xA9x\xFF");
        let fake = FakeUserMemory::new();
        let at = fake.alloc(input.len());
        fake.put_bytes(at, &input);
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(at), len: input.len() });
        assert_eq!(value, 0);
        let printed: String = host.calls().iter().map(|call| call.strip_prefix("print ").unwrap_or(call.as_str()).to_string()).collect();
        assert_eq!(printed, String::from_utf8_lossy(&input), "the split é completes across the chunk boundary and the single invalid byte yields exactly one replacement char");
    }

    #[test]
    fn print_answers_the_pointer_code_for_a_span_that_overflows_before_any_output() {
        let host = FakeHost::new();
        let value = handle(&host, &FakeUserMemory::new(), Request::Print { text_ptr: UserAddr(0x10), len: usize::MAX });
        assert_eq!(value, ErrorCode::UserPointerInvalid.to_reg());
        assert!(host.calls().is_empty(), "the whole-span check answers before the first chunk copy");
    }

    #[test]
    fn print_carries_a_multibyte_sequence_across_the_chunk_boundary() {
        let mut text = "a".repeat(126);
        text.push('€');
        text.push_str("tail");
        let fake = FakeUserMemory::new();
        let at = fake.alloc(text.len());
        fake.put_bytes(at, text.as_bytes());
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Print { text_ptr: UserAddr(at), len: text.len() });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec![format!("print {}", "a".repeat(126)), "print €tail".to_string()]);
    }

    #[test]
    fn spawn_packs_or_answers_max() {
        let host = FakeHost::new();
        let future = FutureHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        host.spawns.borrow_mut().push(Some(future));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Spawn { entry: 0x1000, argument: 0x2000 }), future.pack());
        assert_eq!(host.calls(), vec!["spawn 4096 8192".to_string()]);

        let host = FakeHost::new();
        host.spawns.borrow_mut().push(None);
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Spawn { entry: 0x1000, argument: 0x2000 }), u64::MAX as usize);
    }

    #[test]
    fn load_elf_borrows_the_image_before_the_blob_checks() {
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(0), blob_len: 0 });
        assert_eq!(value, ErrorCode::ElfArgumentBlobMalformed.to_reg());
        assert!(host.calls().is_empty());

        let value = handle(
            &host,
            &fake,
            Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(0x900), blob_len: system::args::MAX_ARGUMENT_BYTES + 1 },
        );
        assert_eq!(value, ErrorCode::ElfArgumentLimitExceeded.to_reg());
    }

    #[test]
    fn load_elf_answers_the_pointer_code_for_an_image_the_adapter_refuses() {
        let blob = b"app\0";
        let fake = FakeUserMemory::new();
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(0x10), elf_len: 4, blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, ErrorCode::UserPointerInvalid.to_reg(), "an image outside the address space answers the pointer code before the host");
        assert!(host.calls().is_empty());
    }

    #[test]
    fn load_elf_answers_the_pointer_code_before_the_blob_limit_for_a_refused_image() {
        let fake = FakeUserMemory::new();
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(0x10), elf_len: 4, blob_ptr: UserAddr(0x900), blob_len: system::args::MAX_ARGUMENT_BYTES + 1 });
        assert_eq!(value, ErrorCode::UserPointerInvalid.to_reg(), "the image borrow runs before the blob checks, the order syscall-edge.md's invariant states");
        assert!(host.calls().is_empty());
    }

    #[test]
    fn load_elf_of_an_empty_image_hands_the_host_no_bytes_and_fails() {
        let blob = b"app\0";
        let fake = FakeUserMemory::new();
        let blob_ptr = fake.alloc(blob.len());
        fake.put_bytes(blob_ptr, blob);
        let host = FakeHost::new();
        host.loads.borrow_mut().push(Err(ElfError::TooSmall));
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(0), elf_len: 0, blob_ptr: UserAddr(blob_ptr), blob_len: blob.len() });
        assert_eq!(value, u64::MAX as usize);
        assert_eq!(host.calls(), vec!["load_elf app elf=0 blob=4".to_string()], "a zero-length image reaches the host, which rejects it as TooSmall");
    }

    #[test]
    fn load_elf_validates_the_blob_then_hands_name_and_bytes_to_the_host() {
        let blob = b"rxfs --doom\0";
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let host = FakeHost::new();
        let future = FutureHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        host.loads.borrow_mut().push(Ok(future));
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, future.pack());
        assert_eq!(host.calls(), vec!["load_elf rxfs --doom elf=4 blob=12".to_string()]);
    }

    #[test]
    fn load_elf_hands_the_host_the_exact_elf_bytes() {
        let image = b"\x7FELF the image bytes";
        let blob = b"rxfs\0";
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(image.len());
        fake.put_bytes(elf_at, image);
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let host = FakeHost::new();
        let future = FutureHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        host.loads.borrow_mut().push(Ok(future));
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: image.len(), blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, future.pack());
        assert_eq!(host.elfs.borrow().as_slice(), &[image.to_vec()], "the exact image bytes reach the host, byte for byte");
    }

    #[test]
    fn load_elf_answers_the_length_limit_before_the_null_or_empty_check() {
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(0), blob_len: system::args::MAX_ARGUMENT_BYTES + 1 });
        assert_eq!(value, ErrorCode::ElfArgumentLimitExceeded.to_reg(), "a null pointer with an over-limit length answers the limit, so the limit check stays first");
        assert!(host.calls().is_empty());
    }

    #[test]
    fn load_elf_answers_malformed_for_an_empty_blob_at_a_valid_pointer() {
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(0x900), blob_len: 0 });
        assert_eq!(value, ErrorCode::ElfArgumentBlobMalformed.to_reg(), "a zero-length blob is malformed without ever consulting its pointer");
        assert!(host.calls().is_empty());
    }

    #[test]
    fn load_elf_runs_the_blob_validator_before_the_first_argument() {
        let blob = b"ab\0\0cd\0";
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, ErrorCode::ElfArgumentBlobMalformed.to_reg());
        assert!(host.calls().is_empty(), "the double terminator fails the validator before first_argument could yield 'ab'");
    }

    #[test]
    fn load_elf_answers_malformed_when_the_first_argument_is_not_utf8() {
        let blob = b"\xFF\0";
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, ErrorCode::ElfArgumentBlobMalformed.to_reg());
        assert!(host.calls().is_empty());
    }

    #[test]
    fn load_elf_answers_malformed_blobs_and_rejections() {
        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let blob = b"\0";
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, ErrorCode::ElfArgumentBlobMalformed.to_reg());

        let fake = FakeUserMemory::new();
        let elf_at = fake.alloc(4);
        fake.put_bytes(elf_at, b"ELF!");
        let host = FakeHost::new();
        host.loads.borrow_mut().push(Err(ElfError::CannotBeScheduled));
        let blob = b"game\0";
        let blob_at = fake.alloc(blob.len());
        fake.put_bytes(blob_at, blob);
        let value = handle(&host, &fake, Request::LoadElf { elf_ptr: UserAddr(elf_at), elf_len: 4, blob_ptr: UserAddr(blob_at), blob_len: blob.len() });
        assert_eq!(value, u64::MAX as usize);
    }

    #[test]
    fn kill_maps_both_errors_and_answers_zero_on_success() {
        let completion = FutureHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        let host = FakeHost::new();
        host.kills.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Kill { completion }), 0);

        let host = FakeHost::new();
        host.kills.borrow_mut().push(Err(KillError::TargetRunning));
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::Kill { completion }),
            ErrorCode::TaskKillTargetRunning.to_reg()
        );
    }

    #[test]
    #[should_panic(expected = "fake-host-terminate")]
    fn exit_diverges_through_the_host() {
        let host = FakeHost::new();
        handle(&host, &FakeUserMemory::new(), Request::Exit { status: 7 });
    }
}
