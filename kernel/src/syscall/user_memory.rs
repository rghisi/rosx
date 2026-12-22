use crate::kernel_services::services;
use crate::memory::free_list_allocator::report_null_free;
use crate::ports::driven::ForGroupMemory;
use core::alloc::Layout;
use core::ptr::NonNull;
use system::io::IoGrant;
use system::ipc::Message;
use system::rom::RomRef;
use system::waitset::WaitEvent;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct UserAddr(pub(crate) usize);

pub(crate) trait UserMemory {
    fn read_str(&self, at: UserAddr, len: usize) -> &str;

    fn read_bytes(&self, at: UserAddr, len: usize) -> &[u8];

    fn read_message(&self, at: UserAddr) -> &Message;

    fn write_message(&self, at: UserAddr, message: Message);

    fn write_u32(&self, at: UserAddr, value: u32);

    fn write_i32(&self, at: UserAddr, value: i32);

    fn write_bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8];

    fn read_words(&self, at: UserAddr, count: usize) -> &[u16];

    fn write_words_mut(&self, at: UserAddr, count: usize) -> &mut [u16];

    fn take_boxed<T>(&self, at: UserAddr) -> Option<T>;

    fn write_wait_event(&self, at: UserAddr, event: WaitEvent);

    fn write_rom_ref(&self, at: UserAddr, view: RomRef);

    fn write_io_grant(&self, at: UserAddr, grant: IoGrant);
}

pub(crate) struct KernelUserMemory;

impl KernelUserMemory {
    /// Reads `T` bitwise from a user address. The kernel validates no pointer,
    /// range or alignment; the caller task is parked behind the borrow.
    /// See docs/rationale/user-memory-access.md.
    fn peek<T>(&self, at: UserAddr) -> T {
        unsafe { core::ptr::read(at.0 as *const T) }
    }

    /// Writes `value` bitwise to a user address under the same trust as `peek`.
    /// See docs/rationale/user-memory-access.md.
    fn poke<T>(&self, at: UserAddr, value: T) {
        unsafe { core::ptr::write(at.0 as *mut T, value) }
    }

    /// Views the `T` at a user address as a borrow, so no bytes are copied on
    /// the way to a manager call; the parked-task trust of `bytes` applies.
    /// See docs/rationale/user-memory-access.md.
    fn borrowed<T>(&self, at: UserAddr) -> &T {
        unsafe { &*(at.0 as *const T) }
    }

    /// Views `len` user bytes as a slice. One borrow at a time; the bytes are
    /// stable while the caller task is parked in its syscall.
    /// See docs/rationale/user-memory-access.md.
    fn bytes(&self, at: UserAddr, len: usize) -> &[u8] {
        unsafe { core::slice::from_raw_parts(at.0 as *const u8, len) }
    }

    /// Views `len` user bytes as a mutable slice; handing out overlapping
    /// borrows would be an aliasing violation the compiler cannot see.
    /// See docs/rationale/user-memory-access.md.
    fn bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(at.0 as *mut u8, len) }
    }

    /// Views `count` user words as a slice; the address must be two-aligned.
    /// See docs/rationale/user-memory-access.md.
    fn words(&self, at: UserAddr, count: usize) -> &[u16] {
        unsafe { core::slice::from_raw_parts(at.0 as *const u16, count) }
    }

    /// Views `count` user words as a mutable slice; the address must be
    /// two-aligned and one borrow must be live at a time.
    /// See docs/rationale/user-memory-access.md.
    fn words_mut(&self, at: UserAddr, count: usize) -> &mut [u16] {
        unsafe { core::slice::from_raw_parts_mut(at.0 as *mut u16, count) }
    }
}

impl UserMemory for KernelUserMemory {
    /// Accepts user bytes as a `&str` unchecked: user space owns the bytes and
    /// usrlib only passes UTF-8 it wrote. See docs/rationale/user-memory-access.md.
    fn read_str(&self, at: UserAddr, len: usize) -> &str {
        unsafe { core::str::from_utf8_unchecked(self.bytes(at, len)) }
    }

    fn read_bytes(&self, at: UserAddr, len: usize) -> &[u8] {
        self.bytes(at, len)
    }

    fn read_message(&self, at: UserAddr) -> &Message {
        self.borrowed(at)
    }

    fn write_message(&self, at: UserAddr, message: Message) {
        self.poke(at, message);
    }

    fn write_u32(&self, at: UserAddr, value: u32) {
        self.poke(at, value);
    }

    fn write_i32(&self, at: UserAddr, value: i32) {
        self.poke(at, value);
    }

    fn write_bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8] {
        self.bytes_mut(at, len)
    }

    fn read_words(&self, at: UserAddr, count: usize) -> &[u16] {
        self.words(at, count)
    }

    fn write_words_mut(&self, at: UserAddr, count: usize) -> &mut [u16] {
        self.words_mut(at, count)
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

    fn write_wait_event(&self, at: UserAddr, event: WaitEvent) {
        self.poke(at, event);
    }

    fn write_rom_ref(&self, at: UserAddr, view: RomRef) {
        self.poke(at, view);
    }

    fn write_io_grant(&self, at: UserAddr, grant: IoGrant) {
        self.poke(at, grant);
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
            assert!(at >= self.base && at - self.base + len <= ARENA_BYTES, "fake user address {at:#x}+{len} is outside its arena");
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
        fn read_str(&self, at: UserAddr, len: usize) -> &str {
            core::str::from_utf8(self.view::<u8>(at.0, len)).expect("fake user bytes must be valid UTF-8")
        }

        fn read_bytes(&self, at: UserAddr, len: usize) -> &[u8] {
            self.view::<u8>(at.0, len)
        }

        fn read_message(&self, at: UserAddr) -> &Message {
            &self.view::<Message>(at.0, 1)[0]
        }

        fn write_message(&self, at: UserAddr, message: Message) {
            self.poke(at, message);
        }

        fn write_u32(&self, at: UserAddr, value: u32) {
            self.view_mut::<u8>(at.0, 4).copy_from_slice(&value.to_le_bytes());
            self.record(at, &value.to_le_bytes());
        }

        fn write_i32(&self, at: UserAddr, value: i32) {
            self.view_mut::<u8>(at.0, 4).copy_from_slice(&value.to_le_bytes());
            self.record(at, &value.to_le_bytes());
        }

        fn write_bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8] {
            self.view_mut::<u8>(at.0, len)
        }

        fn read_words(&self, at: UserAddr, count: usize) -> &[u16] {
            self.view::<u16>(at.0, count)
        }

        fn write_words_mut(&self, at: UserAddr, count: usize) -> &mut [u16] {
            self.view_mut::<u16>(at.0, count)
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

        fn write_wait_event(&self, at: UserAddr, event: WaitEvent) {
            self.poke(at, event);
        }

        fn write_rom_ref(&self, at: UserAddr, rom_view: RomRef) {
            self.poke(at, rom_view);
        }

        fn write_io_grant(&self, at: UserAddr, grant: IoGrant) {
            self.poke(at, grant);
        }
    }

    #[test]
    fn the_fake_writes_and_reads_values_through_its_arena() {
        let fake = FakeUserMemory::new();
        let text = fake.alloc(8);
        fake.put_bytes(text, b"hello");
        assert_eq!(fake.read_str(UserAddr(text), 5), "hello");

        let word = fake.alloc(8);
        fake.write_u32(UserAddr(word), 0xABCD_EF01);
        assert_eq!(fake.read_bytes(UserAddr(word), 4), &[0x01, 0xEF, 0xCD, 0xAB]);
        let signed = fake.alloc(8);
        fake.write_i32(UserAddr(signed), -7);
        assert_eq!(i32::from_le_bytes(fake.bytes_at(signed, 4).try_into().unwrap()), -7);

        let message_at = fake.alloc(64);
        let message = Message::new(3, &[0x5A; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        fake.write_message(UserAddr(message_at), message);
        assert_eq!(*fake.read_message(UserAddr(message_at)), message);
    }

    #[test]
    fn the_fake_records_value_writes_with_their_addresses() {
        let fake = FakeUserMemory::new();
        let word = fake.alloc(8);
        let signed = fake.alloc(8);
        fake.write_u32(UserAddr(word), 0xDEAD);
        fake.write_i32(UserAddr(signed), -2);
        assert_eq!(fake.writes(), vec![(word, 0xDEADu32.to_le_bytes().to_vec()), (signed, (-2i32).to_le_bytes().to_vec())]);
    }

    #[test]
    fn read_words_sees_words_written_through_the_fake() {
        let fake = FakeUserMemory::new();
        let at = fake.alloc(8);
        let destination = fake.write_words_mut(UserAddr(at), 3);
        destination.copy_from_slice(&[1, 2, 3]);
        assert_eq!(fake.read_words(UserAddr(at), 3), &[1, 2, 3]);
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
        fake.write_message(UserAddr(message_at), message);

        let event = WaitEvent { child: 0xABCD_1234, tag: 5 };
        let event_at = fake.alloc(core::mem::size_of::<WaitEvent>());
        fake.write_wait_event(UserAddr(event_at), event);

        let rom = RomRef { start: 0x1_0000_0000, len: 64 };
        let rom_at = fake.alloc(core::mem::size_of::<RomRef>());
        fake.write_rom_ref(UserAddr(rom_at), rom);

        assert_eq!(*fake.read_message(UserAddr(message_at)), message);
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
    #[should_panic(expected = "outside its arena")]
    fn the_fake_refuses_addresses_outside_its_arena() {
        let fake = FakeUserMemory::new();
        let outside = fake.base + ARENA_BYTES;
        fake.read_bytes(UserAddr(outside), 1);
    }
}
