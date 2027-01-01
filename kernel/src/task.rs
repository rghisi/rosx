use crate::platform::cpu::Cpu;
use crate::kernel::{kernel};
use crate::task::TaskState::{Blocked, Created, Ready, Running, Terminated};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt::{Display, Formatter};
use crate::elf::{inspect, load_into, ElfError};
use crate::handle::FutureHandle;
use crate::memory::program_memory::ProgramMemory;
use crate::platform::elf::ElfArch;
use crate::platform::memory::MemoryModel;
use crate::task_stack::{StackObservation, TaskStack, STACK_GUARD_BYTES};
use core::sync::atomic::{AtomicUsize, Ordering};
use system::args::{MAX_ARGUMENT_BYTES, MAX_ARGUMENT_COUNT};
use system::error::ErrorCode;

#[cfg(test)]
use crate::memory::memory_manager::MemoryManager;

pub use crate::handle::TaskHandle;
pub type SharedTask = Box<Task>;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum YieldReason {
    Voluntary,
    Preempted,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum TaskState {
    Created,
    Ready,
    Running,
    Blocked,
    Terminated,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum TaskKind {
    Kernel,
    User,
}

impl Display for TaskState {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Created => {
                write!(f, "Created")
            }
            Ready => {
                write!(f, "Ready")
            }
            Running => {
                write!(f, "Running")
            }
            TaskState::Blocked => {
                write!(f, "Blocked")
            }
            Terminated => {
                write!(f, "Terminated")
            }
        }
    }
}
pub const TASK_NAME_BYTES: usize = 32;

#[derive(Copy, Clone)]
pub struct TaskName {
    bytes: [u8; TASK_NAME_BYTES],
    length: usize,
}

impl TaskName {
    pub(crate) fn new(name: &str) -> TaskName {
        let mut length = name.len().min(TASK_NAME_BYTES);
        while length > 0 && !name.is_char_boundary(length) {
            length -= 1;
        }
        let mut bytes = [0u8; TASK_NAME_BYTES];
        bytes[..length].copy_from_slice(&name.as_bytes()[..length]);
        TaskName { bytes, length }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).unwrap()
    }
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct GroupId(usize);

impl GroupId {
    pub(crate) fn allocate() -> GroupId {
        static NEXT_GROUP_ID: AtomicUsize = AtomicUsize::new(1);
        GroupId(NEXT_GROUP_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub fn from_value(value: usize) -> GroupId {
        GroupId(value)
    }

    pub(crate) fn value(&self) -> usize {
        self.0
    }
}

pub struct Task {
    name: TaskName,
    kind: TaskKind,
    state: TaskState,
    yield_reason: Option<YieldReason>,
    stack_pointer: usize,
    entry_point: usize,
    entry_param: usize,
    entry_argument: usize,
    stack: TaskStack,
    completion_future: Option<FutureHandle>,
    group: GroupId,
}

impl Task {
    #[cfg(test)]
    pub fn new(
        name: &str,
        entry_point: usize,
        entry_param: usize,
    ) -> SharedTask {
        Task::build(name, entry_point, entry_param, 0, GroupId::allocate(), test_blocks())
    }

    fn build(
        name: &str,
        entry_point: usize,
        entry_param: usize,
        entry_argument: usize,
        group: GroupId,
        memory: &'static dyn MemoryModel,
    ) -> SharedTask {
        Self::build_with_kind(name, entry_point, entry_param, entry_argument, group, memory, TaskKind::Kernel)
    }

    fn build_with_kind(
        name: &str,
        entry_point: usize,
        entry_param: usize,
        entry_argument: usize,
        group: GroupId,
        memory: &'static dyn MemoryModel,
        kind: TaskKind,
    ) -> SharedTask {
        let stack = TaskStack::new(group, memory);
        let stack_pointer = stack.top();
        Box::new(Task {
            name: TaskName::new(name),
            kind,
            state: Created,
            yield_reason: None,
            stack_pointer,
            entry_point,
            entry_param,
            entry_argument,
            stack,
            completion_future: None,
            group,
        })
    }
    pub fn name(&self) -> &str {
        self.name.as_str()
    }
    pub(crate) fn is_user(&self) -> bool {
        self.kind == TaskKind::User
    }
    pub(crate) fn owned_name(&self) -> TaskName {
        self.name
    }
    pub fn stack_pointer(&self) -> usize {
        self.stack_pointer
    }
    pub fn stack_pointer_mut(&mut self) -> *mut usize {
        &mut self.stack_pointer as *mut usize
    }
    pub fn set_stack_pointer(&mut self, new_stack_pointer: usize) {
        self.stack_pointer = new_stack_pointer;
    }

    pub(crate) fn stack_base(&self) -> usize {
        self.stack.base()
    }

    pub(crate) fn observe_stack(&mut self) -> StackObservation {
        self.stack.observe_depth(self.stack_pointer);
        if self.stack.is_exhausted() {
            StackObservation::Exhausted
        } else if self.stack_pointer < self.stack.base() + STACK_GUARD_BYTES {
            StackObservation::SpillIntoGuard
        } else {
            StackObservation::WithinBudget
        }
    }
    pub(crate) fn state(&self) -> TaskState {
        self.state
    }

    pub(crate) fn set_state(&mut self, new_state: TaskState) {
        self.state = new_state;
    }
    pub fn set_ready(&mut self) {
        self.state = Ready;
    }
    pub fn set_running(&mut self) {
        self.state = Running;
    }
    pub fn set_terminated(&mut self) {
        self.state = Terminated;
    }

    pub fn set_blocked(&mut self) {
        self.state = Blocked;
    }
    pub fn yield_reason(&self) -> Option<YieldReason> {
        self.yield_reason
    }
    pub fn set_yield_reason(&mut self, reason: YieldReason) {
        self.yield_reason = Some(reason);
    }
    pub fn is_schedulable(&self) -> bool {
        self.state != Created && self.state != Terminated
    }

    pub(crate) fn completion_future(&self) -> Option<FutureHandle> {
        self.completion_future
    }

    pub(crate) fn set_completion_future(&mut self, handle: FutureHandle) {
        self.completion_future = Some(handle);
    }

    pub fn entry_point(&self) -> usize {
        self.entry_point
    }
    pub fn entry_param(&self) -> usize {
        self.entry_param
    }
    pub fn entry_argument(&self) -> usize {
        self.entry_argument
    }
    pub(crate) fn group(&self) -> GroupId {
        self.group
    }

    pub fn prepare_entry(&mut self, cpu: &dyn Cpu) {
        let new_stack_pointer = cpu.initialize_stack(
            self.stack_pointer(),
            self.entry_point(),
            self.entry_param(),
            self.entry_argument(),
        );
        self.set_stack_pointer(new_stack_pointer);
        self.set_ready();
    }
}

pub(crate) struct TaskFactory {
    memory: &'static dyn MemoryModel,
    elf_arch: &'static dyn ElfArch,
}

impl TaskFactory {
    pub(crate) fn new(
        memory: &'static dyn MemoryModel,
        elf_arch: &'static dyn ElfArch,
    ) -> TaskFactory {
        TaskFactory { memory, elf_arch }
    }

    pub(crate) fn memory(&self) -> &'static dyn MemoryModel {
        self.memory
    }

    pub(crate) fn task(&self, name: &str, entry_point: usize, entry_param: usize) -> SharedTask {
        Task::build(name, entry_point, entry_param, 0, GroupId::allocate(), self.memory)
    }

    pub(crate) fn entrypoint(
        &self,
        entry: usize,
        argument: usize,
        group: GroupId,
    ) -> SharedTask {
        Task::build_with_kind(
            "EPT",
            user_thread_wrapper as *const () as usize,
            entry,
            argument,
            group,
            self.memory,
            TaskKind::User,
        )
    }

    pub(crate) fn function(&self, name: &'static str, job: fn()) -> SharedTask {
        Task::build(
            name,
            task_wrapper as *const () as usize,
            job as usize,
            0,
            GroupId::allocate(),
            self.memory,
        )
    }

    pub(crate) fn idle(&self, cpu: &'static dyn Cpu) -> SharedTask {
        let cpu_ptr = Box::into_raw(Box::new(cpu)) as usize;
        Task::build(
            "[K] Idle",
            idle_entry as *const () as usize,
            cpu_ptr,
            0,
            GroupId::allocate(),
            self.memory,
        )
    }

    pub(crate) fn elf(
        &self,
        name: &str,
        elf: &[u8],
        arguments_blob: Vec<u8>,
    ) -> Result<SharedTask, ElfError> {
        let layout = inspect(elf)?;
        let group = GroupId::allocate();
        let plan = ProgramPlan::new(layout.span, &arguments_blob);
        let mut block = ProgramMemory::allocate(self.memory, group, plan.total_len, layout.align)
            .ok_or(ElfError::OutOfMemory)?;
        let image_len = layout.span;
        let entry = match load_into(elf, &mut block.bytes_mut()[..image_len], &layout, self.elf_arch) {
            Ok(entry) => entry,
            Err(error) => {
                unsafe { self.memory.destroy(group) };
                return Err(error);
            }
        };

        let base = block.base();
        write_program(block.bytes_mut(), base, &plan, entry, &arguments_blob);

        Ok(Task::build_with_kind(
            name,
            elf_task_wrapper as *const () as usize,
            base + plan.record_at,
            0,
            group,
            self.memory,
            TaskKind::User,
        ))
    }
}

#[cfg(test)]
fn test_blocks() -> &'static dyn MemoryModel {
    crate::kernel_services::init();
    <MemoryManager>::ensure_test_memory();
    Box::leak(Box::new(crate::memory::test_blocks::TestMemoryModel::new(
        &crate::memory::memory_manager::MEMORY_MANAGER,
    )))
}

#[cfg(test)]
pub fn new_entrypoint_task(entrypoint: usize, group: GroupId) -> SharedTask {
    Task::build_with_kind(
        "EPT",
        user_thread_wrapper as *const () as usize,
        entrypoint,
        0,
        group,
        test_blocks(),
        TaskKind::User,
    )
}

extern "C" fn idle_entry(cpu_ptr: usize) {
    kernel().execution_state.allow_preemption();
    let cpu: &'static dyn Cpu = unsafe { *(cpu_ptr as *const &'static dyn Cpu) };
    loop {
        cpu.enable_interrupts();
        cpu.halt();
    }
}

pub fn validate_arguments_blob(blob: &[u8]) -> Result<(), ErrorCode> {
    if blob.len() > MAX_ARGUMENT_BYTES {
        return Err(ErrorCode::ElfArgumentLimitExceeded);
    }
    if blob.iter().filter(|byte| **byte == 0).count() > MAX_ARGUMENT_COUNT {
        return Err(ErrorCode::ElfArgumentLimitExceeded);
    }
    if blob.is_empty() || blob[blob.len() - 1] != 0 || blob[0] == 0 {
        return Err(ErrorCode::ElfArgumentBlobMalformed);
    }
    if blob.windows(2).any(|pair| pair[0] == 0 && pair[1] == 0) {
        return Err(ErrorCode::ElfArgumentBlobMalformed);
    }
    Ok(())
}

pub fn first_argument(blob: &[u8]) -> Option<&str> {
    let end = blob.iter().position(|byte| *byte == 0)?;
    core::str::from_utf8(&blob[..end]).ok()
}

#[repr(C)]
struct ElfProgram {
    entry: usize,
    argv: *const *const u8,
    argc: i32,
}

pub(crate) struct ProgramPlan {
    record_at: usize,
    table_at: usize,
    strings_at: usize,
    total_len: usize,
    argc: usize,
}

impl ProgramPlan {
    pub(crate) fn new(image_span: usize, arguments_blob: &[u8]) -> ProgramPlan {
        let argc = arguments_blob.iter().filter(|byte| **byte == 0).count();
        let align = core::mem::align_of::<usize>();
        let record_at = (image_span + align - 1) & !(align - 1);
        let table_at = record_at + core::mem::size_of::<ElfProgram>();
        let strings_at = table_at + (argc + 1) * core::mem::size_of::<usize>();
        let total_len = strings_at + arguments_blob.len();
        ProgramPlan {
            record_at,
            table_at,
            strings_at,
            total_len,
            argc,
        }
    }
}

pub(crate) fn write_program(
    bytes: &mut [u8],
    base: usize,
    plan: &ProgramPlan,
    entry: usize,
    arguments_blob: &[u8],
) {
    let pointer_bytes = core::mem::size_of::<usize>();
    bytes[plan.strings_at..plan.strings_at + arguments_blob.len()].copy_from_slice(arguments_blob);
    let mut offset = plan.table_at;
    let mut start = 0;
    while start < arguments_blob.len() {
        let argument_len = arguments_blob[start..]
            .iter()
            .position(|byte| *byte == 0)
            .unwrap();
        let address = base + plan.strings_at + start;
        bytes[offset..offset + pointer_bytes].copy_from_slice(&address.to_ne_bytes());
        offset += pointer_bytes;
        start += argument_len + 1;
    }
    bytes[offset..offset + pointer_bytes].copy_from_slice(&0usize.to_ne_bytes());
    let entry_at = plan.record_at + core::mem::offset_of!(ElfProgram, entry);
    bytes[entry_at..entry_at + pointer_bytes].copy_from_slice(&entry.to_ne_bytes());
    let argv_at = plan.record_at + core::mem::offset_of!(ElfProgram, argv);
    bytes[argv_at..argv_at + pointer_bytes]
        .copy_from_slice(&(base + plan.table_at).to_ne_bytes());
    let argc_at = plan.record_at + core::mem::offset_of!(ElfProgram, argc);
    bytes[argc_at..argc_at + core::mem::size_of::<i32>()]
        .copy_from_slice(&(plan.argc as i32).to_ne_bytes());
}

pub(crate) extern "C" fn task_wrapper(entry_point: usize) {
    let task_entry_point: fn() = unsafe { core::mem::transmute(entry_point) };

    kernel().execution_state.allow_preemption();

    task_entry_point();

    kernel().terminate_and_yield();
}

/// Entry for a user `Spawn` thread: `entry` is the user's trampoline
/// (usrlib `thread_start`) and `argument` the spawned function's
/// address; the kernel enters `entry(argument)`. The call after the
/// user code stays as the fallback until roadmap step R3. See
/// docs/rationale/user-thread-entry.md.
pub(crate) extern "C" fn user_thread_wrapper(entry: usize, argument: usize) {
    let user_entry: fn(usize) = unsafe { core::mem::transmute(entry) };

    kernel().execution_state.allow_preemption();

    user_entry(argument);

    kernel().terminate_and_yield();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::arena::GenerationalArena;
    use crate::elf::tests::{
        elf64_file_larger_than_span_fixture, elf64_with_unreachable_reloc_fixture,
        minimal_elf64_fixture,
    };
    use crate::platform::memory::BlockStore;
    use crate::task_stack::STACK_WATERMARK;

    fn make_future_handle() -> FutureHandle {
        let mut arena: GenerationalArena<u8> = GenerationalArena::new(1);
        FutureHandle::from(arena.add(0u8).unwrap())
    }

    #[test]
    fn task_new_field_integrity() {
        let task = Task::new("t", 0x1111, 0x2222);
        assert_eq!(task.name(), "t");
        assert_eq!(task.entry_point(), 0x1111);
        assert_eq!(task.entry_param(), 0x2222);
        assert_eq!(task.state(), Created);
        assert!(!task.is_user());
        assert!(task.yield_reason().is_none());
        assert!(task.completion_future().is_none());
        assert_ne!(task.stack_pointer(), 0);
        assert_eq!(task.stack_pointer(), task.stack.top());
        assert!(task.stack.words().iter().all(|w| *w == STACK_WATERMARK));
    }

    #[test]
    fn observe_stack_flags_a_deep_suspend_even_when_the_stack_was_never_written() {
        let mut task = Task::new("t", 0, 0);
        let base = task.stack_base();
        task.set_stack_pointer(base);
        assert_eq!(task.observe_stack(), StackObservation::Exhausted);
    }

    #[test]
    fn observe_stack_flags_a_suspend_inside_the_guard() {
        let mut task = Task::new("t", 0, 0);
        let base = task.stack_base();
        task.set_stack_pointer(base + STACK_GUARD_BYTES / 2);
        assert_eq!(task.observe_stack(), StackObservation::SpillIntoGuard);
    }

    #[test]
    fn observe_stack_passes_a_shallow_suspend() {
        let mut task = Task::new("t", 0, 0);
        assert_eq!(task.observe_stack(), StackObservation::WithinBudget);
    }

    #[test]
    fn new_task_has_no_completion_future() {
        let task = Task::new("test", 0, 0);
        assert!(task.completion_future().is_none());
    }

    #[test]
    fn can_set_and_get_completion_future() {
        let mut task = Task::new("test", 0, 0);
        let fh = make_future_handle();
        task.set_completion_future(fh);
        assert_eq!(task.completion_future(), Some(fh));
    }

    fn peek_u8(at: usize) -> u8 {
        unsafe { core::ptr::read(at as *const u8) }
    }

    fn peek_usize(at: usize) -> usize {
        let mut bytes = [0u8; core::mem::size_of::<usize>()];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = peek_u8(at + index);
        }
        usize::from_ne_bytes(bytes)
    }

    fn read_c_string(at: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        loop {
            let byte = peek_u8(at + bytes.len());
            if byte == 0 {
                return bytes;
            }
            bytes.push(byte);
        }
    }

    struct StubElfArch;

    impl ElfArch for StubElfArch {
        fn apply_relocation(&self, _base: usize, _offset: usize, _info: u64, _addend: i64) {}
        fn image_loaded(&self, _base: usize, _len: usize) {}
    }

    fn program_record_at(record_address: usize) -> ElfProgram {
        let mut argc_bytes = [0u8; core::mem::size_of::<i32>()];
        for (index, byte) in argc_bytes.iter_mut().enumerate() {
            *byte = peek_u8(record_address + core::mem::offset_of!(ElfProgram, argc) + index);
        }
        ElfProgram {
            entry: peek_usize(record_address + core::mem::offset_of!(ElfProgram, entry)),
            argv: peek_usize(record_address + core::mem::offset_of!(ElfProgram, argv))
                as *const *const u8,
            argc: i32::from_ne_bytes(argc_bytes),
        }
    }

    fn program_record(task: &Task) -> ElfProgram {
        program_record_at(task.entry_param())
    }

    fn argv_strings(record: ElfProgram) -> Vec<Vec<u8>> {
        let mut arguments = Vec::new();
        let mut index = 0;
        loop {
            let address = peek_usize(record.argv as usize + index * core::mem::size_of::<usize>());
            if address == 0 {
                return arguments;
            }
            arguments.push(read_c_string(address));
            index += 1;
        }
    }

    fn fake_blocks() -> &'static crate::memory::test_blocks::CountingBlocks {
        Box::leak(Box::new(crate::memory::test_blocks::CountingBlocks::new()))
    }

    fn fake_factory() -> (TaskFactory, &'static crate::memory::test_blocks::CountingBlocks) {
        let blocks = fake_blocks();
        let memory: &'static dyn MemoryModel = Box::leak(Box::new(
            crate::memory::test_blocks::TestMemoryModel::new(blocks),
        ));
        (TaskFactory::new(memory, &StubElfArch), blocks)
    }

    #[test]
    fn new_elf_task_writes_argv_into_the_program_record() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(42);
        let task = factory.elf("pi", &elf, b"pi\0alpha\0".to_vec()).unwrap();
        assert_eq!(task.name(), "pi");
        let record = program_record(&task);
        assert_eq!(record.argc, 2);
        assert_eq!(argv_strings(record), vec![b"pi".to_vec(), b"alpha".to_vec()]);
    }

    #[test]
    fn the_record_argv_addresses_the_groups_copy_not_the_callers_blob() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(0);
        let mut blob = b"pi\0".to_vec();
        let task = factory.elf("pi", &elf, blob.clone()).unwrap();
        blob[0] = b'x';
        assert_eq!(argv_strings(program_record(&task)), vec![b"pi".to_vec()]);
    }

    #[test]
    fn a_task_constructed_without_arguments_reports_an_empty_argv() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(0);
        let task = factory.elf("pi", &elf, Vec::new()).unwrap();
        let record = program_record(&task);
        assert_eq!(record.argc, 0);
        assert_eq!(peek_usize(record.argv as usize), 0);
    }

    #[test]
    fn the_record_argv_addresses_arguments_including_an_empty_string() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(0);
        let task = factory
            .elf("app", &elf, b"hello\0\0x86_64\0".to_vec())
            .unwrap();
        let record = program_record(&task);
        assert_eq!(record.argc, 3);
        assert_eq!(
            argv_strings(record),
            vec![b"hello".to_vec(), b"".to_vec(), b"x86_64".to_vec()]
        );
    }

    #[test]
    fn with_three_arguments_the_record_table_ends_with_null() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(0);
        let task = factory.elf("a", &elf, b"a\0b\0c\0".to_vec()).unwrap();
        let record = program_record(&task);
        assert_eq!(record.argc, 3);
        assert_eq!(
            argv_strings(record),
            vec![b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]
        );
    }

    fn expected_program_region(
        base: usize,
        plan: &ProgramPlan,
        entry: usize,
        blob: &[u8],
    ) -> Vec<u8> {
        let pointer_bytes = core::mem::size_of::<usize>();
        let mut region: Vec<u8> = vec![0u8; plan.strings_at - plan.record_at];
        let entry_at = core::mem::offset_of!(ElfProgram, entry);
        region[entry_at..entry_at + pointer_bytes].copy_from_slice(&entry.to_ne_bytes());
        let argv_at = core::mem::offset_of!(ElfProgram, argv);
        region[argv_at..argv_at + pointer_bytes]
            .copy_from_slice(&(base + plan.table_at).to_ne_bytes());
        let argc_at = core::mem::offset_of!(ElfProgram, argc);
        region[argc_at..argc_at + core::mem::size_of::<i32>()]
            .copy_from_slice(&(plan.argc as i32).to_ne_bytes());
        let mut start = 0;
        let mut table = plan.table_at - plan.record_at;
        while start < blob.len() {
            region[table..table + pointer_bytes]
                .copy_from_slice(&(base + plan.strings_at + start).to_ne_bytes());
            table += pointer_bytes;
            let argument_len = blob[start..].iter().position(|byte| *byte == 0).unwrap();
            start += argument_len + 1;
        }
        region[table..table + pointer_bytes].copy_from_slice(&0usize.to_ne_bytes());
        region.extend_from_slice(blob);
        region
    }

    fn write_program_reproduces_the_layout(base: usize, image_span: usize, blob: &[u8]) {
        let plan = ProgramPlan::new(image_span, blob);
        let entry = base + 42;
        let mut bytes = vec![0u8; plan.total_len];
        write_program(&mut bytes, base, &plan, entry, blob);
        assert_eq!(
            bytes[plan.record_at..],
            expected_program_region(base, &plan, entry, blob),
            "blob {blob:?} at image span {image_span}"
        );
        assert!(
            bytes[..plan.record_at].iter().all(|byte| *byte == 0),
            "the writer never touches the image span"
        );
    }

    #[test]
    fn the_plan_places_record_table_and_strings_after_the_image() {
        let align = core::mem::align_of::<usize>();
        let plan = ProgramPlan::new(align + 2, b"a\0bb\0");
        assert_eq!(plan.argc, 2);
        assert_eq!(plan.record_at, align * 2);
        assert_eq!(plan.table_at, plan.record_at + core::mem::size_of::<ElfProgram>());
        assert_eq!(
            plan.strings_at,
            plan.table_at + (plan.argc + 1) * core::mem::size_of::<usize>()
        );
        assert_eq!(plan.total_len, plan.strings_at + 5);
    }

    #[test]
    fn the_plan_of_an_already_aligned_image_shares_the_boundary() {
        let align = core::mem::align_of::<usize>();
        let plan = ProgramPlan::new(align, b"x\0");
        assert_eq!(plan.record_at, align);
    }

    #[test]
    fn plan_argc_is_the_nul_count_of_the_blob() {
        assert_eq!(ProgramPlan::new(16, b"").argc, 0);
        assert_eq!(ProgramPlan::new(16, b"a\0").argc, 1);
        assert_eq!(ProgramPlan::new(16, b"a\0b\0\0").argc, 3);
    }

    #[test]
    fn write_program_lays_out_the_record_table_and_strings() {
        write_program_reproduces_the_layout(0x1000_0000, 10, b"pi\0alpha\0");
    }

    #[test]
    fn write_program_addresses_an_empty_string_argument() {
        write_program_reproduces_the_layout(0x2000_0000, 16, b"a\0\0b\0");
    }

    #[test]
    fn write_program_writes_only_the_argv_terminator_for_an_empty_blob() {
        write_program_reproduces_the_layout(0x3000_0000, 24, b"");
    }

    #[test]
    fn write_program_of_many_arguments_stays_inside_the_plan() {
        let blob = b"one\0two\0three\0\0four\0".to_vec();
        write_program_reproduces_the_layout(0x4000_0000, 1_000, &blob);
    }

    #[test]
    fn the_program_block_bytes_are_pinned_from_the_record_to_the_last_string() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(42);
        let blob = b"pi\0alpha\0".to_vec();
        let task = factory.elf("pi", &elf, blob.clone()).unwrap();
        let layout = inspect(&elf).expect("the fixture inspects");
        let argc = blob.iter().filter(|byte| **byte == 0).count();
        let align = core::mem::align_of::<usize>();
        let record_at = (layout.span + align - 1) & !(align - 1);
        let table_at = record_at + core::mem::size_of::<ElfProgram>();
        let strings_at = table_at + (argc + 1) * core::mem::size_of::<usize>();
        let total_len = strings_at + blob.len();
        let base = task.entry_param() - record_at;

        let mut expected: Vec<u8> = vec![0u8; core::mem::size_of::<ElfProgram>()];
        let entry_at = core::mem::offset_of!(ElfProgram, entry);
        expected[entry_at..entry_at + core::mem::size_of::<usize>()]
            .copy_from_slice(&(base + 42usize).to_ne_bytes());
        let argv_at = core::mem::offset_of!(ElfProgram, argv);
        expected[argv_at..argv_at + core::mem::size_of::<usize>()]
            .copy_from_slice(&(base + table_at).to_ne_bytes());
        let argc_at = core::mem::offset_of!(ElfProgram, argc);
        expected[argc_at..argc_at + core::mem::size_of::<i32>()].copy_from_slice(&(argc as i32).to_ne_bytes());
        let mut start = 0;
        while start < blob.len() {
            expected.extend_from_slice(&(base + strings_at + start).to_ne_bytes());
            let argument_len = blob[start..].iter().position(|byte| *byte == 0).unwrap();
            start += argument_len + 1;
        }
        expected.extend_from_slice(&0usize.to_ne_bytes());
        expected.extend_from_slice(&blob);

        let actual: Vec<u8> = (record_at..total_len)
            .map(|offset| peek_u8(base + offset))
            .collect();
        assert_eq!(
            actual, expected,
            "every byte of [record_at, total_len): record fields, table entries relative to base, and the copied strings."
        );
    }

    #[test]
    fn a_loaded_image_is_owned_by_the_tasks_group() {
        let (factory, blocks) = fake_factory();
        let elf = minimal_elf64_fixture(0);
        let task = factory.elf("app", &elf, b"app\0".to_vec()).unwrap();
        assert!(task.is_user());
        let group_bytes = blocks.group_bytes(task.group());
        assert!(
            group_bytes >= elf.len(),
            "the group's stamped bytes must include the loaded image span"
        );
    }

    #[test]
    fn a_load_failure_after_allocation_releases_the_group_block() {
        let (factory, blocks) = fake_factory();
        let elf = elf64_with_unreachable_reloc_fixture();
        let result = factory.elf("app", &elf, b"app\0".to_vec());
        assert!(matches!(result, Err(ElfError::MalformedSegment)));
        assert_eq!(blocks.live_blocks(), 0, "a rejected program leaves no stamped block");
    }

    #[test]
    fn an_empty_image_is_rejected_before_any_allocation() {
        let (factory, blocks) = fake_factory();
        let result = factory.elf("app", &[], b"app\0".to_vec());
        assert!(matches!(result, Err(ElfError::TooSmall)));
        assert_eq!(blocks.live_blocks(), 0, "the empty image the zero cell answers with loads nothing");
    }

    #[test]
    fn the_group_holds_the_image_not_a_copy_of_the_elf_file() {
        let (factory, blocks) = fake_factory();
        let elf = elf64_file_larger_than_span_fixture(0);
        let task = factory.elf("app", &elf, b"app\0".to_vec()).unwrap();
        let stack_bytes = crate::task_stack::STACK_WORDS * core::mem::size_of::<usize>();
        let retained = blocks.group_bytes(task.group()) - stack_bytes;
        assert!(
            retained < elf.len(),
            "the retained program memory is the image plus argv, smaller than the ELF file"
        );
    }

    #[test]
    fn validate_rejects_blob_without_trailing_nul_as_malformed() {
        assert_eq!(
            validate_arguments_blob(b"a\0b"),
            Err(ErrorCode::ElfArgumentBlobMalformed)
        );
    }

    #[test]
    fn validate_rejects_blob_with_double_nul_as_malformed() {
        assert_eq!(
            validate_arguments_blob(b"a\0\0b\0"),
            Err(ErrorCode::ElfArgumentBlobMalformed)
        );
    }

    #[test]
    fn validate_rejects_blob_with_leading_nul_as_malformed() {
        assert_eq!(
            validate_arguments_blob(b"\0a\0"),
            Err(ErrorCode::ElfArgumentBlobMalformed)
        );
    }

    #[test]
    fn validate_rejects_empty_blob_as_malformed() {
        assert_eq!(
            validate_arguments_blob(b""),
            Err(ErrorCode::ElfArgumentBlobMalformed)
        );
    }

    #[test]
    fn validate_accepts_canonical_three_argument_blob() {
        assert_eq!(validate_arguments_blob(b"a\0b\0c\0"), Ok(()));
    }

    #[test]
    fn validate_rejects_seventeen_arguments_as_limit_exceeded() {
        let blob = b"a\0".repeat(17);
        assert_eq!(
            validate_arguments_blob(&blob),
            Err(ErrorCode::ElfArgumentLimitExceeded)
        );
    }

    #[test]
    fn validate_rejects_blob_over_max_bytes_as_limit_exceeded() {
        let mut blob = vec![b'a'; MAX_ARGUMENT_BYTES + 1];
        blob.push(0);
        assert!(blob.len() > MAX_ARGUMENT_BYTES);
        assert_eq!(
            validate_arguments_blob(&blob),
            Err(ErrorCode::ElfArgumentLimitExceeded)
        );
    }

    #[test]
    fn validate_accepts_exactly_max_argument_count() {
        let blob = b"a\0".repeat(MAX_ARGUMENT_COUNT);
        assert_eq!(validate_arguments_blob(&blob), Ok(()));
    }

    #[test]
    fn validate_accepts_exactly_max_argument_bytes() {
        let mut blob = vec![b'a'; MAX_ARGUMENT_BYTES - 1];
        blob.push(0);
        assert_eq!(blob.len(), MAX_ARGUMENT_BYTES);
        assert_eq!(validate_arguments_blob(&blob), Ok(()));
    }

    #[test]
    fn first_argument_yields_the_blobs_leading_string() {
        assert_eq!(first_argument(b"vfsd\0"), Some("vfsd"));
        assert_eq!(first_argument(b"pi\0alpha\0"), Some("pi"));
    }

    #[test]
    fn first_argument_without_a_terminator_is_none() {
        assert_eq!(first_argument(b"pi"), None);
        assert_eq!(first_argument(b""), None);
    }

    #[test]
    fn first_argument_rejects_a_non_utf8_name() {
        assert_eq!(first_argument(&[0xff, 0x00]), None);
    }

    #[test]
    fn elf_task_takes_its_name_from_the_argument_blob() {
        let (factory, _blocks) = fake_factory();
        let elf = minimal_elf64_fixture(0);
        let name = first_argument(b"vfsd\0").unwrap();
        let task = factory.elf(name, &elf, b"vfsd\0".to_vec()).unwrap();
        assert_eq!(task.name(), "vfsd");
        let record = program_record(&task);
        assert_eq!(record.argc, 1);
        assert_eq!(argv_strings(record), vec![b"vfsd".to_vec()]);
    }

    #[test]
    fn task_name_truncates_at_the_capacity() {
        let name = "x".repeat(TASK_NAME_BYTES + 8);
        let task = Task::new(&name, 0, 0);
        assert_eq!(task.name(), "x".repeat(TASK_NAME_BYTES));
        assert_eq!(task.owned_name().as_str(), "x".repeat(TASK_NAME_BYTES));
    }

    #[test]
    fn task_name_truncation_stays_on_a_char_boundary() {
        let name = "a".repeat(TASK_NAME_BYTES - 1) + "é";
        let task = Task::new(&name, 0, 0);
        assert_eq!(task.name(), "a".repeat(TASK_NAME_BYTES - 1));
    }

    #[test]
    fn freshly_loaded_images_get_distinct_groups() {
        let first = Task::new("app", 0, 0);
        let second = Task::new("app", 0, 0);
        assert_ne!(first.group(), second.group());
    }

    #[test]
    fn entrypoint_task_carries_the_caller_group() {
        let caller = Task::new("app", 0, 0);
        let spawned = new_entrypoint_task(0x1000, caller.group());
        assert_eq!(spawned.group(), caller.group());
        assert!(spawned.is_user());
    }

    #[test]
    fn the_entrypoint_task_carries_the_trampoline_and_the_argument() {
        let (factory, _blocks) = fake_factory();
        let caller = Task::new("app", 0, 0);
        let spawned = factory.entrypoint(0xAAAA, 0xBBBB, caller.group());
        assert_eq!(
            spawned.entry_point(),
            user_thread_wrapper as *const () as usize
        );
        assert_eq!(spawned.entry_param(), 0xAAAA);
        assert_eq!(spawned.entry_argument(), 0xBBBB);
    }
}

pub(crate) extern "C" fn elf_task_wrapper(record: usize) {
    let program = unsafe { core::ptr::read_unaligned(record as *const ElfProgram) };
    let task_entry_point: extern "C" fn(i32, *const *const u8) -> i32 =
        unsafe { core::mem::transmute(program.entry) };

    kernel().execution_state.allow_preemption();

    let return_code = task_entry_point(program.argc, program.argv);

    kernel().terminate_with_status(system::exit::encode(system::exit::EXIT_REASON_CLEAN, return_code as u32));
}
