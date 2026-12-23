use crate::kernel_services::services;
use crate::memory::free_list_allocator::report_null_free;
use crate::ports::driven::ForGroupMemory;
use core::alloc::Layout;
use core::ptr::NonNull;
use system::error::ErrorCode;
use system::io::IoGrant;
use system::ipc::Message;
use system::rom::RomRef;
use system::waitset::WaitEvent;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct UserAddr(pub(crate) usize);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum UserMemError {
    InvalidAddress,
}

impl UserMemError {
    pub(crate) fn to_reg(self) -> usize {
        ErrorCode::UserPointerInvalid.to_reg()
    }
}

pub(crate) fn validate_range(at: UserAddr, len: usize, align: usize) -> Result<usize, UserMemError> {
    if len == 0 {
        return Ok(at.0);
    }
    if at.0 == 0 || at.0.checked_add(len).is_none() || at.0 % align != 0 {
        return Err(UserMemError::InvalidAddress);
    }
    Ok(at.0)
}

pub(crate) trait UserMemory {
    fn validate_span(&self, at: UserAddr, len: usize) -> Result<(), UserMemError>;

    fn copy_in(&self, at: UserAddr, dst: &mut [u8]) -> Result<(), UserMemError>;

    fn copy_out(&self, at: UserAddr, src: &[u8]) -> Result<(), UserMemError>;

    fn read_message(&self, at: UserAddr) -> Result<Message, UserMemError>;

    fn write_message(&self, at: UserAddr, message: &Message) -> Result<(), UserMemError>;

    fn write_u32(&self, at: UserAddr, value: u32) -> Result<(), UserMemError>;

    fn write_i32(&self, at: UserAddr, value: i32) -> Result<(), UserMemError>;

    fn write_wait_event(&self, at: UserAddr, event: WaitEvent) -> Result<(), UserMemError>;

    fn write_rom_ref(&self, at: UserAddr, view: RomRef) -> Result<(), UserMemError>;

    fn read_words(&self, at: UserAddr, dst: &mut [u16]) -> Result<(), UserMemError>;

    fn write_words(&self, at: UserAddr, src: &[u16]) -> Result<(), UserMemError>;

    fn take_boxed<T>(&self, at: UserAddr) -> Option<T>;

    fn write_io_grant(&self, at: UserAddr, grant: IoGrant) -> Result<(), UserMemError>;
}

pub(crate) struct KernelUserMemory;

impl KernelUserMemory {
    /// Reads `T` bitwise from a user address; callers validate the range
    /// and alignment first, `take_boxed` excepted.
    /// See docs/rationale/user-memory-access.md.
    fn peek<T>(&self, at: UserAddr) -> T {
        unsafe { core::ptr::read(at.0 as *const T) }
    }

    /// Writes `value` bitwise to a user address; callers validate the range
    /// and alignment first, `take_boxed` excepted.
    /// See docs/rationale/user-memory-access.md.
    fn poke<T>(&self, at: UserAddr, value: T) {
        unsafe { core::ptr::write(at.0 as *mut T, value) }
    }

    /// Copies `count` `T`s from a user address into a kernel slice; the
    /// caller validates the range and `align_of::<T>()` first.
    /// See docs/rationale/user-memory-access.md.
    fn peek_slice<T>(&self, at: usize, dst: &mut [T]) {
        if dst.is_empty() {
            return;
        }
        unsafe { core::ptr::copy_nonoverlapping(at as *const T, dst.as_mut_ptr(), dst.len()) };
    }

    /// Copies a kernel slice to a user address; the caller validates the
    /// range and `align_of::<T>()` first.
    /// See docs/rationale/user-memory-access.md.
    fn poke_slice<T>(&self, at: usize, src: &[T]) {
        if src.is_empty() {
            return;
        }
        unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), at as *mut T, src.len()) };
    }
}

impl UserMemory for KernelUserMemory {
    fn validate_span(&self, at: UserAddr, len: usize) -> Result<(), UserMemError> {
        validate_range(at, len, 1)?;
        Ok(())
    }

    fn copy_in(&self, at: UserAddr, dst: &mut [u8]) -> Result<(), UserMemError> {
        let start = validate_range(at, dst.len(), 1)?;
        self.peek_slice(start, dst);
        Ok(())
    }

    fn copy_out(&self, at: UserAddr, src: &[u8]) -> Result<(), UserMemError> {
        let start = validate_range(at, src.len(), 1)?;
        self.poke_slice(start, src);
        Ok(())
    }

    fn read_message(&self, at: UserAddr) -> Result<Message, UserMemError> {
        validate_range(at, core::mem::size_of::<Message>(), core::mem::align_of::<Message>())?;
        Ok(self.peek(at))
    }

    fn write_message(&self, at: UserAddr, message: &Message) -> Result<(), UserMemError> {
        validate_range(at, core::mem::size_of::<Message>(), core::mem::align_of::<Message>())?;
        self.poke(at, *message);
        Ok(())
    }

    fn write_u32(&self, at: UserAddr, value: u32) -> Result<(), UserMemError> {
        validate_range(at, core::mem::size_of::<u32>(), core::mem::align_of::<u32>())?;
        self.poke(at, value);
        Ok(())
    }

    fn write_i32(&self, at: UserAddr, value: i32) -> Result<(), UserMemError> {
        validate_range(at, core::mem::size_of::<i32>(), core::mem::align_of::<i32>())?;
        self.poke(at, value);
        Ok(())
    }

    fn write_wait_event(&self, at: UserAddr, event: WaitEvent) -> Result<(), UserMemError> {
        validate_range(at, core::mem::size_of::<WaitEvent>(), core::mem::align_of::<WaitEvent>())?;
        self.poke(at, event);
        Ok(())
    }

    fn write_rom_ref(&self, at: UserAddr, view: RomRef) -> Result<(), UserMemError> {
        validate_range(at, core::mem::size_of::<RomRef>(), core::mem::align_of::<RomRef>())?;
        self.poke(at, view);
        Ok(())
    }

    fn read_words(&self, at: UserAddr, dst: &mut [u16]) -> Result<(), UserMemError> {
        let start = validate_range(at, dst.len() * core::mem::size_of::<u16>(), core::mem::align_of::<u16>())?;
        self.peek_slice(start, dst);
        Ok(())
    }

    fn write_words(&self, at: UserAddr, src: &[u16]) -> Result<(), UserMemError> {
        let start = validate_range(at, src.len() * core::mem::size_of::<u16>(), core::mem::align_of::<u16>())?;
        self.poke_slice(start, src);
        Ok(())
    }

    /// Reads a `kernel_box` cell and frees it through `free_owned`: the cell
    /// is an `Alloc` block, so dropping it as a `Box` would route a small
    /// layout to Tier 1, which never handed it out. A cell at address zero is
    /// reported through `report_null_free` and returns `None`: no read of
    /// address zero, no free; each caller picks the answer. See
    /// docs/rationale/kernel-slab-heap.md and docs/rationale/user-memory-access.md.
    fn take_boxed<T>(&self, at: UserAddr) -> Option<T> {
        let Some(block) = NonNull::new(at.0 as *mut u8) else {
            report_null_free(core::mem::size_of::<T>());
            return None;
        };
        let value = self.peek::<T>(at);
        unsafe { services().memory_manager.free_owned(block, Layout::new::<T>()) };
        Some(value)
    }

    fn write_io_grant(&self, at: UserAddr, grant: IoGrant) -> Result<(), UserMemError> {
        validate_range(at, core::mem::size_of::<IoGrant>(), core::mem::align_of::<IoGrant>())?;
        self.poke(at, grant);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use core::cell::{Cell, RefCell};

    const ARENA_BYTES: usize = 16 * 1024;

    pub(crate) struct FakeUserMemory {
        base: usize,
        next: Cell<usize>,
        take_boxed_count: Cell<usize>,
        writes: RefCell<Vec<(usize, Vec<u8>)>>,
    }

    impl FakeUserMemory {
        pub(crate) fn new() -> Self {
            let arena = Box::leak(vec![0u8; ARENA_BYTES].into_boxed_slice());
            Self { base: arena.as_ptr() as usize, next: Cell::new(0), take_boxed_count: Cell::new(0), writes: RefCell::new(Vec::new()) }
        }

        pub(crate) fn alloc(&self, len: usize) -> usize {
            let at = self.base + self.next.get();
            assert!(len <= ARENA_BYTES - self.next.get(), "fake arena exhausted");
            self.next.set(self.next.get() + (len + 7) & !7);
            at
        }

        pub(crate) fn writes(&self) -> Vec<(usize, Vec<u8>)> {
            self.writes.borrow().clone()
        }

        pub(crate) fn take_boxed_count(&self) -> usize {
            self.take_boxed_count.get()
        }

        pub(crate) fn bytes_at(&self, at: usize, len: usize) -> Vec<u8> {
            self.view::<u8>(at, len).to_vec()
        }

        pub(crate) fn put_bytes(&self, at: usize, bytes: &[u8]) {
            self.view_mut::<u8>(at, bytes.len()).copy_from_slice(bytes);
        }

        pub(crate) fn put_words(&self, at: usize, words: &[u16]) {
            self.view_mut::<u16>(at, words.len()).copy_from_slice(words);
        }

        /// Stores a value — a `kernel_box` cell's fat pointer — bitwise in the
        /// arena, where `take_boxed` will read it back.
        /// See docs/rationale/user-memory-access.md.
        pub(crate) fn store<T>(&self, at: usize, value: T) {
            self.in_arena(at, core::mem::size_of::<T>());
            unsafe { core::ptr::write(at as *mut T, value) };
        }

        fn in_arena(&self, at: usize, len: usize) {
            assert!(self.within_arena(at, len), "fake user address {at:#x}+{len} is outside its arena");
        }

        fn within_arena(&self, at: usize, len: usize) -> bool {
            at >= self.base && at - self.base + len <= ARENA_BYTES
        }

        fn validated(&self, at: UserAddr, len: usize, align: usize) -> Result<usize, UserMemError> {
            let start = validate_range(at, len, align)?;
            if len > 0 && !self.within_arena(start, len) {
                return Err(UserMemError::InvalidAddress);
            }
            Ok(start)
        }

        /// Borrows `count` `T` from the fake's own arena; the production
        /// adapter's raw views mirrored one level up, on owned bytes.
        /// See docs/rationale/user-memory-access.md.
        fn view<T>(&self, at: usize, count: usize) -> &[T] {
            self.in_arena(at, count * core::mem::size_of::<T>());
            unsafe { core::slice::from_raw_parts(at as *const T, count) }
        }

        /// Mutably borrows `count` `T` from the fake's own arena, one borrow at
        /// a time exactly like the production adapter.
        /// See docs/rationale/user-memory-access.md.
        fn view_mut<T>(&self, at: usize, count: usize) -> &mut [T] {
            self.in_arena(at, count * core::mem::size_of::<T>());
            unsafe { core::slice::from_raw_parts_mut(at as *mut T, count) }
        }

        fn record(&self, at: UserAddr, bytes: &[u8]) {
            self.writes.borrow_mut().push((at.0, bytes.to_vec()));
        }

        fn poke<T>(&self, at: UserAddr, value: T) {
            self.store(at.0, value);
            let bytes = self.view::<u8>(at.0, core::mem::size_of::<T>());
            self.record(at, bytes);
        }
    }

    impl UserMemory for FakeUserMemory {
        fn validate_span(&self, at: UserAddr, len: usize) -> Result<(), UserMemError> {
            self.validated(at, len, 1)?;
            Ok(())
        }

        fn copy_in(&self, at: UserAddr, dst: &mut [u8]) -> Result<(), UserMemError> {
            let start = self.validated(at, dst.len(), 1)?;
            if !dst.is_empty() {
                dst.copy_from_slice(self.view::<u8>(start, dst.len()));
            }
            Ok(())
        }

        fn copy_out(&self, at: UserAddr, src: &[u8]) -> Result<(), UserMemError> {
            let start = self.validated(at, src.len(), 1)?;
            if !src.is_empty() {
                self.view_mut::<u8>(start, src.len()).copy_from_slice(src);
            }
            Ok(())
        }

        fn read_message(&self, at: UserAddr) -> Result<Message, UserMemError> {
            let start = self.validated(at, core::mem::size_of::<Message>(), core::mem::align_of::<Message>())?;
            Ok(self.view::<Message>(start, 1)[0])
        }

        fn write_message(&self, at: UserAddr, message: &Message) -> Result<(), UserMemError> {
            self.validated(at, core::mem::size_of::<Message>(), core::mem::align_of::<Message>())?;
            self.poke(at, *message);
            Ok(())
        }

        fn write_u32(&self, at: UserAddr, value: u32) -> Result<(), UserMemError> {
            let start = self.validated(at, core::mem::size_of::<u32>(), core::mem::align_of::<u32>())?;
            self.view_mut::<u8>(start, core::mem::size_of::<u32>()).copy_from_slice(&value.to_le_bytes());
            self.record(at, &value.to_le_bytes());
            Ok(())
        }

        fn write_i32(&self, at: UserAddr, value: i32) -> Result<(), UserMemError> {
            let start = self.validated(at, core::mem::size_of::<i32>(), core::mem::align_of::<i32>())?;
            self.view_mut::<u8>(start, core::mem::size_of::<i32>()).copy_from_slice(&value.to_le_bytes());
            self.record(at, &value.to_le_bytes());
            Ok(())
        }

        fn write_wait_event(&self, at: UserAddr, event: WaitEvent) -> Result<(), UserMemError> {
            self.validated(at, core::mem::size_of::<WaitEvent>(), core::mem::align_of::<WaitEvent>())?;
            self.poke(at, event);
            Ok(())
        }

        fn write_rom_ref(&self, at: UserAddr, rom_view: RomRef) -> Result<(), UserMemError> {
            self.validated(at, core::mem::size_of::<RomRef>(), core::mem::align_of::<RomRef>())?;
            self.poke(at, rom_view);
            Ok(())
        }

        fn read_words(&self, at: UserAddr, dst: &mut [u16]) -> Result<(), UserMemError> {
            let start = self.validated(at, dst.len() * core::mem::size_of::<u16>(), core::mem::align_of::<u16>())?;
            if !dst.is_empty() {
                dst.copy_from_slice(self.view::<u16>(start, dst.len()));
            }
            Ok(())
        }

        fn write_words(&self, at: UserAddr, src: &[u16]) -> Result<(), UserMemError> {
            let start = self.validated(at, src.len() * core::mem::size_of::<u16>(), core::mem::align_of::<u16>())?;
            if !src.is_empty() {
                self.view_mut::<u16>(start, src.len()).copy_from_slice(src);
            }
            Ok(())
        }

        /// Reads the value out of the arena without freeing it; the take count
        /// stands in for the production `dealloc_owned` of the cell.
        /// See docs/rationale/user-memory-access.md.
        fn take_boxed<T>(&self, at: UserAddr) -> Option<T> {
            self.take_boxed_count.set(self.take_boxed_count.get() + 1);
            if at.0 == 0 {
                return None;
            }
            self.in_arena(at.0, core::mem::size_of::<T>());
            Some(unsafe { core::ptr::read(at.0 as *const T) })
        }

        fn write_io_grant(&self, at: UserAddr, grant: IoGrant) -> Result<(), UserMemError> {
            self.validated(at, core::mem::size_of::<IoGrant>(), core::mem::align_of::<IoGrant>())?;
            self.poke(at, grant);
            Ok(())
        }
    }

    #[test]
    fn the_fake_writes_and_reads_values_through_its_arena() {
        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        fake.put_bytes(text, b"hello");
        let mut read_back = [0u8; 5];
        fake.copy_in(UserAddr(text), &mut read_back).unwrap();
        assert_eq!(&read_back, b"hello");

        let word = fake.alloc(8);
        fake.write_u32(UserAddr(word), 0xABCD_EF01).unwrap();
        let mut word_bytes = [0u8; 4];
        fake.copy_in(UserAddr(word), &mut word_bytes).unwrap();
        assert_eq!(word_bytes, [0x01, 0xEF, 0xCD, 0xAB]);

        let signed = fake.alloc(8);
        fake.write_i32(UserAddr(signed), -7).unwrap();
        let mut signed_bytes = [0u8; 4];
        fake.copy_in(UserAddr(signed), &mut signed_bytes).unwrap();
        assert_eq!(i32::from_le_bytes(signed_bytes), -7);

        let message_at = fake.alloc(64);
        let message = Message::new(3, &[0x5A; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        fake.write_message(UserAddr(message_at), &message).unwrap();
        assert_eq!(fake.read_message(UserAddr(message_at)).unwrap(), message);
    }

    #[test]
    fn the_fake_records_value_writes_with_their_addresses() {
        let fake = FakeUserMemory::new();
        let word = fake.alloc(8);
        let signed = fake.alloc(8);
        fake.write_u32(UserAddr(word), 0xDEAD).unwrap();
        fake.write_i32(UserAddr(signed), -2).unwrap();
        assert_eq!(fake.writes(), vec![(word, 0xDEADu32.to_le_bytes().to_vec()), (signed, (-2i32).to_le_bytes().to_vec())]);
    }

    #[test]
    fn read_words_sees_words_written_through_the_fake() {
        let fake = FakeUserMemory::new();
        let at = fake.alloc(8);
        let words = [1u16, 2, 3];
        fake.write_words(UserAddr(at), &words).unwrap();
        let mut read_back = [0u16; 3];
        fake.read_words(UserAddr(at), &mut read_back).unwrap();
        assert_eq!(read_back, words);
    }

    #[test]
    fn the_fake_reads_a_boxed_value_out_without_freeing_it() {
        let cell: &[u8] = b"service";
        let fake = FakeUserMemory::new();
        let at = fake.alloc(core::mem::size_of::<&[u8]>());
        fake.store(at, cell);
        let taken = fake.take_boxed::<&[u8]>(UserAddr(at)).unwrap();
        assert_eq!(taken, b"service");
        assert_eq!(fake.take_boxed_count(), 1);
    }

    #[test]
    fn take_boxed_on_a_zero_cell_is_reported_and_frees_nothing() {
        crate::kernel_services::init();
        <crate::memory::memory_manager::MemoryManager>::ensure_test_memory();
        let group = crate::task::GroupId::allocate();
        let bytes_before = services().memory_manager.group_bytes(group);
        let reports_before = crate::memory::free_list_allocator::BAD_FREE_COUNT.load(core::sync::atomic::Ordering::Relaxed);
        let taken: Option<&str> = KernelUserMemory.take_boxed(UserAddr(0));
        assert_eq!(
            taken, None,
            "a zero cell returns None for the caller to answer, without reading address zero"
        );
        assert_eq!(
            services().memory_manager.group_bytes(group),
            bytes_before,
            "a cell at address zero frees nothing"
        );
        assert_eq!(
            crate::memory::free_list_allocator::BAD_FREE_COUNT.load(core::sync::atomic::Ordering::Relaxed),
            reports_before + 1,
            "the zero cell reaches the BAD-FREE counter"
        );
    }

    #[test]
    fn the_fake_reads_back_what_it_recorded_writing() {
        let fake = FakeUserMemory::new();

        let message = Message::new(7, &[0x5A; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        let message_at = fake.alloc(core::mem::size_of::<Message>());
        fake.write_message(UserAddr(message_at), &message).unwrap();

        let event = WaitEvent { child: 0xABCD_1234, tag: 5 };
        let event_at = fake.alloc(core::mem::size_of::<WaitEvent>());
        fake.write_wait_event(UserAddr(event_at), event).unwrap();

        let rom = RomRef { start: 0x1_0000_0000, len: 64 };
        let rom_at = fake.alloc(core::mem::size_of::<RomRef>());
        fake.write_rom_ref(UserAddr(rom_at), rom).unwrap();

        assert_eq!(fake.read_message(UserAddr(message_at)).unwrap(), message);
        let read_event: WaitEvent = fake.take_boxed(UserAddr(event_at)).unwrap();
        let read_rom: RomRef = fake.take_boxed(UserAddr(rom_at)).unwrap();
        assert_eq!(read_event, event);
        assert_eq!(read_rom, rom);
        assert_eq!(
            fake.writes().iter().map(|(at, bytes)| (*at, bytes.len())).collect::<Vec<(usize, usize)>>(),
            vec![
                (message_at, core::mem::size_of::<Message>()),
                (event_at, core::mem::size_of::<WaitEvent>()),
                (rom_at, core::mem::size_of::<RomRef>()),
            ]
        );
    }

    #[test]
    fn the_fake_answers_an_error_for_addresses_outside_its_arena() {
        let fake = FakeUserMemory::new();
        let outside = fake.base + ARENA_BYTES;
        let mut buffer = [0u8; 1];
        assert_eq!(fake.copy_in(UserAddr(outside), &mut buffer), Err(UserMemError::InvalidAddress));
    }

    #[test]
    fn the_validating_methods_reject_a_null_address_before_any_copy() {
        let mut buffer = [0u8; 4];
        assert_eq!(KernelUserMemory.copy_in(UserAddr(0), &mut buffer), Err(UserMemError::InvalidAddress));
        assert_eq!(KernelUserMemory.copy_out(UserAddr(0), b"abcd"), Err(UserMemError::InvalidAddress));
    }

    #[test]
    fn a_range_that_overflows_usize_is_rejected() {
        let mut buffer = [0u8; 8];
        assert_eq!(KernelUserMemory.copy_in(UserAddr(usize::MAX - 2), &mut buffer), Err(UserMemError::InvalidAddress));
    }

    #[test]
    fn a_zero_length_access_never_consults_the_address() {
        assert_eq!(KernelUserMemory.copy_in(UserAddr(0), &mut []), Ok(()));
        assert_eq!(KernelUserMemory.copy_out(UserAddr(usize::MAX), &[]), Ok(()));
    }

    #[test]
    fn the_typed_methods_reject_misaligned_addresses_before_any_access() {
        assert_eq!(KernelUserMemory.write_u32(UserAddr(2), 0xABCD), Err(UserMemError::InvalidAddress));
        assert_eq!(KernelUserMemory.write_i32(UserAddr(3), -1), Err(UserMemError::InvalidAddress));
        assert_eq!(KernelUserMemory.write_wait_event(UserAddr(1), WaitEvent { child: 0, tag: 0 }), Err(UserMemError::InvalidAddress));
        let message = Message::new(1, &[0; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(KernelUserMemory.write_message(UserAddr(2), &message), Err(UserMemError::InvalidAddress));
        let mut words = [0u16; 2];
        assert_eq!(KernelUserMemory.read_words(UserAddr(3), &mut words), Err(UserMemError::InvalidAddress));
        assert_eq!(KernelUserMemory.write_words(UserAddr(1), &words), Err(UserMemError::InvalidAddress));
    }
}
