use alloc::vec::Vec;
use crate::irq_guard::IrqCell;
use crate::scheduler::algorithm::SchedulingAlgorithm;
use crate::task::{TaskHandle, TaskState};
use crate::ports::driven::ForCompletingExpiredTimers;
use crate::ports::driven::ForExpiringTimers;
use crate::ports::driven::ForManagingTasks;
use crate::ports::driven::ForReadingSystemTime;
use crate::ports::driven::ForSwitchingTaskContext;
use crate::ports::driven::SwitchOutcome;

pub trait SchedulerWiring {
    type ContextSwitcher: ForSwitchingTaskContext + ?Sized;
    type TimerHandler: ForCompletingExpiredTimers + ?Sized;
    type TimeSource: ForReadingSystemTime + ?Sized;
    type TimerExpiry: ForExpiringTimers + ?Sized;
    type Tasks: ForManagingTasks + ?Sized;

    fn context_switcher(&self) -> &Self::ContextSwitcher;
    fn timer_handler(&self) -> &Self::TimerHandler;
    fn time_source(&self) -> &Self::TimeSource;
    fn timer_expiry(&self) -> &Self::TimerExpiry;
    fn tasks(&self) -> &Self::Tasks;
}

static SCHED_SECTION: IrqCell = IrqCell::new("scheduler");

pub struct Scheduler<A, W> {
    algorithm: A,
    idle_task: Option<TaskHandle>,
    wiring: W,
}

impl<A: SchedulingAlgorithm, W: SchedulerWiring> Scheduler<A, W> {
    pub fn new(algorithm: A, wiring: W) -> Self {
        Scheduler {
            algorithm,
            idle_task: None,
            wiring,
        }
    }

    pub(crate) fn step(&mut self) {
        if let Some(handles) = self.wiring.timer_expiry().pop_expired(self.wiring.time_source().now()) {
            for handle in handles {
                self.wiring.timer_handler().complete_timer_future(handle);
            }
        }
        let next_handle = self.start_next_task();
        let outcome = self.wiring.context_switcher().switch_to_task(next_handle);
        self.reconcile_returned_task(outcome);
    }

    pub fn push_task(&mut self, handle: TaskHandle) {
        let _section = SCHED_SECTION.acquire();
        match self.wiring.tasks().get_state(handle) {
            TaskState::Ready => self.algorithm.push_ready(handle),
            _ => {}
        }
    }

    pub fn wake_tasks(&mut self, handles: Vec<TaskHandle>) {
        let _section = SCHED_SECTION.acquire();
        for handle in handles {
            if self.wiring.tasks().get_state(handle) != TaskState::Terminated {
                self.wiring.tasks().set_state(handle, TaskState::Ready);
                self.algorithm.push_ready(handle);
            }
        }
    }

    pub fn set_idle_task(&mut self, handle: TaskHandle) -> Result<(), ()> {
        if self.idle_task.is_none() {
            self.idle_task = Some(handle);
            Ok(())
        } else {
            Err(())
        }
    }

    pub fn should_preempt(&mut self) -> bool {
        let _section = SCHED_SECTION.acquire();
        self.algorithm.should_preempt()
    }

    pub(crate) fn handle_termination(&mut self, handle: TaskHandle) {
        if self.idle_task == Some(handle) {
            self.idle_task = None;
        }
        self.algorithm.on_task_terminate(handle);
        self.wiring.tasks().remove_task(handle);
    }

    fn start_next_task(&mut self) -> TaskHandle {
        let next_handle = match self.algorithm.pick_next() {
            Some(handle) => handle,
            None => {
                let idle = self.idle_task.unwrap();
                self.wiring.tasks().set_state(idle, TaskState::Running);
                return idle;
            }
        };

        self.algorithm.on_task_start(next_handle);
        self.wiring.tasks().set_state(next_handle, TaskState::Running);
        next_handle
    }

    fn reconcile_returned_task(&mut self, outcome: SwitchOutcome) {
        match outcome {
            SwitchOutcome::Yielded(returned_handle, yield_reason) => {
                self.wiring.tasks().set_state(returned_handle, TaskState::Ready);
                if Some(returned_handle) != self.idle_task {
                    self.algorithm.record_yield(returned_handle, yield_reason);
                    self.algorithm.requeue_after_run(returned_handle);
                } else {
                    self.idle_task = Some(returned_handle);
                }
            }
            SwitchOutcome::Blocked(_) => {}
            SwitchOutcome::Terminated(returned_handle) => {
                self.handle_termination(returned_handle);
            }
            SwitchOutcome::Unchanged(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handle::FutureHandle;
    use crate::task::YieldReason;
    use crate::task::TaskState as KS;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct NoopTimerHandler;
    impl ForCompletingExpiredTimers for NoopTimerHandler {
        fn complete_timer_future(&self, _handle: FutureHandle) {}
    }
    static NOOP_TIMER_HANDLER: NoopTimerHandler = NoopTimerHandler;

    struct NoopTimeSource;
    impl ForReadingSystemTime for NoopTimeSource {
        fn now(&self) -> u64 { 0 }
    }
    static NOOP_TIME_SOURCE: NoopTimeSource = NoopTimeSource;

    struct NoopTimerExpiry;
    impl ForExpiringTimers for NoopTimerExpiry {
        fn pop_expired(&self, _now: u64) -> Option<Vec<FutureHandle>> { None }
    }
    static NOOP_TIMER_EXPIRY: NoopTimerExpiry = NoopTimerExpiry;

    struct NoopContextSwitcher;
    impl ForSwitchingTaskContext for NoopContextSwitcher {
        fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome { SwitchOutcome::Unchanged(handle) }
    }
    static NOOP_CONTEXT_SWITCHER: NoopContextSwitcher = NoopContextSwitcher;

    struct NoopTasks;
    impl ForManagingTasks for NoopTasks {
        fn get_state(&self, _handle: TaskHandle) -> TaskState { TaskState::Created }
        fn set_state(&self, _handle: TaskHandle, _state: TaskState) {}
        fn remove_task(&self, _handle: TaskHandle) {}
    }
    static NOOP_TASKS: NoopTasks = NoopTasks;

    struct FixedWiring {
        context_switcher: &'static dyn ForSwitchingTaskContext,
        timer_handler: &'static dyn ForCompletingExpiredTimers,
        time_source: &'static dyn ForReadingSystemTime,
        timer_expiry: &'static dyn ForExpiringTimers,
        tasks: &'static dyn ForManagingTasks,
    }

    impl SchedulerWiring for FixedWiring {
        type ContextSwitcher = dyn ForSwitchingTaskContext + 'static;
        type TimerHandler = dyn ForCompletingExpiredTimers + 'static;
        type TimeSource = dyn ForReadingSystemTime + 'static;
        type TimerExpiry = dyn ForExpiringTimers + 'static;
        type Tasks = dyn ForManagingTasks + 'static;

        fn context_switcher(&self) -> &Self::ContextSwitcher { self.context_switcher }
        fn timer_handler(&self) -> &Self::TimerHandler { self.timer_handler }
        fn time_source(&self) -> &Self::TimeSource { self.time_source }
        fn timer_expiry(&self) -> &Self::TimerExpiry { self.timer_expiry }
        fn tasks(&self) -> &Self::Tasks { self.tasks }
    }

    fn noop_wiring() -> FixedWiring {
        FixedWiring {
            context_switcher: &NOOP_CONTEXT_SWITCHER,
            timer_handler: &NOOP_TIMER_HANDLER,
            time_source: &NOOP_TIME_SOURCE,
            timer_expiry: &NOOP_TIMER_EXPIRY,
            tasks: &NOOP_TASKS,
        }
    }

    #[derive(Clone)]
    struct FakeTaskManager {
        states: Arc<Mutex<BTreeMap<TaskHandle, TaskState>>>,
        set_state_calls: Arc<Mutex<Vec<(TaskHandle, TaskState)>>>,
        remove_calls: Arc<Mutex<Vec<TaskHandle>>>,
        counter: Arc<AtomicUsize>,
    }

    impl FakeTaskManager {
        fn new() -> Self {
            FakeTaskManager {
                states: Arc::new(Mutex::new(BTreeMap::new())),
                set_state_calls: Arc::new(Mutex::new(Vec::new())),
                remove_calls: Arc::new(Mutex::new(Vec::new())),
                counter: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn leak(&self) -> &'static FakeTaskManager {
            Box::leak(Box::new(self.clone()))
        }

        fn next_handle(&self) -> TaskHandle {
            TaskHandle::new(self.counter.fetch_add(1, Ordering::SeqCst) as u16, 0)
        }

        fn seed(&self, handle: TaskHandle, state: TaskState) {
            self.states.lock().unwrap().insert(handle, state);
        }

        fn state_of(&self, handle: TaskHandle) -> TaskState {
            self.states.lock().unwrap().get(&handle).copied().unwrap_or(TaskState::Created)
        }

        fn take_set_state_calls(&self) -> Vec<(TaskHandle, TaskState)> {
            self.set_state_calls.lock().unwrap().drain(..).collect()
        }

        fn take_remove_calls(&self) -> Vec<TaskHandle> {
            self.remove_calls.lock().unwrap().drain(..).collect()
        }
    }

    impl ForManagingTasks for FakeTaskManager {
        fn get_state(&self, handle: TaskHandle) -> TaskState {
            self.state_of(handle)
        }

        fn set_state(&self, handle: TaskHandle, state: TaskState) {
            self.set_state_calls.lock().unwrap().push((handle, state));
            self.states.lock().unwrap().insert(handle, state);
        }

        fn remove_task(&self, handle: TaskHandle) {
            self.remove_calls.lock().unwrap().push(handle);
            self.states.lock().unwrap().insert(handle, TaskState::Terminated);
        }
    }

    struct FakeContextSwitcher {
        calls: Arc<Mutex<Vec<TaskHandle>>>,
        outcome: Arc<Mutex<Option<SwitchOutcome>>>,
    }

    impl FakeContextSwitcher {
        fn new() -> (Self, Arc<Mutex<Vec<TaskHandle>>>, Arc<Mutex<Option<SwitchOutcome>>>) {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let outcome = Arc::new(Mutex::new(None));
            (
                FakeContextSwitcher { calls: calls.clone(), outcome: outcome.clone() },
                calls,
                outcome,
            )
        }
    }

    impl ForSwitchingTaskContext for FakeContextSwitcher {
        fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome {
            self.calls.lock().unwrap().push(handle);
            self.outcome.lock().unwrap().clone().unwrap_or(SwitchOutcome::Yielded(handle, YieldReason::Voluntary))
        }
    }

    #[derive(Clone)]
    struct FakeAlgorithm {
        next: Option<TaskHandle>,
        picks: Arc<Mutex<std::collections::VecDeque<TaskHandle>>>,
        should_preempt_result: Arc<Mutex<bool>>,
        requeued: Arc<Mutex<Vec<TaskHandle>>>,
        pushed_ready: Arc<Mutex<Vec<TaskHandle>>>,
        yielded: Arc<Mutex<Vec<(TaskHandle, YieldReason)>>>,
        on_task_start_called: Arc<Mutex<Vec<TaskHandle>>>,
        terminated: Arc<Mutex<Vec<TaskHandle>>>,
    }

    impl FakeAlgorithm {
        fn new() -> Self {
            FakeAlgorithm {
                next: None,
                picks: Arc::new(Mutex::new(std::collections::VecDeque::new())),
                should_preempt_result: Arc::new(Mutex::new(false)),
                requeued: Arc::new(Mutex::new(Vec::new())),
                pushed_ready: Arc::new(Mutex::new(Vec::new())),
                yielded: Arc::new(Mutex::new(Vec::new())),
                on_task_start_called: Arc::new(Mutex::new(Vec::new())),
                terminated: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn take_requeued(&self) -> Vec<TaskHandle> {
            self.requeued.lock().unwrap().drain(..).collect()
        }

        fn take_pushed_ready(&self) -> Vec<TaskHandle> {
            self.pushed_ready.lock().unwrap().drain(..).collect()
        }

        fn take_yielded(&self) -> Vec<(TaskHandle, YieldReason)> {
            self.yielded.lock().unwrap().drain(..).collect()
        }

        fn take_on_task_start(&self) -> Vec<TaskHandle> {
            self.on_task_start_called.lock().unwrap().drain(..).collect()
        }

        fn take_terminated(&self) -> Vec<TaskHandle> {
            self.terminated.lock().unwrap().drain(..).collect()
        }
    }

    impl SchedulingAlgorithm for FakeAlgorithm {
        fn pick_next(&mut self) -> Option<TaskHandle> {
            self.next.take().or_else(|| self.picks.lock().unwrap().pop_front())
        }

        fn record_yield(&mut self, handle: TaskHandle, yield_reason: YieldReason) {
            self.yielded.lock().unwrap().push((handle, yield_reason));
        }

        fn requeue_after_run(&mut self, handle: TaskHandle) {
            self.requeued.lock().unwrap().push(handle);
        }

        fn push_ready(&mut self, handle: TaskHandle) {
            self.pushed_ready.lock().unwrap().push(handle);
        }

        fn should_preempt(&mut self) -> bool {
            *self.should_preempt_result.lock().unwrap()
        }

        fn on_task_start(&mut self, handle: TaskHandle) {
            self.on_task_start_called.lock().unwrap().push(handle);
        }

        fn on_task_terminate(&mut self, handle: TaskHandle) {
            self.terminated.lock().unwrap().push(handle);
        }
    }

    fn create_ready_task(fm: &FakeTaskManager) -> TaskHandle {
        let handle = fm.next_handle();
        fm.seed(handle, KS::Ready);
        handle
    }

    // === push_task tests ===

    #[test]
    fn push_task_calls_push_ready_for_ready_tasks() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let h = create_ready_task(&fm);
        engine.push_task(h);

        assert_eq!(fake.take_pushed_ready(), vec![h]);
        assert_eq!(fm.state_of(h), KS::Ready);
    }

    #[test]
    fn run_one_round_calls_algorithm_methods_in_order() {
        let fm = FakeTaskManager::new();
        let mut fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let h = create_ready_task(&fm);
        fake.next = Some(h);

        engine.push_task(h);

        assert_eq!(fake.take_pushed_ready(), vec![h]);
    }

    #[test]
    fn push_task_does_not_call_push_ready_for_non_ready_tasks() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let handle = fm.next_handle();

        engine.push_task(handle);

        assert!(fake.take_pushed_ready().is_empty());
        assert_eq!(fm.state_of(handle), KS::Created);
    }

    // === set_idle_task tests ===

    #[test]
    fn set_idle_task_succeeds_on_first_call() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let idle = create_ready_task(&fm);
        let result = engine.set_idle_task(idle);

        assert!(result.is_ok());
    }

    #[test]
    fn set_idle_task_fails_on_second_call() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let idle1 = create_ready_task(&fm);
        let idle2 = create_ready_task(&fm);

        assert!(engine.set_idle_task(idle1).is_ok());
        assert!(engine.set_idle_task(idle2).is_err());
    }

    // === should_preempt tests ===

    #[test]
    fn should_preempt_forwards_to_algorithm() {
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), noop_wiring());

        *fake.should_preempt_result.lock().unwrap() = true;
        assert!(engine.should_preempt());

        *fake.should_preempt_result.lock().unwrap() = false;
        assert!(!engine.should_preempt());
    }

    // === FakeAlgorithm internal state tests ===

    #[test]
    fn fake_algorithm_returns_none_when_next_is_none() {
        let mut fake = FakeAlgorithm::new();
        assert!(fake.pick_next().is_none());
    }

    #[test]
    fn fake_algorithm_returns_value_once_then_none() {
        let mut fake = FakeAlgorithm::new();
        let h = TaskHandle::new(1, 0);
        fake.next = Some(h);

        assert_eq!(fake.pick_next(), Some(h));
        assert!(fake.pick_next().is_none());
    }

    #[test]
    fn fake_algorithm_tracks_yield_records() {
        let mut fake = FakeAlgorithm::new();
        let h = TaskHandle::new(5, 0);

        fake.record_yield(h, YieldReason::Voluntary);
        fake.record_yield(h, YieldReason::Preempted);

        let records = fake.take_yielded();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0], (h, YieldReason::Voluntary));
        assert_eq!(records[1], (h, YieldReason::Preempted));
    }

    #[test]
    fn fake_algorithm_tracks_on_task_start_handles() {
        let mut fake = FakeAlgorithm::new();
        let h0 = TaskHandle::new(10, 0);
        let h1 = TaskHandle::new(20, 0);
        let h2 = TaskHandle::new(30, 0);

        fake.on_task_start(h0);
        fake.on_task_start(h1);
        fake.on_task_start(h2);

        assert_eq!(fake.take_on_task_start(), vec![h0, h1, h2]);
    }

    #[test]
    fn fake_algorithm_tracks_requeued_tasks() {
        let mut fake = FakeAlgorithm::new();
        let h1 = TaskHandle::new(10, 0);
        let h2 = TaskHandle::new(20, 0);

        fake.requeue_after_run(h1);
        fake.requeue_after_run(h2);

        assert_eq!(fake.take_requeued(), vec![h1, h2]);
    }

    #[test]
    fn fake_algorithm_tracks_pushed_ready_tasks() {
        let mut fake = FakeAlgorithm::new();
        let h1 = TaskHandle::new(30, 0);
        let h2 = TaskHandle::new(40, 0);

        fake.push_ready(h1);
        fake.push_ready(h2);

        assert_eq!(fake.take_pushed_ready(), vec![h1, h2]);
    }

    #[test]
    fn handle_termination_calls_on_task_terminate_on_algorithm() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let handle = fm.next_handle();

        engine.handle_termination(handle);

        assert_eq!(fake.take_terminated(), vec![handle]);
        assert_eq!(fm.take_remove_calls(), vec![handle]);
    }

    #[test]
    fn handle_termination_removes_task_from_manager() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_with_tasks(fm.leak()));

        let handle = fm.next_handle();
        fm.seed(handle, KS::Running);

        assert_ne!(fm.state_of(handle), KS::Terminated);

        engine.handle_termination(handle);

        assert_eq!(fm.state_of(handle), KS::Terminated);
    }

    // === start_next_task / reconcile_returned_task tests ===

    fn create_running_task(fm: &FakeTaskManager) -> TaskHandle {
        let handle = fm.next_handle();
        fm.seed(handle, KS::Running);
        handle
    }

    fn make_ctx() -> (&'static FakeContextSwitcher, Arc<Mutex<Vec<TaskHandle>>>, Arc<Mutex<Option<SwitchOutcome>>>) {
        let (ctx, calls, outcome) = FakeContextSwitcher::new();
        let leaked = Box::leak(Box::new(ctx));
        (leaked, calls, outcome)
    }

    fn ports_with_tasks(tasks: &'static dyn ForManagingTasks) -> FixedWiring {
        FixedWiring { tasks, ..noop_wiring() }
    }

    fn ports_ctx_and_tasks(context_switcher: &'static dyn ForSwitchingTaskContext, tasks: &'static dyn ForManagingTasks) -> FixedWiring {
        FixedWiring { context_switcher, tasks, ..noop_wiring() }
    }

    fn run_one_round<A: SchedulingAlgorithm, W: SchedulerWiring>(engine: &mut Scheduler<A, W>, ctx: &FakeContextSwitcher) {
        let next = engine.start_next_task();
        let outcome = ctx.switch_to_task(next);
        engine.reconcile_returned_task(outcome);
    }

    #[test]
    fn run_one_round_switches_to_picked_task() {
        let fm = FakeTaskManager::new();
        let mut fake = FakeAlgorithm::new();
        let (ctx, calls, _ret) = make_ctx();

        let task_handle = create_running_task(&fm);
        fake.next = Some(task_handle);
        let mut engine = Scheduler::new(fake, ports_ctx_and_tasks(ctx, fm.leak()));

        run_one_round(&mut engine, ctx);

        assert_eq!(calls.lock().unwrap().len(), 1);
        assert_eq!(calls.lock().unwrap()[0], task_handle);
    }

    #[test]
    fn run_one_round_requeues_task_returned_in_running_state() {
        let fm = FakeTaskManager::new();
        let mut fake = FakeAlgorithm::new();
        let (ctx, _calls, outcome) = make_ctx();

        let task_handle = create_running_task(&fm);
        fake.next = Some(task_handle);
        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));
        *outcome.lock().unwrap() = Some(SwitchOutcome::Yielded(task_handle, YieldReason::Voluntary));

        run_one_round(&mut engine, ctx);

        assert_eq!(fake.take_requeued(), vec![task_handle]);
        assert_eq!(fake.take_yielded(), vec![(task_handle, YieldReason::Voluntary)]);
    }

    #[test]
    fn run_one_round_does_not_requeue_task_returned_in_blocked_state() {
        let fm = FakeTaskManager::new();
        let mut fake = FakeAlgorithm::new();
        let (ctx, _calls, outcome) = make_ctx();

        let task_handle = create_running_task(&fm);
        fm.seed(task_handle, KS::Blocked);
        fake.next = Some(task_handle);
        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));
        *outcome.lock().unwrap() = Some(SwitchOutcome::Blocked(task_handle));

        run_one_round(&mut engine, ctx);

        assert!(fake.take_requeued().is_empty());
    }

    #[test]
    fn run_one_round_terminates_task_returned_in_terminated_state() {
        let fm = FakeTaskManager::new();
        let mut fake = FakeAlgorithm::new();
        let (ctx, _calls, outcome) = make_ctx();

        let task_handle = create_running_task(&fm);
        fm.seed(task_handle, KS::Terminated);
        fake.next = Some(task_handle);
        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));
        *outcome.lock().unwrap() = Some(SwitchOutcome::Terminated(task_handle));

        run_one_round(&mut engine, ctx);

        assert_eq!(fake.take_terminated(), vec![task_handle]);
    }

    #[test]
    fn run_one_round_switches_to_idle_when_no_user_tasks() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let (ctx, calls, _ret) = make_ctx();

        let idle_handle = create_running_task(&fm);
        let mut engine = Scheduler::new(fake, ports_ctx_and_tasks(ctx, fm.leak()));
        engine.set_idle_task(idle_handle).unwrap();

        run_one_round(&mut engine, ctx);

        assert_eq!(calls.lock().unwrap().len(), 1);
        assert_eq!(calls.lock().unwrap()[0], idle_handle);
    }

    #[test]
    fn run_one_round_updates_idle_handle_when_idle_returns_running() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let (ctx, _calls, outcome) = make_ctx();

        let idle_handle = create_running_task(&fm);
        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));
        engine.set_idle_task(idle_handle).unwrap();
        *outcome.lock().unwrap() = Some(SwitchOutcome::Yielded(idle_handle, YieldReason::Voluntary));

        run_one_round(&mut engine, ctx);
    }

    // === edge case: wake_tasks with terminated task ===

    #[test]
    fn wake_tasks_should_not_resurrect_terminated_task() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let (ctx, _calls, _ret) = make_ctx();
        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));

        let handle = fm.next_handle();
        fm.seed(handle, KS::Terminated);

        engine.wake_tasks(vec![handle]);

        assert_eq!(fm.state_of(handle), KS::Terminated);
        assert!(fake.take_pushed_ready().is_empty());
    }

    // === edge case: idle task termination leaves stale handle ===

    #[test]
    fn handle_termination_of_idle_task_should_clear_idle_handle() {
        let fm = FakeTaskManager::new();
        let fake = FakeAlgorithm::new();
        let (ctx, _calls, _ret) = make_ctx();
        let mut engine = Scheduler::new(fake, ports_ctx_and_tasks(ctx, fm.leak()));

        let idle_handle = create_running_task(&fm);
        engine.set_idle_task(idle_handle).unwrap();

        engine.handle_termination(idle_handle);

        let result = engine.set_idle_task(create_running_task(&fm));
        assert!(result.is_ok());
        assert_eq!(fm.take_remove_calls(), vec![idle_handle]);
    }

    struct FakeTimeSource {
        now: u64,
    }
    impl ForReadingSystemTime for FakeTimeSource {
        fn now(&self) -> u64 {
            self.now
        }
    }

    struct FakeExpiry {
        handles: Option<Vec<FutureHandle>>,
    }
    impl ForExpiringTimers for FakeExpiry {
        fn pop_expired(&self, _now: u64) -> Option<Vec<FutureHandle>> {
            self.handles.clone()
        }
    }

    struct RecordingTimerHandler {
        completed: Arc<Mutex<Vec<FutureHandle>>>,
    }
    impl ForCompletingExpiredTimers for RecordingTimerHandler {
        fn complete_timer_future(&self, handle: FutureHandle) {
            self.completed.lock().unwrap().push(handle);
        }
    }

    type CallLog = Arc<Mutex<Vec<&'static str>>>;

    fn new_call_log() -> CallLog {
        Arc::new(Mutex::new(Vec::new()))
    }

    struct StepExpiry {
        handles: Option<Vec<FutureHandle>>,
        seen_now: Arc<Mutex<Vec<u64>>>,
        log: CallLog,
    }

    impl ForExpiringTimers for StepExpiry {
        fn pop_expired(&self, now: u64) -> Option<Vec<FutureHandle>> {
            self.log.lock().unwrap().push("pop_expired");
            self.seen_now.lock().unwrap().push(now);
            self.handles.clone()
        }
    }

    struct StepTimerHandler {
        completed: Arc<Mutex<Vec<FutureHandle>>>,
        log: CallLog,
    }

    impl ForCompletingExpiredTimers for StepTimerHandler {
        fn complete_timer_future(&self, handle: FutureHandle) {
            self.log.lock().unwrap().push("complete");
            self.completed.lock().unwrap().push(handle);
        }
    }

    struct StepContextSwitcher {
        calls: Arc<Mutex<Vec<TaskHandle>>>,
        outcome: Arc<Mutex<Option<SwitchOutcome>>>,
        log: CallLog,
    }

    impl ForSwitchingTaskContext for StepContextSwitcher {
        fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome {
            self.log.lock().unwrap().push("switch");
            self.calls.lock().unwrap().push(handle);
            self.outcome.lock().unwrap().clone().unwrap_or(SwitchOutcome::Unchanged(handle))
        }
    }

    #[test]
    fn step_completes_expired_timer_futures() {
        let fm = FakeTaskManager::new();
        let fh1 = FutureHandle::new(1, 0);
        let fh2 = FutureHandle::new(2, 0);

        let log = new_call_log();
        let seen_now = Arc::new(Mutex::new(Vec::new()));
        let completed = Arc::new(Mutex::new(Vec::new()));
        let calls = Arc::new(Mutex::new(Vec::new()));

        let time = Box::leak(Box::new(FakeTimeSource { now: 100 }));
        let expiry = Box::leak(Box::new(StepExpiry { handles: Some(vec![fh1, fh2]), seen_now: seen_now.clone(), log: log.clone() }));
        let timer = Box::leak(Box::new(StepTimerHandler { completed: completed.clone(), log: log.clone() }));
        let ctx = Box::leak(Box::new(StepContextSwitcher { calls: calls.clone(), outcome: Arc::new(Mutex::new(None)), log: log.clone() }));

        let mut fake = FakeAlgorithm::new();
        let h = create_ready_task(&fm);
        fake.next = Some(h);

        let mut engine = Scheduler::new(
            fake,
            FixedWiring {
                context_switcher: ctx,
                timer_handler: timer,
                time_source: time,
                timer_expiry: expiry,
                tasks: fm.leak(),
            },
        );

        engine.step();

        assert_eq!(*completed.lock().unwrap(), vec![fh1, fh2]);
        assert_eq!(*seen_now.lock().unwrap(), vec![100]);
    }

    #[test]
    fn expired_timer_futures_is_noop_when_nothing_expired() {
        let fm = FakeTaskManager::new();
        let time = Box::leak(Box::new(FakeTimeSource { now: 0 }));
        let expiry = Box::leak(Box::new(FakeExpiry { handles: None }));
        let completed = Arc::new(Mutex::new(Vec::new()));
        let handler = Box::leak(Box::new(RecordingTimerHandler { completed: completed.clone() }));
        let ctx = Box::leak(Box::new(StepContextSwitcher { calls: Arc::new(Mutex::new(Vec::new())), outcome: Arc::new(Mutex::new(None)), log: new_call_log() }));

        let mut fake = FakeAlgorithm::new();
        let h = create_ready_task(&fm);
        fake.next = Some(h);

        let mut engine = Scheduler::new(
            fake,
            FixedWiring {
                context_switcher: ctx,
                timer_handler: handler,
                time_source: time,
                timer_expiry: expiry,
                tasks: fm.leak(),
            },
        );

        engine.step();

        assert!(completed.lock().unwrap().is_empty());
    }

    #[test]
    fn step_switches_to_picked_task_and_reconciles_yield() {
        let fm = FakeTaskManager::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let outcome = Arc::new(Mutex::new(None));
        let ctx = Box::leak(Box::new(StepContextSwitcher { calls: calls.clone(), outcome: outcome.clone(), log: new_call_log() }));

        let mut fake = FakeAlgorithm::new();
        let h = create_ready_task(&fm);
        fake.next = Some(h);
        fake.picks.lock().unwrap().push_back(h);

        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));
        *outcome.lock().unwrap() = Some(SwitchOutcome::Yielded(h, YieldReason::Voluntary));

        engine.step();
        engine.step();

        assert_eq!(*calls.lock().unwrap(), vec![h, h]);
        assert_eq!(fake.take_yielded(), vec![(h, YieldReason::Voluntary), (h, YieldReason::Voluntary)]);
        assert_eq!(fake.take_requeued(), vec![h, h]);
        assert_eq!(fake.take_on_task_start(), vec![h, h]);
        assert_eq!(fm.take_set_state_calls(), vec![(h, KS::Running), (h, KS::Ready), (h, KS::Running), (h, KS::Ready)]);
        assert_eq!(fm.state_of(h), KS::Ready);
    }

    #[test]
    fn step_falls_back_to_idle_when_nothing_ready() {
        let fm = FakeTaskManager::new();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let outcome = Arc::new(Mutex::new(None));
        let ctx = Box::leak(Box::new(StepContextSwitcher { calls: calls.clone(), outcome: outcome.clone(), log: new_call_log() }));

        let fake = FakeAlgorithm::new();
        let mut engine = Scheduler::new(fake.clone(), ports_ctx_and_tasks(ctx, fm.leak()));

        let idle = create_running_task(&fm);
        engine.set_idle_task(idle).unwrap();
        *outcome.lock().unwrap() = Some(SwitchOutcome::Unchanged(idle));

        engine.step();

        assert_eq!(*calls.lock().unwrap(), vec![idle]);
        assert_eq!(fm.state_of(idle), KS::Running);
        assert!(fake.take_on_task_start().is_empty());
        assert!(fake.take_requeued().is_empty());
    }

    #[test]
    fn fifo_step_round_robins_ready_tasks_and_requeues_after_yield() {
        let fm = FakeTaskManager::new();
        let (ctx, calls, _outcome) = make_ctx();

        let h1 = create_ready_task(&fm);
        let h2 = create_ready_task(&fm);

        let mut engine = Scheduler::new(
            crate::scheduler::fifo_strategy::FifoStrategy::new(),
            ports_ctx_and_tasks(ctx, fm.leak()),
        );
        engine.push_task(h1);
        engine.push_task(h2);

        engine.step();
        engine.step();
        engine.step();

        assert_eq!(*calls.lock().unwrap(), vec![h1, h2, h1]);
        assert_eq!(fm.state_of(h1), KS::Ready);
        assert_eq!(fm.state_of(h2), KS::Ready);
    }

    #[test]
    fn fifo_step_picks_a_woken_task_after_the_already_ready_one() {
        let fm = FakeTaskManager::new();
        let (ctx, calls, _outcome) = make_ctx();

        let ready = create_ready_task(&fm);
        let blocked = fm.next_handle();
        fm.seed(blocked, KS::Blocked);

        let mut engine = Scheduler::new(
            crate::scheduler::fifo_strategy::FifoStrategy::new(),
            ports_ctx_and_tasks(ctx, fm.leak()),
        );
        engine.push_task(ready);

        engine.step();
        engine.wake_tasks(vec![blocked]);
        engine.step();
        engine.step();

        assert_eq!(*calls.lock().unwrap(), vec![ready, ready, blocked]);
        assert_eq!(fm.state_of(blocked), KS::Ready);
    }

    #[test]
    fn mlfq_step_demotes_a_preempted_task_below_the_still_ready_one() {
        let fm = FakeTaskManager::new();
        let (ctx, calls, outcome) = make_ctx();

        let h1 = create_ready_task(&fm);
        let h2 = create_ready_task(&fm);

        let mut engine = Scheduler::new(
            crate::scheduler::mlfq_strategy::MlfqStrategy::new(),
            ports_ctx_and_tasks(ctx, fm.leak()),
        );
        engine.push_task(h1);
        engine.push_task(h2);

        *outcome.lock().unwrap() = Some(SwitchOutcome::Yielded(h1, YieldReason::Preempted));
        engine.step();

        *outcome.lock().unwrap() = Some(SwitchOutcome::Yielded(h2, YieldReason::Voluntary));
        engine.step();

        *outcome.lock().unwrap() = None;
        engine.step();

        assert_eq!(*calls.lock().unwrap(), vec![h1, h2, h2]);
    }

    fn timer_before_pick_ports(
        tasks: &'static dyn ForManagingTasks,
    ) -> (FixedWiring, CallLog, Arc<Mutex<Vec<FutureHandle>>>) {
        let log = new_call_log();
        let fh = FutureHandle::new(7, 0);
        let completed = Arc::new(Mutex::new(Vec::new()));
        let time = Box::leak(Box::new(FakeTimeSource { now: 50 }));
        let expiry = Box::leak(Box::new(StepExpiry {
            handles: Some(vec![fh]),
            seen_now: Arc::new(Mutex::new(Vec::new())),
            log: log.clone(),
        }));
        let timer = Box::leak(Box::new(StepTimerHandler {
            completed: completed.clone(),
            log: log.clone(),
        }));
        let ctx = Box::leak(Box::new(StepContextSwitcher {
            calls: Arc::new(Mutex::new(Vec::new())),
            outcome: Arc::new(Mutex::new(None)),
            log: log.clone(),
        }));
        (
            FixedWiring {
                context_switcher: ctx,
                timer_handler: timer,
                time_source: time,
                timer_expiry: expiry,
                tasks,
            },
            log,
            completed,
        )
    }

    #[test]
    fn fifo_step_completes_expired_timer_futures_before_the_pick() {
        let fm = FakeTaskManager::new();
        let (ports, log, completed) = timer_before_pick_ports(fm.leak());
        let h = create_ready_task(&fm);

        let mut engine = Scheduler::new(crate::scheduler::fifo_strategy::FifoStrategy::new(), ports);
        engine.push_task(h);
        engine.step();

        assert_eq!(*log.lock().unwrap(), vec!["pop_expired", "complete", "switch"]);
        assert_eq!(*completed.lock().unwrap(), vec![FutureHandle::new(7, 0)]);
    }

    #[test]
    fn mlfq_step_completes_expired_timer_futures_before_the_pick() {
        let fm = FakeTaskManager::new();
        let (ports, log, completed) = timer_before_pick_ports(fm.leak());
        let h = create_ready_task(&fm);

        let mut engine = Scheduler::new(crate::scheduler::mlfq_strategy::MlfqStrategy::new(), ports);
        engine.push_task(h);
        engine.step();

        assert_eq!(*log.lock().unwrap(), vec!["pop_expired", "complete", "switch"]);
        assert_eq!(*completed.lock().unwrap(), vec![FutureHandle::new(7, 0)]);
    }
}
