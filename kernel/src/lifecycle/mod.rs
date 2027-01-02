pub(crate) mod adapters;

use crate::handle::FutureHandle;
use crate::ports::driven::{
    ForDiscardingTaskResources, ForReadingTaskRecords, ForReleasingGroupResources,
    ForRetiringTasks, ForRevokingIoGrants, ForSettlingCompletions,
};
use crate::task::{TaskHandle, TaskState};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum KillError {
    TargetTerminated,
    TargetRunning,
}

pub(crate) struct LifecyclePorts {
    pub(crate) records: &'static dyn ForReadingTaskRecords,
    pub(crate) completions: &'static dyn ForSettlingCompletions,
    pub(crate) discarder: &'static dyn ForDiscardingTaskResources,
    pub(crate) io: &'static dyn ForRevokingIoGrants,
    pub(crate) groups: &'static dyn ForReleasingGroupResources,
    pub(crate) scheduler: &'static dyn ForRetiringTasks,
}

pub(crate) struct TaskLifecycle {
    ports: LifecyclePorts,
}

impl TaskLifecycle {
    fn new(ports: LifecyclePorts) -> Self {
        TaskLifecycle { ports }
    }

    pub(crate) fn terminate(&self, task: TaskHandle, status: i32) {
        let completion = self.ports.records.completion_future(task);
        self.teardown(task, status, completion);
    }

    pub(crate) fn kill(&self, completion: FutureHandle, running: Option<TaskHandle>) -> Result<(), KillError> {
        let Some(owner) = self.ports.completions.owner_of(completion) else {
            return Err(KillError::TargetTerminated);
        };
        if Some(owner) == running {
            return Err(KillError::TargetRunning);
        }
        match self.ports.records.state(owner) {
            TaskState::Terminated => return Err(KillError::TargetTerminated),
            TaskState::Running => return Err(KillError::TargetRunning),
            _ => {}
        }

        let owner_group = self.ports.records.group(owner);
        let same_group = owner_group.is_some()
            && running.and_then(|caller| self.ports.records.group(caller)) == owner_group;
        if same_group {
            self.kill_one(owner, Some(completion));
            return Ok(());
        }

        let Some(group) = owner_group else {
            self.kill_one(owner, Some(completion));
            return Ok(());
        };
        let targets = self.ports.records.group_members(group);
        for task in &targets {
            match self.ports.records.state(*task) {
                TaskState::Terminated => return Err(KillError::TargetTerminated),
                TaskState::Running => return Err(KillError::TargetRunning),
                _ => {}
            }
        }
        for task in targets {
            let task_completion = if task == owner {
                Some(completion)
            } else {
                self.ports.records.completion_future(task)
            };
            self.kill_one(task, task_completion);
        }
        Ok(())
    }

    pub(crate) fn terminate_group(&self, current: TaskHandle, status: i32) {
        let Some(group) = self.ports.records.group(current) else {
            self.terminate(current, status);
            return;
        };
        let targets = self.ports.records.group_members(group);
        for task in targets {
            if task == current {
                continue;
            }
            let completion = self.ports.records.completion_future(task);
            self.teardown_and_retire(task, status, completion);
        }
        self.terminate(current, status);
    }

    fn kill_one(&self, task: TaskHandle, completion: Option<FutureHandle>) {
        self.teardown_and_retire(task, system::exit::interrupted_status(), completion);
    }

    fn teardown_and_retire(&self, task: TaskHandle, status: i32, completion: Option<FutureHandle>) {
        self.teardown(task, status, completion);
        self.ports.scheduler.retire(task);
    }

    fn teardown(&self, task: TaskHandle, status: i32, completion: Option<FutureHandle>) {
        if let Some(completion) = completion {
            self.ports.completions.settle(completion, status);
        }
        self.ports.records.mark_terminated(task);
        self.ports.discarder.discard(task, completion);
        self.ports.io.revoke(task);
        if let Some(group) = self.ports.records.group(task) {
            if !self.ports.records.group_has_live_members(group) {
                self.ports.groups.release(group);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_cell::KernelCell;
    use crate::task::GroupId;
    use alloc::boxed::Box;
    use alloc::vec;
    use alloc::vec::Vec;

    const VICTIM: TaskHandle = TaskHandle::new(7, 1);
    const OTHER: TaskHandle = TaskHandle::new(8, 2);
    const COMPLETION: FutureHandle = FutureHandle::new(3, 1);
    const SIBLING_COMPLETION: FutureHandle = FutureHandle::new(4, 1);

    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        Settle(FutureHandle, i32),
        MarkTerminated(TaskHandle),
        Discard(TaskHandle),
        Revoke(TaskHandle),
        ReleaseGroup(GroupId),
        Retire(TaskHandle),
    }

    struct Fake {
        events: KernelCell<Vec<Event>>,
        completion: KernelCell<Option<FutureHandle>>,
        completions: KernelCell<Vec<(TaskHandle, FutureHandle)>>,
        owner: KernelCell<Option<TaskHandle>>,
        owner_state: KernelCell<TaskState>,
        group: KernelCell<Option<GroupId>>,
        group_live: KernelCell<bool>,
        members: KernelCell<Vec<TaskHandle>>,
        terminated: KernelCell<Vec<TaskHandle>>,
    }

    fn fake() -> &'static Fake {
        Box::leak(Box::new(Fake {
            events: KernelCell::new(Vec::new()),
            completion: KernelCell::new(Some(COMPLETION)),
            completions: KernelCell::new(Vec::new()),
            owner: KernelCell::new(Some(VICTIM)),
            owner_state: KernelCell::new(TaskState::Ready),
            group: KernelCell::new(Some(GroupId::allocate())),
            group_live: KernelCell::new(false),
            members: KernelCell::new(vec![VICTIM]),
            terminated: KernelCell::new(Vec::new()),
        }))
    }

    fn lifecycle(f: &'static Fake) -> TaskLifecycle {
        TaskLifecycle::new(LifecyclePorts {
            records: f,
            completions: f,
            discarder: f,
            io: f,
            groups: f,
            scheduler: f,
        })
    }

    fn events(f: &Fake) -> Vec<Event> {
        f.events.borrow_mut().drain(..).collect()
    }

    impl ForReadingTaskRecords for Fake {
        fn state(&self, _task: TaskHandle) -> TaskState {
            *self.owner_state.borrow()
        }
        fn group(&self, _task: TaskHandle) -> Option<GroupId> {
            *self.group.borrow()
        }
        fn completion_future(&self, task: TaskHandle) -> Option<FutureHandle> {
            self.completions
                .borrow()
                .iter()
                .find(|(owner, _)| *owner == task)
                .map(|(_, completion)| *completion)
                .or(*self.completion.borrow())
        }
        fn group_has_live_members(&self, _group: GroupId) -> bool {
            if self.members.borrow().len() > 1 {
                return self
                    .members
                    .borrow()
                    .iter()
                    .any(|task| !self.terminated.borrow().contains(task));
            }
            *self.group_live.borrow()
        }
        fn group_members(&self, _group: GroupId) -> Vec<TaskHandle> {
            self.members.borrow().clone()
        }
        fn mark_terminated(&self, task: TaskHandle) {
            self.events.borrow_mut().push(Event::MarkTerminated(task));
            self.terminated.borrow_mut().push(task);
        }
    }

    impl ForSettlingCompletions for Fake {
        fn owner_of(&self, _completion: FutureHandle) -> Option<TaskHandle> {
            *self.owner.borrow()
        }
        fn settle(&self, completion: FutureHandle, status: i32) {
            self.events.borrow_mut().push(Event::Settle(completion, status));
        }
    }

    impl ForDiscardingTaskResources for Fake {
        fn discard(&self, task: TaskHandle, _spare_completion: Option<FutureHandle>) {
            self.events.borrow_mut().push(Event::Discard(task));
        }
    }

    impl ForRevokingIoGrants for Fake {
        fn revoke(&self, task: TaskHandle) {
            self.events.borrow_mut().push(Event::Revoke(task));
        }
    }

    impl ForReleasingGroupResources for Fake {
        fn release(&self, group: GroupId) {
            self.events.borrow_mut().push(Event::ReleaseGroup(group));
        }
    }

    impl ForRetiringTasks for Fake {
        fn retire(&self, task: TaskHandle) {
            self.events.borrow_mut().push(Event::Retire(task));
        }
    }

    #[test]
    fn terminate_runs_the_six_teardown_steps_in_order() {
        let f = fake();
        let group = f.group.borrow().unwrap();
        lifecycle(f).terminate(VICTIM, system::exit::clean_status(3).unwrap());
        assert_eq!(
            events(f),
            vec![
                Event::Settle(COMPLETION, system::exit::clean_status(3).unwrap()),
                Event::MarkTerminated(VICTIM),
                Event::Discard(VICTIM),
                Event::Revoke(VICTIM),
                Event::ReleaseGroup(group),
            ]
        );
    }

    #[test]
    fn terminate_keeps_the_group_while_another_member_lives() {
        let f = fake();
        *f.group_live.borrow_mut() = true;
        lifecycle(f).terminate(VICTIM, system::exit::clean_status(0).unwrap());
        assert_eq!(
            events(f),
            vec![
                Event::Settle(COMPLETION, system::exit::clean_status(0).unwrap()),
                Event::MarkTerminated(VICTIM),
                Event::Discard(VICTIM),
                Event::Revoke(VICTIM),
            ]
        );
    }

    #[test]
    fn terminate_without_a_completion_future_skips_the_settle() {
        let f = fake();
        *f.completion.borrow_mut() = None;
        let group = f.group.borrow().unwrap();
        lifecycle(f).terminate(VICTIM, system::exit::clean_status(0).unwrap());
        assert_eq!(
            events(f),
            vec![
                Event::MarkTerminated(VICTIM),
                Event::Discard(VICTIM),
                Event::Revoke(VICTIM),
                Event::ReleaseGroup(group),
            ]
        );
    }

    #[test]
    fn terminate_without_a_group_skips_the_release() {
        let f = fake();
        *f.group.borrow_mut() = None;
        lifecycle(f).terminate(VICTIM, system::exit::clean_status(0).unwrap());
        assert_eq!(
            events(f),
            vec![
                Event::Settle(COMPLETION, system::exit::clean_status(0).unwrap()),
                Event::MarkTerminated(VICTIM),
                Event::Discard(VICTIM),
                Event::Revoke(VICTIM),
            ]
        );
    }

    #[test]
    fn fault_group_teardown_retires_siblings_before_the_current_task() {
        let f = fake();
        *f.members.borrow_mut() = vec![VICTIM, OTHER];
        *f.completions.borrow_mut() = vec![(VICTIM, COMPLETION), (OTHER, SIBLING_COMPLETION)];
        let group = f.group.borrow().unwrap();
        lifecycle(f).terminate_group(VICTIM, system::exit::faulted_status());
        assert_eq!(
            events(f),
            vec![
                Event::Settle(SIBLING_COMPLETION, system::exit::faulted_status()),
                Event::MarkTerminated(OTHER),
                Event::Discard(OTHER),
                Event::Revoke(OTHER),
                Event::Retire(OTHER),
                Event::Settle(COMPLETION, system::exit::faulted_status()),
                Event::MarkTerminated(VICTIM),
                Event::Discard(VICTIM),
                Event::Revoke(VICTIM),
                Event::ReleaseGroup(group),
            ]
        );
    }

    #[test]
    fn kill_refuses_a_completion_that_names_no_task() {
        let f = fake();
        *f.owner.borrow_mut() = None;
        assert_eq!(
            lifecycle(f).kill(COMPLETION, Some(OTHER)),
            Err(KillError::TargetTerminated)
        );
        assert!(events(f).is_empty());
    }

    #[test]
    fn kill_refuses_the_task_that_issues_it() {
        let f = fake();
        assert_eq!(
            lifecycle(f).kill(COMPLETION, Some(VICTIM)),
            Err(KillError::TargetRunning)
        );
        assert!(events(f).is_empty());
    }

    #[test]
    fn kill_refuses_a_terminated_owner() {
        let f = fake();
        *f.owner_state.borrow_mut() = TaskState::Terminated;
        assert_eq!(
            lifecycle(f).kill(COMPLETION, Some(OTHER)),
            Err(KillError::TargetTerminated)
        );
        assert!(events(f).is_empty());
    }

    #[test]
    fn kill_refuses_a_running_owner() {
        let f = fake();
        *f.owner_state.borrow_mut() = TaskState::Running;
        assert_eq!(
            lifecycle(f).kill(COMPLETION, Some(OTHER)),
            Err(KillError::TargetRunning)
        );
        assert!(events(f).is_empty());
    }

    #[test]
    fn kill_of_a_ready_task_teardowns_then_retires() {
        let f = fake();
        let group = f.group.borrow().unwrap();
        assert_eq!(lifecycle(f).kill(COMPLETION, Some(OTHER)), Ok(()));
        assert_eq!(
            events(f),
            vec![
                Event::Settle(COMPLETION, system::exit::interrupted_status()),
                Event::MarkTerminated(VICTIM),
                Event::Discard(VICTIM),
                Event::Revoke(VICTIM),
                Event::ReleaseGroup(group),
                Event::Retire(VICTIM),
            ]
        );
    }
}
