use crate::kernel_services::services;
use core::alloc::Layout;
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

    fn take_boxed<T>(&self, at: UserAddr) -> T;

    fn write_wait_event(&self, at: UserAddr, event: WaitEvent);

    fn write_rom_ref(&self, at: UserAddr, view: RomRef);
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

    /// Reads a `kernel_box` cell and frees it through `dealloc_owned`: the cell
    /// is an `Alloc` block, so dropping it as a `Box` would route a small
    /// layout to Tier 1, which never handed it out.
    /// See docs/rationale/kernel-slab-heap.md and docs/rationale/user-memory-access.md.
    fn take_boxed<T>(&self, at: UserAddr) -> T {
        let value = self.peek::<T>(at);
        unsafe { services().memory_manager.dealloc_owned(at.0 as *mut u8, Layout::new::<T>()) };
        value
    }

    fn write_wait_event(&self, at: UserAddr, event: WaitEvent) {
        self.poke(at, event);
    }

    fn write_rom_ref(&self, at: UserAddr, view: RomRef) {
        self.poke(at, view);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use core::cell::Cell;

    pub(crate) struct FakeUserMemory {
        take_boxed_count: Cell<usize>,
    }

    impl FakeUserMemory {
        pub(crate) fn new() -> Self {
            Self { take_boxed_count: Cell::new(0) }
        }

        pub(crate) fn take_boxed_count(&self) -> usize {
            self.take_boxed_count.get()
        }
    }

    impl UserMemory for FakeUserMemory {
        fn read_str(&self, at: UserAddr, len: usize) -> &str {
            KernelUserMemory.read_str(at, len)
        }

        fn read_bytes(&self, at: UserAddr, len: usize) -> &[u8] {
            KernelUserMemory.read_bytes(at, len)
        }

        fn read_message(&self, at: UserAddr) -> &Message {
            KernelUserMemory.read_message(at)
        }

        fn write_message(&self, at: UserAddr, message: Message) {
            KernelUserMemory.write_message(at, message);
        }

        fn write_u32(&self, at: UserAddr, value: u32) {
            KernelUserMemory.write_u32(at, value);
        }

        fn write_i32(&self, at: UserAddr, value: i32) {
            KernelUserMemory.write_i32(at, value);
        }

        fn write_bytes_mut(&self, at: UserAddr, len: usize) -> &mut [u8] {
            KernelUserMemory.write_bytes_mut(at, len)
        }

        fn read_words(&self, at: UserAddr, count: usize) -> &[u16] {
            KernelUserMemory.read_words(at, count)
        }

        fn write_words_mut(&self, at: UserAddr, count: usize) -> &mut [u16] {
            KernelUserMemory.write_words_mut(at, count)
        }

        fn take_boxed<T>(&self, at: UserAddr) -> T {
            self.take_boxed_count.set(self.take_boxed_count.get() + 1);
            KernelUserMemory.peek::<T>(at)
        }

        fn write_wait_event(&self, at: UserAddr, event: WaitEvent) {
            KernelUserMemory.write_wait_event(at, event);
        }

        fn write_rom_ref(&self, at: UserAddr, view: RomRef) {
            KernelUserMemory.write_rom_ref(at, view);
        }
    }

    #[test]
    fn the_fake_writes_and_reads_values_through_its_arena() {
        let arena = &mut [0u8; 64];
        let base = arena.as_mut_ptr() as usize;
        let fake = FakeUserMemory::new();

        arena[0..5].copy_from_slice(b"hello");
        assert_eq!(fake.read_str(UserAddr(base), 5), "hello");

        fake.write_u32(UserAddr(base + 8), 0xABCD_EF01);
        fake.write_i32(UserAddr(base + 16), -7);
        assert_eq!(u32::from_le_bytes(arena[8..12].try_into().unwrap()), 0xABCD_EF01);
        assert_eq!(i32::from_le_bytes(arena[16..20].try_into().unwrap()), -7);
        assert_eq!(fake.read_bytes(UserAddr(base + 8), 4), &[0x01, 0xEF, 0xCD, 0xAB]);

        let message = Message::new(3, &[0x5A; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        fake.write_message(UserAddr(base), message);
        assert_eq!(*fake.read_message(UserAddr(base)), message);
    }

    #[test]
    fn read_words_sees_words_written_through_the_fake() {
        let arena = &mut [0u16; 8];
        let base = arena.as_mut_ptr() as usize;
        let fake = FakeUserMemory::new();
        let destination = fake.write_words_mut(UserAddr(base), 3);
        destination[0] = 1;
        destination[1] = 2;
        destination[2] = 3;
        assert_eq!(fake.read_words(UserAddr(base), 3), &[1, 2, 3]);
    }

    #[test]
    fn the_fake_reads_a_boxed_value_out_without_freeing_it() {
        let cell: &[u8] = b"service";
        let fake = FakeUserMemory::new();
        let taken: &[u8] = fake.take_boxed(UserAddr(&cell as *const &[u8] as usize));
        assert_eq!(taken, b"service");
        assert_eq!(fake.take_boxed_count(), 1);
    }
}
