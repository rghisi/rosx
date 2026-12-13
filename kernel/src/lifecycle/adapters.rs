use super::{LifecyclePorts, TaskLifecycle};
use crate::future::FutureRegistry;
use crate::handle::FutureHandle;
use crate::ipc::ipc_manager::IpcManager;
use crate::kernel_cell::KernelCell;
use crate::kernel_services::services;
use crate::platform::platform::Platform;
use crate::ports::driven::{
    ForDiscardingTaskResources, ForGroupMemory, ForReadingTaskRecords, ForReleasingGroupResources,
    ForRetiringTasks, ForRevokingPortGrants, ForSettlingCompletions,
};
use crate::scheduler::{ActiveScheduler, TimerManager, active_scheduler};
use crate::task::{GroupId, TaskHandle, TaskState};
use crate::task_manager::TaskManager;
use alloc::boxed::Box;

struct TaskRecords {
    task_manager: &'static KernelCell<TaskManager>,
}

impl ForReadingTaskRecords for TaskRecords {
    fn state(&self, task: TaskHandle) -> TaskState {
        self.task_manager.borrow().get_state(task)
    }
    fn group(&self, task: TaskHandle) -> Option<GroupId> {
        self.task_manager.borrow().get_group(task)
    }
    fn completion_future(&self, task: TaskHandle) -> Option<FutureHandle> {
        self.task_manager.borrow().get_completion_future(task)
    }
    fn group_has_live_members(&self, group: GroupId) -> bool {
        self.task_manager.borrow().group_has_live_members(group)
    }
    fn mark_terminated(&self, task: TaskHandle) {
        self.task_manager.borrow_mut().set_state(task, TaskState::Terminated)
    }
}

struct CompletionSettler {
    future_registry: &'static KernelCell<FutureRegistry>,
}

impl ForSettlingCompletions for CompletionSettler {
    fn owner_of(&self, completion: FutureHandle) -> Option<TaskHandle> {
        self.future_registry.borrow_mut().completion_owner(completion)
    }
    fn settle(&self, completion: FutureHandle, status: i32) {
        self.future_registry.borrow_mut().notify_with_status(completion, status);
    }
}

struct TaskResourceDiscarder {
    future_registry: &'static KernelCell<FutureRegistry>,
    ipc_manager: &'static KernelCell<IpcManager>,
    timer_manager: &'static KernelCell<TimerManager>,
}

impl ForDiscardingTaskResources for TaskResourceDiscarder {
    fn discard(&self, task: TaskHandle, spare_completion: Option<FutureHandle>) {
        self.future_registry.borrow_mut().discard_waiter(task);
        self.ipc_manager.borrow_mut().close_connections_of(task);
        let orphaned = self
            .future_registry
            .borrow_mut()
            .discard_owned(task, spare_completion);
        if !orphaned.is_empty() {
            self.ipc_manager.borrow_mut().discard_parked_futures(&orphaned);
            self.timer_manager.borrow_mut().discard_futures(&orphaned);
        }
    }
}

struct GroupReleaser {
    future_registry: &'static KernelCell<FutureRegistry>,
    blocks: &'static dyn ForGroupMemory,
}

/// Last-member group sweep: the dying group forfeits its unreaped futures,
/// then every allocator block stamped with the group is freed. The unsafe is
/// sound only once the group has no live member, and frees each block
/// exactly once. Rationale: docs/rationale/group-stamped-program-memory.md
impl ForReleasingGroupResources for GroupReleaser {
    fn release(&self, group: GroupId) {
        self.future_registry.borrow_mut().reclaim_group(group);
        unsafe { self.blocks.sweep_group(group) };
    }
}

struct SchedulerRetirer<P: Platform + 'static> {
    scheduler: &'static KernelCell<ActiveScheduler<P>>,
}

impl<P: Platform + 'static> ForRetiringTasks for SchedulerRetirer<P> {
    fn retire(&self, task: TaskHandle) {
        self.scheduler.borrow_mut().handle_termination(task);
    }
}

impl TaskLifecycle {
    pub(crate) fn production<P: Platform + 'static>(ports: &'static dyn ForRevokingPortGrants) -> Self {
        let s = services();
        TaskLifecycle::new(LifecyclePorts {
            records: Box::leak(Box::new(TaskRecords {
                task_manager: s.task_manager,
            })) as &'static dyn ForReadingTaskRecords,
            completions: Box::leak(Box::new(CompletionSettler {
                future_registry: s.future_registry,
            })) as &'static dyn ForSettlingCompletions,
            discarder: Box::leak(Box::new(TaskResourceDiscarder {
                future_registry: s.future_registry,
                ipc_manager: s.ipc_manager,
                timer_manager: s.timer_manager,
            })) as &'static dyn ForDiscardingTaskResources,
            ports,
            groups: Box::leak(Box::new(GroupReleaser {
                future_registry: s.future_registry,
                blocks: s.memory_manager,
            })) as &'static dyn ForReleasingGroupResources,
            scheduler: Box::leak(Box::new(SchedulerRetirer {
                scheduler: active_scheduler::<P>(),
            })) as &'static dyn ForRetiringTasks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::future::{FutureOwner, TimeFuture};
    use crate::kernel::tests::{add_created_task, completion_status, install_kill_stage, spawn_paired, uninstall_stub_kernel};
    use crate::platform::dyn_platform::DynPlatform;

    #[test]
    fn the_discard_clears_connections_futures_and_timer_entries_alike() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("DISCARD-BODY")
            .expect("bind the discard-body service");
        let (victim, completion) = spawn_paired("[T] discard-body");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("DISCARD-BODY", victim)
            .expect("victim connects");
        let parked = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, victim)
            .unwrap();
        let sleeper = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(victim)), FutureOwner::Kernel)
            .expect("register the victim's sleep future");
        services()
            .timer_manager
            .borrow_mut()
            .add_sleep(0, 10_000, sleeper);
        let server = add_created_task("[T] discard-body-server");

        services()
            .task_manager
            .borrow_mut()
            .set_state(victim, crate::task::TaskState::Terminated);
        let discarder = TaskResourceDiscarder {
            future_registry: services().future_registry,
            ipc_manager: services().ipc_manager,
            timer_manager: services().timer_manager,
        };
        discarder.discard(victim, Some(completion));

        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
        assert_eq!(services().future_registry.borrow_mut().get(sleeper), None);
        assert_eq!(completion_status(completion), system::exit::clean_status(0).unwrap());
        assert_eq!(
            services().ipc_manager.borrow_mut().send_message(
                server,
                &system::ipc::Message::new(
                    connection.pack() as u32,
                    &[0u8; system::ipc::MESSAGE_PAYLOAD_BYTES]
                )
            ),
            Err(crate::ipc::errors::IpcSendError::ConnectionNotFound)
        );
        assert!(!services()
            .timer_manager
            .borrow_mut()
            .pop_expired(20_000)
            .is_some_and(|expired| expired.contains(&sleeper)));
        uninstall_stub_kernel();
    }

    #[test]
    fn the_group_release_sweeps_the_groups_blocks_through_the_port() {
        crate::kernel_services::init::<DynPlatform>();
        let blocks = Box::leak(Box::new(crate::memory::test_blocks::CountingBlocks::new()));
        let group = GroupId::allocate();
        let layout = core::alloc::Layout::from_size_align(128, 8).unwrap();
        let _program_like = blocks.allocate(layout, crate::memory::free_list_allocator::BlockOwner::Group(group.value()));
        let _stack_like = blocks.allocate(layout, crate::memory::free_list_allocator::BlockOwner::Stack(group.value()));
        let releaser = GroupReleaser {
            future_registry: services().future_registry,
            blocks,
        };

        releaser.release(group);

        assert_eq!(
            blocks.bytes_for(crate::memory::free_list_allocator::BlockOwner::Group(group.value())),
            0,
            "the sweep frees the group's heap blocks"
        );
        assert_eq!(
            blocks.bytes_for(crate::memory::free_list_allocator::BlockOwner::Stack(group.value())),
            128,
            "the sweep spares the stack block, which its owner's Drop frees"
        );
    }
}
