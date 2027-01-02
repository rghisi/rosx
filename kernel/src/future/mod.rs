pub(crate) mod futex;
pub(crate) mod waitset;
pub(crate) mod waitset_graph;

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::any::Any;
use crate::collections::arena::{Error, GenerationalArena};
use crate::handle::FutureHandle;
use crate::irq_guard::IrqCell;
use crate::task::{GroupId, TaskHandle};
use crate::ports::driven::ForWakingTasks;
use self::futex::{FutexFuture, FutexKey, FutexTable, FutexWaiter};
use self::waitset::{AttachError, WaitsetFuture, WaitsetTake};
use self::waitset_graph::{FutureSlots, ParentRow, SlotKind, SlotState};
use system::error::ErrorCode;
use system::ipc::Message;

pub(crate) const FUTURE_SLOTS: usize = 1024;

static FUTURE_SECTION: IrqCell = IrqCell::new("future_registry");

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum FutureOwner {
    Group(GroupId),
    Kernel,
    Free,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum FutureReport {
    Nothing,
    Message(Message),
    Status(i32),
    Failed(ErrorCode),
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum CancelClass {
    Timer,
    Parked,
    Futex,
    Refused,
}

pub trait Future: Send + Sync {
    fn is_completed(&self) -> bool;

    fn owner(&self) -> TaskHandle;

    /// Mark this future as completed. Default no-op; override for
    /// notification-driven futures (e.g. TimeFuture) where the
    /// TimerManager flips the flag.
    fn complete(&mut self) {}

    fn accept_message(&mut self, _message: Message) {}

    fn cancel_class(&self) -> CancelClass {
        CancelClass::Refused
    }

    fn cancel(&mut self) {}

    fn report(&self) -> FutureReport {
        FutureReport::Nothing
    }

    fn as_any(&self) -> &dyn Any;

    fn as_any_mut(&mut self) -> &mut dyn Any;

    fn into_any(self: Box<Self>) -> Box<dyn Any + Send + Sync>;
}

pub struct TimeFuture {
    completed: bool,
    cancelled: bool,
    owner: TaskHandle,
}

impl TimeFuture {
    pub fn owned_by(owner: TaskHandle) -> TimeFuture {
        TimeFuture { completed: false, cancelled: false, owner }
    }
}
impl Future for TimeFuture {
    fn is_completed(&self) -> bool {
        self.completed || self.cancelled
    }

    fn owner(&self) -> TaskHandle {
        self.owner
    }

    fn complete(&mut self) {
        self.completed = true;
    }

    fn cancel_class(&self) -> CancelClass {
        CancelClass::Timer
    }

    fn cancel(&mut self) {
        self.cancelled = true;
    }

    fn report(&self) -> FutureReport {
        if self.cancelled {
            FutureReport::Failed(ErrorCode::FutureCancelled)
        } else {
            FutureReport::Nothing
        }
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

pub struct TaskCompletionFuture {
    completed: bool,
    status: i32,
    owner: TaskHandle,
}

impl TaskCompletionFuture {
    pub fn owned_by(owner: TaskHandle) -> Self {
        Self {
            completed: false,
            status: system::exit::encode(system::exit::EXIT_REASON_CLEAN, 0),
            owner,
        }
    }

    pub(crate) fn stamp(&mut self, status: i32) {
        self.completed = true;
        self.status = status;
    }

    pub(crate) fn status(&self) -> i32 {
        self.status
    }
}

impl Future for TaskCompletionFuture {
    fn is_completed(&self) -> bool {
        self.completed
    }

    fn owner(&self) -> TaskHandle {
        self.owner
    }

    fn report(&self) -> FutureReport {
        FutureReport::Status(self.status())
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

struct FutureEntry {
    future: Box<dyn Future + Send + Sync>,
    owner: FutureOwner,
    parents: ParentRow,
}

pub struct FutureRegistry {
    arena: GenerationalArena<FutureEntry>,
    waiters: BTreeMap<FutureHandle, Vec<TaskHandle>>,
    by_owner: BTreeMap<TaskHandle, Vec<FutureHandle>>,
    by_group: BTreeMap<GroupId, Vec<FutureHandle>>,
    futex: FutexTable,
    wake_controller: &'static dyn ForWakingTasks,
}

impl FutureSlots for FutureRegistry {
    fn is_live(&self, handle: FutureHandle) -> bool {
        self.arena.borrow(handle.into()).is_ok()
    }

    fn slot(&self, handle: FutureHandle) -> Option<SlotState> {
        let entry = self.arena.borrow(handle.into()).ok()?;
        let kind = if entry.future.as_any().is::<WaitsetFuture>() { SlotKind::Waitset } else { SlotKind::Leaf };
        Some(SlotState { kind, completed: entry.future.is_completed() })
    }

    fn waitset_mut(&mut self, handle: FutureHandle) -> Option<&mut WaitsetFuture> {
        self.arena.borrow_mut(handle.into()).ok()?.future.as_any_mut().downcast_mut::<WaitsetFuture>()
    }

    fn parents_mut(&mut self, handle: FutureHandle) -> Option<&mut ParentRow> {
        Some(&mut self.arena.borrow_mut(handle.into()).ok()?.parents)
    }
}

impl FutureRegistry {
    pub(crate) fn new_with_wake_controller(wake_controller: &'static dyn ForWakingTasks) -> Self {
        Self {
            arena: GenerationalArena::new(FUTURE_SLOTS),
            waiters: BTreeMap::new(),
            by_owner: BTreeMap::new(),
            by_group: BTreeMap::new(),
            futex: FutexTable::new(),
            wake_controller,
        }
    }

    pub fn register(
        &mut self,
        future: Box<dyn Future + Send + Sync>,
        owner: FutureOwner,
    ) -> Option<FutureHandle> {
        self.register_inner(future, owner)
    }

    fn register_inner(
        &mut self,
        future: Box<dyn Future + Send + Sync>,
        owner: FutureOwner,
    ) -> Option<FutureHandle> {
        let task_owner = future.owner();
        let handle = self.arena.add(FutureEntry { future, owner, parents: None }).ok()?;
        self.by_owner.entry(task_owner).or_default().push(FutureHandle::from(handle));
        if let FutureOwner::Group(group) = owner {
            self.by_group.entry(group).or_default().push(FutureHandle::from(handle));
        }
        Some(FutureHandle::from(handle))
    }

    pub(crate) fn register_futex(
        &mut self,
        future: FutexFuture,
        owner: FutureOwner,
        key: FutexKey,
    ) -> Option<FutureHandle> {
        let _section = FUTURE_SECTION.acquire();
        let task = future.owner();
        let handle = self.register_inner(Box::new(future), owner)?;
        self.futex.add(key, FutexWaiter { future: handle, task });
        Some(handle)
    }

    pub(crate) fn futex_wake(&mut self, owner: FutureOwner, address: usize, count: usize) -> usize {
        let _section = FUTURE_SECTION.acquire();
        let key = FutexKey::new(owner, address);
        let mut woken = 0;
        while woken < count {
            let Some(waiter) = self.futex.pop_first(key) else {
                break;
            };
            let live = self
                .arena
                .borrow(waiter.future.into())
                .is_ok_and(|entry| !entry.future.is_completed());
            if !live {
                continue;
            }
            if let Ok(entry) = self.arena.borrow_mut(waiter.future.into()) {
                entry.future.complete();
            }
            self.notify_inner(waiter.future);
            woken += 1;
        }
        woken
    }

    pub fn register_waiter(&mut self, future_handle: FutureHandle, task_handle: TaskHandle) {
        let _section = FUTURE_SECTION.acquire();
        self.waiters.entry(future_handle).or_default().push(task_handle);
    }

    pub fn get(&mut self, handle: FutureHandle) -> Option<bool> {
        if let Ok(entry) = self.arena.borrow_mut(handle.into()) {
            Some(entry.future.is_completed())
        } else {
            None
        }
    }

    pub fn consume(&mut self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, Error> {
        let _section = FUTURE_SECTION.acquire();
        self.consume_inner(handle)
    }

    fn consume_inner(&mut self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, Error> {
        let mut removed = self.arena.remove(handle.into())?;
        self.futex.remove(handle);
        let owner = removed.future.owner();
        if let Some(handles) = self.by_owner.get_mut(&owner) {
            handles.retain(|live| *live != handle);
            if handles.is_empty() {
                self.by_owner.remove(&owner);
            }
        }
        if let FutureOwner::Group(group) = removed.owner {
            if let Some(handles) = self.by_group.get_mut(&group) {
                handles.retain(|live| *live != handle);
                if handles.is_empty() {
                    self.by_group.remove(&group);
                }
            }
        }
        waitset_graph::unlink_child(self, handle, removed.parents.take().unwrap_or_default());
        Ok(removed.future)
    }

    pub fn borrow_mut(&mut self, handle: FutureHandle) -> Result<&mut Box<dyn Future + Send + Sync>, Error> {
        let entry = self.arena.borrow_mut(handle.into())?;
        Ok(&mut entry.future)
    }

    pub fn notify(&mut self, handle: FutureHandle) {
        let _section = FUTURE_SECTION.acquire();
        self.notify_inner(handle);
    }

    pub fn notify_with_status(&mut self, handle: FutureHandle, status: i32) {
        let _section = FUTURE_SECTION.acquire();
        if let Ok(entry) = self.arena.borrow_mut(handle.into()) {
            if let Some(completion) = entry.future.as_any_mut().downcast_mut::<TaskCompletionFuture>() {
                completion.stamp(status);
            }
        }
        self.notify_inner(handle);
    }

    pub(crate) fn deliver(&mut self, handle: FutureHandle, message: Message) {
        let _section = FUTURE_SECTION.acquire();
        if let Ok(entry) = self.arena.borrow_mut(handle.into()) {
            entry.future.accept_message(message);
        }
        self.notify_inner(handle);
    }

    pub(crate) fn complete(&mut self, handle: FutureHandle) {
        let _section = FUTURE_SECTION.acquire();
        if let Ok(entry) = self.arena.borrow_mut(handle.into()) {
            entry.future.complete();
        }
        self.notify_inner(handle);
    }

    pub(crate) fn cancel_class(&self, handle: FutureHandle) -> Option<CancelClass> {
        self.arena
            .borrow(handle.into())
            .ok()
            .map(|entry| entry.future.cancel_class())
    }

    pub(crate) fn has_waiter(&self, handle: FutureHandle) -> bool {
        self.waiters.contains_key(&handle)
    }

    pub(crate) fn has_parents(&self, handle: FutureHandle) -> bool {
        self.arena
            .borrow(handle.into())
            .ok()
            .is_some_and(|entry| entry.parents.as_ref().is_some_and(|parents| !parents.is_empty()))
    }

    pub(crate) fn cancel(&mut self, handle: FutureHandle) {
        let _section = FUTURE_SECTION.acquire();
        self.futex.remove(handle);
        let parents = match self.arena.borrow_mut(handle.into()) {
            Ok(entry) => {
                entry.future.cancel();
                entry.parents.take().unwrap_or_default()
            }
            Err(_) => return,
        };
        waitset_graph::unlink_child(self, handle, parents);
        self.notify_inner(handle);
    }

    pub(crate) fn cancel_futex(&mut self, handle: FutureHandle) {
        let _section = FUTURE_SECTION.acquire();
        self.futex.remove(handle);
        let cancelled = match self.arena.borrow_mut(handle.into()) {
            Ok(entry) => {
                entry.future.cancel();
                true
            }
            Err(_) => false,
        };
        if cancelled {
            self.notify_inner(handle);
        }
    }

    pub(crate) fn completion_owner(&mut self, handle: FutureHandle) -> Option<TaskHandle> {
        self.arena
            .borrow(handle.into())
            .ok()
            .and_then(|entry| entry.future.as_any().downcast_ref::<TaskCompletionFuture>())
            .map(|completion| completion.owner())
    }

    pub(crate) fn discard_waiter(&mut self, task: TaskHandle) {
        let _section = FUTURE_SECTION.acquire();
        self.futex.remove_task(task);
        for waiters in self.waiters.values_mut() {
            waiters.retain(|waiter| *waiter != task);
        }
        self.waiters.retain(|_, waiters| !waiters.is_empty());
    }

    pub(crate) fn discard_owned(&mut self, task: TaskHandle, spare: Option<FutureHandle>) -> Vec<FutureHandle> {
        let _section = FUTURE_SECTION.acquire();
        let owned = self.by_owner.remove(&task).unwrap_or_default();
        let mut discarded = Vec::new();
        for handle in owned {
            if Some(handle) == spare {
                continue;
            }
            if self.consume_inner(handle).is_ok() {
                self.waiters.remove(&handle);
                discarded.push(handle);
            }
        }
        if let Some(spare) = spare {
            if self.is_live(spare) {
                self.by_owner.entry(task).or_default().push(spare);
            }
        }
        discarded
    }

    fn notify_inner(&mut self, handle: FutureHandle) {
        let waiters = self.waiters.remove(&handle).unwrap_or_default();
        self.wake_controller.wake_tasks(waiters);
        for parent in waitset_graph::cascade(self, handle) {
            self.notify_inner(parent);
        }
    }

    pub(crate) fn is_waitset(&mut self, handle: FutureHandle) -> bool {
        waitset_graph::is_waitset(self, handle)
    }

    pub(crate) fn attach(&mut self, set: FutureHandle, child: FutureHandle, tag: u32) -> Result<(), AttachError> {
        let _section = FUTURE_SECTION.acquire();
        let signalled = waitset_graph::attach(self, set, child, tag)?;
        if signalled {
            self.notify_inner(set);
        }
        Ok(())
    }

    pub(crate) fn detach(&mut self, set: FutureHandle, child: FutureHandle) -> Result<(), AttachError> {
        waitset_graph::detach(self, set, child)
    }

    pub(crate) fn take_pending(&mut self, set: FutureHandle) -> WaitsetTake {
        waitset_graph::take_pending(self, set)
    }

    pub(crate) fn drop_waitset(&mut self, set: FutureHandle) {
        let _section = FUTURE_SECTION.acquire();
        if !waitset_graph::detach_all(self, set) {
            return;
        }
        self.notify_inner(set);
        let _ = self.consume_inner(set);
    }

    pub(crate) fn reclaim_group(&mut self, group: GroupId) {
        let _section = FUTURE_SECTION.acquire();
        self.futex.remove_owner(FutureOwner::Group(group));
        let Some(abandoned) = self.by_group.remove(&group) else {
            return;
        };
        for handle in abandoned {
            self.notify_inner(handle);
            let _ = self.consume_inner(handle);
        }
    }

    pub(crate) fn is_live(&mut self, handle: FutureHandle) -> bool {
        FutureSlots::is_live(self, handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::arena::PAGE_SLOTS;
    use crate::kernel_cell::KernelCell;
    use crate::kernel_services::{init as init_services, services};
    use crate::task::Task;
    use crate::task::TaskState;
    use std::sync::Once;

    static INIT: Once = Once::new();

    fn setup() {
        INIT.call_once(|| {
            init_services();
            crate::scheduler::wire_scheduler_for_tests();
        });
    }

    const GHOST_OWNER: TaskHandle = TaskHandle::new(u16::MAX, 0);

    struct DummyFuture(TaskHandle);
    impl Future for DummyFuture {
        fn is_completed(&self) -> bool {
            false
        }
        fn owner(&self) -> TaskHandle {
            self.0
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

    struct RecordingWaker {
        woken: KernelCell<Vec<Vec<TaskHandle>>>,
    }

    impl RecordingWaker {
        fn new() -> Self {
            Self { woken: KernelCell::new(Vec::new()) }
        }

        fn take(&self) -> Vec<Vec<TaskHandle>> {
            core::mem::take(self.woken.borrow_mut())
        }
    }

    impl ForWakingTasks for RecordingWaker {
        fn wake_tasks(&self, handles: Vec<TaskHandle>) {
            self.woken.borrow_mut().push(handles);
        }
    }

    fn recorded_registry() -> (FutureRegistry, &'static RecordingWaker) {
        let recorder = Box::leak(Box::new(RecordingWaker::new()));
        (FutureRegistry::new_with_wake_controller(recorder), recorder)
    }

    #[test]
    fn notify_moves_waiters_to_ready() {
        setup();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let future_handle = services().future_registry.borrow_mut().register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        services().future_registry.borrow_mut().notify(future_handle);

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn notify_does_not_double_wake() {
        setup();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let future_handle = services().future_registry.borrow_mut().register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        // First notify moves task to Ready
        services().future_registry.borrow_mut().notify(future_handle);
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);

        // Second notify does nothing (no waiters left)
        services().future_registry.borrow_mut().notify(future_handle);
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn task_completion_future_starts_incomplete_with_clean_zero() {
        let future = TaskCompletionFuture::owned_by(TaskHandle::new(1, 0));

        assert!(!future.is_completed());
        assert_eq!(future.status(), system::exit::clean_status(0).unwrap());
    }

    #[test]
    fn task_completion_state_is_decoupled_from_task_state() {
        setup();
        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();

        let completion = Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0)));
        let future_handle = services().future_registry.borrow_mut().register(completion, FutureOwner::Kernel).unwrap();

        services().task_manager.borrow_mut().set_state(handle, TaskState::Terminated);
        assert_eq!(services().future_registry.borrow_mut().get(future_handle), Some(false));

        let status = system::exit::clean_status(7).unwrap();
        services().future_registry.borrow_mut().notify_with_status(future_handle, status);
        assert_eq!(services().future_registry.borrow_mut().get(future_handle), Some(true));
    }

    #[test]
    fn stamped_completion_survives_task_removal_and_slot_recycling() {
        setup();
        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();

        let completion = Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0)));
        let future_handle = services().future_registry.borrow_mut().register(completion, FutureOwner::Kernel).unwrap();

        let status = system::exit::clean_status(7).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Terminated);
        services().future_registry.borrow_mut().notify_with_status(future_handle, status);
        services().task_manager.borrow_mut().remove_task(handle);

        let occupier = services().task_manager.borrow_mut().add_task(Task::new("T", 0x1000, 0)).unwrap();
        assert_eq!(services().task_manager.borrow().get_state(occupier), TaskState::Created);

        let taken = services().future_registry.borrow_mut().consume(future_handle).unwrap();
        let completion = taken.into_any().downcast::<TaskCompletionFuture>().unwrap();
        assert!(completion.is_completed());
        assert_eq!(completion.status(), status);
    }

    #[test]
    fn notify_with_status_stamps_task_completion_future_and_wakes_waiters() {
        setup();
        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let completion = Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0)));
        let future_handle = services().future_registry.borrow_mut().register(completion, FutureOwner::Kernel).unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        let status = system::exit::encode(system::exit::EXIT_REASON_PANICKED, 0);
        services().future_registry.borrow_mut().notify_with_status(future_handle, status);

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
        let future = services().future_registry.borrow_mut().borrow_mut(future_handle).unwrap();
        let completion = future.as_any_mut().downcast_mut::<TaskCompletionFuture>().unwrap();
        assert!(completion.is_completed());
        assert_eq!(completion.status(), status);
    }

    #[test]
    fn notify_with_status_wakes_non_task_future_waiters_and_carries_no_status() {
        setup();
        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let future_handle = services().future_registry.borrow_mut().register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        services().future_registry.borrow_mut().notify_with_status(future_handle, 7);

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn consumed_task_completion_future_carries_the_stamped_status() {
        let mut registry = recorded_registry().0;

        let completion = Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0)));
        let future_handle = registry.register(completion, FutureOwner::Kernel).unwrap();

        let status = system::exit::clean_status(3).unwrap();
        registry.notify_with_status(future_handle, status);

        let taken = registry.consume(future_handle).unwrap();
        let completion = taken.into_any().downcast::<TaskCompletionFuture>().unwrap();
        assert!(completion.is_completed());
        assert_eq!(completion.status(), status);
    }

    #[test]
    fn notify_with_status_on_unknown_handle_is_inert() {
        let mut registry = recorded_registry().0;
        let completion = Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0)));
        let live_handle = registry.register(completion, FutureOwner::Kernel).unwrap();
        let _ = registry.consume(live_handle).unwrap();

        registry.notify_with_status(live_handle, 5);
    }

    // === Ownership stamping tests ===

    fn owner_of(registry: &FutureRegistry, handle: FutureHandle) -> FutureOwner {
        registry
            .arena
            .borrow(handle.into())
            .map(|entry| entry.owner)
            .unwrap_or(FutureOwner::Free)
    }

    fn parent_links(registry: &FutureRegistry, handle: FutureHandle) -> usize {
        registry
            .arena
            .borrow(handle.into())
            .ok()
            .and_then(|entry| entry.parents.as_ref().map(|links| links.len()))
            .unwrap_or(0)
    }

    #[test]
    fn register_stamps_the_owner_and_consume_clears_it() {
        let mut registry = recorded_registry().0;
        let group = GroupId::allocate();
        let handle = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(group))
            .unwrap();
        assert_eq!(owner_of(&registry, handle), FutureOwner::Group(group));

        registry.consume(handle).unwrap();
        assert_eq!(owner_of(&registry, handle), FutureOwner::Free);
    }

    #[test]
    fn a_recycled_slot_carries_the_new_owner() {
        let mut registry = recorded_registry().0;
        let kernel_slot = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();
        assert_eq!(owner_of(&registry, kernel_slot), FutureOwner::Kernel);
        registry.consume(kernel_slot).unwrap();

        for _ in 1..PAGE_SLOTS {
            registry
                .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel)
                .unwrap();
        }
        let group = GroupId::allocate();
        let recycled = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(group))
            .unwrap();
        assert_eq!(recycled.index(), kernel_slot.index());
        assert_eq!(owner_of(&registry, recycled), FutureOwner::Group(group));
    }

    // === Reclaim tests ===

    #[test]
    fn reclaim_group_frees_only_the_owners_slots() {
        let mut registry = recorded_registry().0;
        let doomed = GroupId::allocate();
        let neighbor = GroupId::allocate();
        let owned = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(doomed))
            .unwrap();
        let other = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(neighbor))
            .unwrap();
        let kernel_slot = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();

        registry.reclaim_group(doomed);

        assert_eq!(registry.get(owned), None);
        assert_eq!(owner_of(&registry, owned), FutureOwner::Free);
        assert_eq!(registry.get(other), Some(false));
        assert_eq!(registry.get(kernel_slot), Some(false));

        registry.reclaim_group(GroupId::allocate());
        assert_eq!(registry.get(other), Some(false));
        assert_eq!(registry.get(kernel_slot), Some(false));
    }

    #[test]
    fn the_group_index_shrinks_as_its_futures_are_consumed() {
        let mut registry = recorded_registry().0;
        let doomed = GroupId::allocate();
        let first = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(doomed))
            .unwrap();
        let second = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(doomed))
            .unwrap();
        assert_eq!(registry.by_group.get(&doomed).map(Vec::as_slice), Some(&[first, second][..]));

        registry.consume(first).unwrap();
        assert_eq!(registry.by_group.get(&doomed).map(Vec::as_slice), Some(&[second][..]));

        registry.consume(second).unwrap();
        assert!(!registry.by_group.contains_key(&doomed));
    }

    #[test]
    fn reclaim_group_empties_only_its_own_index_entry() {
        let mut registry = recorded_registry().0;
        let doomed = GroupId::allocate();
        let neighbor = GroupId::allocate();
        let set = registry
            .register(Box::new(WaitsetFuture::owned_by(GHOST_OWNER)), FutureOwner::Group(neighbor))
            .unwrap();
        let child = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(doomed))
            .unwrap();
        registry.attach(set, child, 1).unwrap();

        registry.reclaim_group(doomed);

        assert_eq!(registry.get(child), None);
        assert!(!registry.by_group.contains_key(&doomed));
        assert_eq!(registry.by_group.get(&neighbor).map(Vec::as_slice), Some(&[set][..]));
        assert!(registry.is_waitset(set));
        assert!(matches!(registry.take_pending(set), WaitsetTake::Empty));
    }

    #[test]
    fn reclaim_wakes_a_parked_cross_group_waiter_which_consumes_to_an_honest_error() {
        setup();
        let doomed = GroupId::allocate();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let future_handle = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(doomed))
            .unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        services().future_registry.borrow_mut().reclaim_group(doomed);

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
        let consumed = services().future_registry.borrow_mut().consume(future_handle);
        assert!(matches!(consumed, Err(Error::NotFound)));
    }

    #[test]
    fn reclaim_purges_the_childs_parent_links_and_leaves_the_waitset_alive() {
        let mut registry = recorded_registry().0;
        let doomed = GroupId::allocate();
        let set_owner = GroupId::allocate();
        let set = registry
            .register(Box::new(WaitsetFuture::owned_by(GHOST_OWNER)), FutureOwner::Group(set_owner))
            .unwrap();
        let child = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(doomed))
            .unwrap();
        registry.attach(set, child, 1).unwrap();

        registry.reclaim_group(doomed);

        assert_eq!(registry.get(child), None);
        assert_eq!(parent_links(&registry, child), 0);
        assert!(registry.is_waitset(set));
        assert!(matches!(registry.take_pending(set), WaitsetTake::Empty));
    }

    #[test]
    fn a_reclaimed_slot_recycled_by_the_kernel_is_immune_to_the_dead_groups_handles() {
        let mut registry = recorded_registry().0;
        let doomed = GroupId::allocate();
        let doomed_handle = registry
            .register(Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0))), FutureOwner::Group(doomed))
            .unwrap();

        registry.reclaim_group(doomed);

        for _ in 1..PAGE_SLOTS {
            registry
                .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel)
                .unwrap();
        }
        let recycled = registry
            .register(Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0))), FutureOwner::Kernel)
            .unwrap();
        assert_eq!(recycled.index(), doomed_handle.index());

        registry.notify_with_status(doomed_handle, system::exit::clean_status(9).unwrap());

        assert_eq!(registry.get(recycled), Some(false));
        assert!(registry.consume(doomed_handle).is_err());
        assert_eq!(owner_of(&registry, recycled), FutureOwner::Kernel);
    }

    #[test]
    fn kernel_owned_slots_survive_every_sweep() {
        let mut registry = recorded_registry().0;
        let kernel_slot = registry
            .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();
        for _ in 0..5 {
            let group = GroupId::allocate();
            let slot = registry
                .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Group(group))
                .unwrap();
            registry.reclaim_group(group);
            assert_eq!(registry.get(slot), None);
            assert_eq!(registry.get(kernel_slot), Some(false));
        }
    }

    #[test]
    fn a_child_group_sweep_spares_the_parents_completion_future() {
        let mut registry = recorded_registry().0;
        let parent_group = GroupId::allocate();
        let child_group = GroupId::allocate();
        let completion = registry
            .register(Box::new(TaskCompletionFuture::owned_by(TaskHandle::new(1, 0))), FutureOwner::Group(parent_group))
            .unwrap();
        let child_slot = registry
            .register(Box::new(TimeFuture::owned_by(GHOST_OWNER)), FutureOwner::Group(child_group))
            .unwrap();

        registry.reclaim_group(child_group);

        assert_eq!(registry.get(child_slot), None);
        assert_eq!(registry.get(completion), Some(false));
        let status = system::exit::clean_status(3).unwrap();
        registry.notify_with_status(completion, status);
        let taken = registry.consume(completion).unwrap();
        let completion = taken.into_any().downcast::<TaskCompletionFuture>().unwrap();
        assert_eq!(completion.status(), status);
    }

    // === TimeFuture tests ===

    #[test]
    fn time_future_starts_not_completed() {
        let future = TimeFuture::owned_by(GHOST_OWNER);
        assert!(!future.is_completed());
    }

    #[test]
    fn time_future_complete_flips_flag() {
        let mut future = TimeFuture::owned_by(GHOST_OWNER);
        future.complete();
        assert!(future.is_completed());
    }

    #[test]
    fn time_future_multiple_completes_are_idempotent() {
        let mut future = TimeFuture::owned_by(GHOST_OWNER);
        future.complete();
        future.complete();
        future.complete();
        assert!(future.is_completed());
    }

    #[test]
    fn time_future_answers_the_timer_class_and_cancel_completes_it_with_the_cancelled_code() {
        let mut future = TimeFuture::owned_by(GHOST_OWNER);
        assert_eq!(future.cancel_class(), CancelClass::Timer);
        future.cancel();
        assert!(future.is_completed());
        assert_eq!(future.report(), FutureReport::Failed(ErrorCode::FutureCancelled));
    }

    #[test]
    fn task_completion_and_waitset_futures_keep_the_refused_class() {
        assert_eq!(
            TaskCompletionFuture::owned_by(TaskHandle::new(1, 0)).cancel_class(),
            CancelClass::Refused
        );
        assert_eq!(WaitsetFuture::owned_by(GHOST_OWNER).cancel_class(), CancelClass::Refused);
    }

    #[test]
    fn a_future_without_an_override_keeps_the_refused_class_and_a_noop_cancel() {
        let mut future = DummyFuture(GHOST_OWNER);
        assert_eq!(future.cancel_class(), CancelClass::Refused);
        future.cancel();
        assert!(!future.is_completed());
    }

    #[test]
    fn future_registry_can_complete_time_future_via_trait() {
        let mut registry = recorded_registry().0;
        let time_future = Box::new(TimeFuture::owned_by(GHOST_OWNER));
        let handle = registry.register(time_future, FutureOwner::Kernel).unwrap();

        assert!(!registry.get(handle).unwrap());

        // Complete through the trait object (simulates timer firing)
        if let Ok(future) = registry.borrow_mut(handle) {
            future.complete();
        }

        assert!(registry.get(handle).unwrap());
    }

    #[test]
    fn complete_default_noop_does_not_affect_other_futures() {
        let mut registry = recorded_registry().0;
        let dummy = Box::new(DummyFuture(GHOST_OWNER));
        let handle = registry.register(dummy, FutureOwner::Kernel).unwrap();

        assert!(!registry.get(handle).unwrap());

        // Calling complete() on a non-TimeFuture is a no-op
        if let Ok(future) = registry.borrow_mut(handle) {
            future.complete();
        }

        assert!(!registry.get(handle).unwrap());
    }

    #[test]
    fn the_timer_port_completes_the_time_future_and_wakes_the_waiter() {
        setup();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let future_handle = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        services().timer_handler.complete_timer_future(future_handle);

        assert_eq!(services().future_registry.borrow_mut().get(future_handle), Some(true));
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn deliver_stamps_the_message_and_wakes_the_waiter_in_one_call() {
        let (mut registry, recorder) = recorded_registry();
        let waiter = TaskHandle::new(63, 0);
        let handle = registry
            .register(Box::new(crate::ipc::message_future::IpcMessageFuture::owned_by(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();
        registry.register_waiter(handle, waiter);

        let message = Message::new(9, &[0x5C; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        registry.deliver(handle, message);

        assert_eq!(registry.get(handle), Some(true));
        {
            let future = registry.borrow_mut(handle).unwrap();
            let ipc_future = future.as_any().downcast_ref::<crate::ipc::message_future::IpcMessageFuture>().unwrap();
            assert_eq!(ipc_future.result().unwrap().data(), &[0x5C; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        }
        assert_eq!(recorder.take(), alloc::vec![alloc::vec![waiter]]);
    }

    #[test]
    fn deliver_to_a_dead_handle_wakes_nothing() {
        let (mut registry, recorder) = recorded_registry();

        registry.deliver(FutureHandle::new(980, 3), Message::new(1, &[0u8; system::ipc::MESSAGE_PAYLOAD_BYTES]));

        assert_eq!(recorder.take(), alloc::vec![Vec::new()]);
    }

    #[test]
    fn deliver_to_a_non_ipc_future_leaves_it_incomplete_and_wakes_its_waiter() {
        let (mut registry, recorder) = recorded_registry();
        let waiter = TaskHandle::new(64, 0);
        let handle = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.register_waiter(handle, waiter);

        registry.deliver(handle, Message::new(2, &[0u8; system::ipc::MESSAGE_PAYLOAD_BYTES]));

        assert_eq!(registry.get(handle), Some(false));
        assert_eq!(recorder.take(), alloc::vec![alloc::vec![waiter]]);
    }

    #[test]
    fn delivering_a_message_wakes_the_blocked_task_and_leaves_no_waiter_entry() {
        setup();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        let future_handle = services()
            .future_registry
            .borrow_mut()
            .register(
                Box::new(crate::ipc::message_future::IpcMessageFuture::owned_by(GHOST_OWNER)),
                FutureOwner::Kernel,
            )
            .unwrap();
        services().future_registry.borrow_mut().register_waiter(future_handle, handle);

        services().future_registry.borrow_mut().deliver(
            future_handle,
            Message::new(1, &[0x5A; system::ipc::MESSAGE_PAYLOAD_BYTES]),
        );

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
        assert!(!services().future_registry.borrow().waiters.contains_key(&future_handle));
    }

    #[test]
    fn registry_complete_marks_the_future_and_wakes_the_waiter() {
        let (mut registry, recorder) = recorded_registry();
        let waiter = TaskHandle::new(65, 0);
        let handle = registry.register(Box::new(TimeFuture::owned_by(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.register_waiter(handle, waiter);

        registry.complete(handle);

        assert_eq!(registry.get(handle), Some(true));
        assert_eq!(recorder.take(), alloc::vec![alloc::vec![waiter]]);
    }

    // === Waitset registry tests ===

    fn register_waitset(registry: &mut FutureRegistry) -> FutureHandle {
        registry.register(Box::new(WaitsetFuture::owned_by(GHOST_OWNER)), FutureOwner::Kernel).unwrap()
    }

    fn expect_event(take: WaitsetTake, expected_child: FutureHandle, expected_tag: u32) {
        match take {
            WaitsetTake::Event(event) => {
                assert_eq!(event.child, expected_child.pack() as u32);
                assert_eq!(event.tag, expected_tag);
            }
            WaitsetTake::Empty => panic!("expected recorded event, queue was empty"),
            WaitsetTake::Gone => panic!("expected recorded event, waitset was gone"),
        }
    }

    fn waitset_of(registry: &mut FutureRegistry, handle: FutureHandle) -> &WaitsetFuture {
        registry
            .borrow_mut(handle)
            .unwrap()
            .as_any()
            .downcast_ref::<WaitsetFuture>()
            .unwrap()
    }

    #[test]
    fn fresh_waitset_reports_not_completed_and_empty_take() {
        let mut registry = recorded_registry().0;
        let set = register_waitset(&mut registry);
        assert_eq!(registry.get(set), Some(false));
        assert!(matches!(registry.take_pending(set), WaitsetTake::Empty));
    }

    #[test]
    fn notify_child_records_event_and_wakes_parent_waiter() {
        setup();

        let mut registry = services().future_registry.borrow_mut();
        let set = register_waitset(&mut registry);
        let child = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.attach(set, child, 9).unwrap();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);
        registry.register_waiter(set, handle);

        registry.notify(child);

        expect_event(registry.take_pending(set), child, 9);
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn completing_an_attached_time_future_reports_to_the_waitset_and_wakes_its_waiter() {
        setup();

        let mut registry = services().future_registry.borrow_mut();
        let set = register_waitset(&mut registry);
        let timer = registry
            .register(Box::new(TimeFuture::owned_by(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();
        registry.attach(set, timer, 4).unwrap();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);
        registry.register_waiter(set, handle);

        registry.complete(timer);

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
        expect_event(registry.take_pending(set), timer, 4);
    }

    #[test]
    fn notify_wakes_the_handles_own_waiters_before_the_waitset_cascade() {
        let (mut registry, recorder) = recorded_registry();
        let own_waiter = TaskHandle::new(60, 0);
        let set_waiter = TaskHandle::new(61, 0);
        let set = register_waitset(&mut registry);
        let child = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.attach(set, child, 1).unwrap();
        registry.register_waiter(child, own_waiter);
        registry.register_waiter(set, set_waiter);

        registry.notify(child);

        assert_eq!(recorder.take(), alloc::vec![alloc::vec![own_waiter], alloc::vec![set_waiter]]);
    }

    #[test]
    fn a_second_completed_child_records_without_waking_the_parent_again() {
        let (mut registry, recorder) = recorded_registry();
        let set_waiter = TaskHandle::new(62, 0);
        let set = register_waitset(&mut registry);
        let first = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        let second = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.attach(set, first, 1).unwrap();
        registry.attach(set, second, 2).unwrap();
        registry.register_waiter(set, set_waiter);

        registry.notify(first);
        assert_eq!(recorder.take(), alloc::vec![Vec::new(), alloc::vec![set_waiter]]);

        registry.notify(second);
        assert!(recorder.take().iter().all(|woken| !woken.contains(&set_waiter)));

        expect_event(registry.take_pending(set), first, 1);
        expect_event(registry.take_pending(set), second, 2);
    }

    #[test]
    fn consume_prunes_edge_and_row_and_recycled_slot_starts_clean() {
        let mut registry = recorded_registry().0;
        let set = register_waitset(&mut registry);
        let child = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.attach(set, child, 1).unwrap();

        registry.consume(child).unwrap();

        assert_eq!(waitset_of(&mut registry, set).child_count(), 0);
        assert!(matches!(registry.take_pending(set), WaitsetTake::Empty));
        assert_eq!(parent_links(&registry, child), 0);

        for _ in 2..PAGE_SLOTS {
            registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        }
        let recycled = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        assert_eq!(recycled.index(), child.index());
        assert_eq!(recycled.generation(), (child.generation() + 1) & 0x7FFF);
        let fresh_set = register_waitset(&mut registry);

        registry.attach(fresh_set, recycled, 4).unwrap();
        registry.notify(recycled);
        expect_event(registry.take_pending(fresh_set), recycled, 4);
        assert!(matches!(registry.take_pending(set), WaitsetTake::Empty));
    }

    #[test]
    fn notify_with_stale_generation_restores_occupant_row_without_recording() {
        let mut registry = recorded_registry().0;
        let old_set = register_waitset(&mut registry);
        let child = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.attach(old_set, child, 1).unwrap();
        registry.consume(child).unwrap();

        let fresh = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        let fresh_set = register_waitset(&mut registry);
        registry.attach(fresh_set, fresh, 7).unwrap();

        let stale = FutureHandle::new(fresh.index(), (fresh.generation() + 1) & 0x7FFF);
        registry.notify(stale);

        assert!(waitset_of(&mut registry, fresh_set).has_child(fresh));
        assert!(!waitset_of(&mut registry, fresh_set).is_completed());
        assert!(matches!(registry.take_pending(old_set), WaitsetTake::Empty));
        assert_eq!(parent_links(&registry, fresh), 1);
    }

    #[test]
    fn drop_waitset_wakes_blocked_waiter_prunes_child_and_is_idempotent() {
        setup();

        let mut registry = services().future_registry.borrow_mut();
        let set = register_waitset(&mut registry);
        let child = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.attach(set, child, 1).unwrap();

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);
        registry.register_waiter(set, handle);

        registry.drop_waitset(set);

        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
        assert!(matches!(registry.take_pending(set), WaitsetTake::Gone));
        assert_eq!(parent_links(&registry, child), 0);
        registry.drop_waitset(set);
    }

    #[test]
    fn completion_owner_reads_the_stamped_task_and_refuses_other_futures() {
        let mut registry = recorded_registry().0;
        let owner = TaskHandle::new(7, 2);
        let completion = registry.register(Box::new(TaskCompletionFuture::owned_by(owner)), FutureOwner::Kernel).unwrap();
        assert_eq!(registry.completion_owner(completion), Some(owner));

        let plain = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        assert_eq!(registry.completion_owner(plain), None);
        assert_eq!(registry.completion_owner(FutureHandle::new(999, 3)), None);
    }

    #[test]
    fn discard_waiter_evicts_the_task_from_every_waiter_list() {
        let mut registry = recorded_registry().0;
        let ghost = TaskHandle::new(40, 0);
        let first = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        let second = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        let live = TaskHandle::new(41, 0);
        registry.register_waiter(first, ghost);
        registry.register_waiter(first, live);
        registry.register_waiter(second, ghost);

        registry.discard_waiter(ghost);

        assert_eq!(registry.waiters.get(&first), Some(&alloc::vec![live]));
        assert!(!registry.waiters.contains_key(&second));
    }

    #[test]
    fn discarded_waiter_is_not_woken_by_a_later_notify() {
        let mut registry = recorded_registry().0;
        let ghost = TaskHandle::new(42, 0);
        let future = registry.register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel).unwrap();
        registry.register_waiter(future, ghost);
        registry.discard_waiter(ghost);

        registry.notify(future);

        assert!(!registry.waiters.contains_key(&future));
    }

    #[test]
    fn register_indexes_every_future_by_owner() {
        let mut registry = recorded_registry().0;
        let victim = TaskHandle::new(50, 0);
        let first = registry
            .register(Box::new(TimeFuture::owned_by(victim)), FutureOwner::Kernel)
            .unwrap();
        let second = registry
            .register(Box::new(WaitsetFuture::owned_by(victim)), FutureOwner::Kernel)
            .unwrap();

        assert_eq!(registry.by_owner.get(&victim), Some(&alloc::vec![first, second]));
    }

    #[test]
    fn consume_prunes_the_owner_index_and_empty_rows_disappear() {
        let mut registry = recorded_registry().0;
        let victim = TaskHandle::new(51, 0);
        let first = registry
            .register(Box::new(DummyFuture(victim)), FutureOwner::Kernel)
            .unwrap();
        let second = registry
            .register(Box::new(DummyFuture(victim)), FutureOwner::Kernel)
            .unwrap();

        registry.consume(first).unwrap();

        assert_eq!(registry.by_owner.get(&victim), Some(&alloc::vec![second]));
        registry.consume(second).unwrap();
        assert!(!registry.by_owner.contains_key(&victim));
    }

    #[test]
    fn discard_owned_frees_every_future_of_the_task_and_spares_the_named_completion() {
        let mut registry = recorded_registry().0;
        let victim = TaskHandle::new(52, 0);
        let bystander = TaskHandle::new(53, 0);
        let sleeper = registry
            .register(Box::new(TimeFuture::owned_by(victim)), FutureOwner::Kernel)
            .unwrap();
        let set = registry
            .register(Box::new(WaitsetFuture::owned_by(victim)), FutureOwner::Kernel)
            .unwrap();
        let completion = registry
            .register(Box::new(TaskCompletionFuture::owned_by(victim)), FutureOwner::Kernel)
            .unwrap();
        let foreign = registry
            .register(Box::new(DummyFuture(bystander)), FutureOwner::Kernel)
            .unwrap();

        let mut discarded = registry.discard_owned(victim, Some(completion));
        discarded.sort_by_key(|handle| handle.index());

        let mut expected = alloc::vec![sleeper, set];
        expected.sort_by_key(|handle| handle.index());
        assert_eq!(discarded, expected);
        assert_eq!(registry.get(sleeper), None);
        assert_eq!(registry.get(set), None);
        assert_eq!(registry.get(completion), Some(false));
        assert_eq!(registry.get(foreign), Some(false));
        assert_eq!(registry.by_owner.get(&victim), Some(&alloc::vec![completion]));
    }

    #[test]
    fn discard_owned_detaches_the_victims_children_from_foreign_waitsets() {
        let mut registry = recorded_registry().0;
        let victim = TaskHandle::new(54, 0);
        let foreign_set = registry
            .register(Box::new(WaitsetFuture::owned_by(GHOST_OWNER)), FutureOwner::Kernel)
            .unwrap();
        let child = registry
            .register(Box::new(DummyFuture(victim)), FutureOwner::Kernel)
            .unwrap();
        registry.attach(foreign_set, child, 3).unwrap();

        let discarded = registry.discard_owned(victim, None);

        assert_eq!(discarded, alloc::vec![child]);
        assert_eq!(waitset_of(&mut registry, foreign_set).child_count(), 0);
        assert_eq!(parent_links(&registry, child), 0);
    }

    #[test]
    fn discard_owned_releases_the_parked_waiter_entry_of_each_freed_future() {
        let mut registry = recorded_registry().0;
        let victim = TaskHandle::new(55, 0);
        let parked = registry
            .register(Box::new(DummyFuture(victim)), FutureOwner::Kernel)
            .unwrap();
        registry.register_waiter(parked, victim);

        registry.discard_owned(victim, None);

        assert!(!registry.waiters.contains_key(&parked));
    }

    #[test]
    fn a_spared_completion_consumed_after_the_sweep_leaves_no_owner_row() {
        let mut registry = recorded_registry().0;
        let victim = TaskHandle::new(56, 0);
        let completion = registry
            .register(Box::new(TaskCompletionFuture::owned_by(victim)), FutureOwner::Kernel)
            .unwrap();

        registry.discard_owned(victim, Some(completion));
        registry.consume(completion).unwrap();

        assert!(!registry.by_owner.contains_key(&victim));
        assert_eq!(registry.discard_owned(victim, None), alloc::vec![]);
    }

    fn register_test_futex(
        registry: &mut FutureRegistry,
        owner: FutureOwner,
        address: usize,
        task: TaskHandle,
    ) -> FutureHandle {
        let key = FutexKey::new(owner, address);
        registry
            .register_futex(FutexFuture::owned_by(task), owner, key)
            .unwrap()
    }

    #[test]
    fn futex_wake_without_a_waiter_answers_zero() {
        let (mut registry, _) = recorded_registry();
        let owner = FutureOwner::Group(GroupId::allocate());
        assert_eq!(registry.futex_wake(owner, 0x2000, 4), 0);
    }

    #[test]
    fn futex_wake_completes_the_requested_count_in_fifo_order() {
        let (mut registry, recorder) = recorded_registry();
        let owner = FutureOwner::Group(GroupId::allocate());
        let address = 0x2000;
        let first_task = TaskHandle::new(70, 0);
        let second_task = TaskHandle::new(71, 0);
        let third_task = TaskHandle::new(72, 0);
        let first = register_test_futex(&mut registry, owner, address, first_task);
        let second = register_test_futex(&mut registry, owner, address, second_task);
        let third = register_test_futex(&mut registry, owner, address, third_task);
        registry.register_waiter(first, first_task);
        registry.register_waiter(second, second_task);
        registry.register_waiter(third, third_task);

        assert_eq!(registry.futex_wake(owner, address, 2), 2);
        assert_eq!(registry.get(first), Some(true));
        assert_eq!(registry.get(second), Some(true));
        assert_eq!(registry.get(third), Some(false));
        assert_eq!(recorder.take(), alloc::vec![alloc::vec![first_task], alloc::vec![second_task]]);

        assert_eq!(registry.futex_wake(owner, address, 2), 1);
        assert_eq!(registry.get(third), Some(true));
        assert_eq!(recorder.take(), alloc::vec![alloc::vec![third_task]]);
    }

    #[test]
    fn cancelling_a_futex_removes_its_waiter() {
        let (mut registry, _) = recorded_registry();
        let owner = FutureOwner::Group(GroupId::allocate());
        let task = TaskHandle::new(73, 0);
        let handle = register_test_futex(&mut registry, owner, 0x2000, task);

        registry.cancel(handle);

        assert_eq!(registry.get(handle), Some(true));
        assert_eq!(registry.futex_wake(owner, 0x2000, 1), 0);
        let future = registry.borrow_mut(handle).unwrap();
        assert_eq!(future.report(), FutureReport::Failed(ErrorCode::FutureCancelled));
    }

    #[test]
    fn a_killed_futex_waiter_does_not_take_a_wake() {
        let (mut registry, recorder) = recorded_registry();
        let owner = FutureOwner::Group(GroupId::allocate());
        let address = 0x2000;
        let dead = TaskHandle::new(74, 0);
        let live = TaskHandle::new(75, 0);
        let dead_future = register_test_futex(&mut registry, owner, address, dead);
        let live_future = register_test_futex(&mut registry, owner, address, live);
        registry.register_waiter(dead_future, dead);
        registry.register_waiter(live_future, live);

        registry.discard_waiter(dead);
        registry.discard_owned(dead, None);

        assert_eq!(registry.get(dead_future), None);
        assert_eq!(registry.futex_wake(owner, address, 1), 1);
        assert_eq!(registry.get(live_future), Some(true));
        assert_eq!(recorder.take(), alloc::vec![alloc::vec![live]]);
    }

    #[test]
    fn group_release_removes_only_that_groups_futex_waiters() {
        let (mut registry, _) = recorded_registry();
        let doomed = GroupId::allocate();
        let live = GroupId::allocate();
        let address = 0x2000;
        let doomed_future = register_test_futex(
            &mut registry,
            FutureOwner::Group(doomed),
            address,
            TaskHandle::new(76, 0),
        );
        let live_future = register_test_futex(
            &mut registry,
            FutureOwner::Group(live),
            address,
            TaskHandle::new(77, 0),
        );

        registry.reclaim_group(doomed);

        assert_eq!(registry.get(doomed_future), None);
        assert_eq!(registry.futex_wake(FutureOwner::Group(doomed), address, 1), 0);
        assert_eq!(registry.get(live_future), Some(false));
        assert_eq!(registry.futex_wake(FutureOwner::Group(live), address, 1), 1);
        assert_eq!(registry.get(live_future), Some(true));
    }

    #[test]
    fn a_full_future_registry_does_not_add_a_futex_waiter() {
        let (mut registry, _) = recorded_registry();
        for _ in 0..FUTURE_SLOTS {
            registry
                .register(Box::new(DummyFuture(GHOST_OWNER)), FutureOwner::Kernel)
                .unwrap();
        }
        let owner = FutureOwner::Group(GroupId::allocate());
        let key = FutexKey::new(owner, 0x2000);
        let before = registry.futex.len();

        assert!(registry
            .register_futex(FutexFuture::owned_by(GHOST_OWNER), owner, key)
            .is_none());
        assert_eq!(registry.futex.len(), before);
    }

    #[test]
    fn task_completion_future_reports_its_stamped_status() {
        setup();
        let mut completion = TaskCompletionFuture::owned_by(TaskHandle::new(90, 0));
        let status = system::exit::clean_status(9).unwrap();
        completion.stamp(status);
        assert_eq!(completion.report(), FutureReport::Status(status));
    }

    #[test]
    fn time_future_and_a_waitset_report_nothing() {
        setup();
        assert_eq!(TimeFuture::owned_by(GHOST_OWNER).report(), FutureReport::Nothing);
        assert_eq!(WaitsetFuture::owned_by(GHOST_OWNER).report(), FutureReport::Nothing);
    }
}


