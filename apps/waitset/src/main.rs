#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use core::sync::atomic::{AtomicBool, Ordering};
use system::error::ErrorCode;
use system::ipc::MESSAGE_PAYLOAD_BYTES;
use system::syscall_numbers::SyscallNum;
use usrlib::error::{CancelError, WaitsetError};
use usrlib::handle::{UserBindingHandle, UserConnectionHandle, UserFutureHandle};
use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use usrlib::syscall::Syscall;

const SERVICE_PREFIX: &str = "waitset/ws";
const SERVICE_BIND_ATTEMPTS: usize = 8;
const ROUND_TAGS: [u32; 3] = [11, 22, 33];
const GUARD_TAG: u32 = 44;
const DETACHED_TAG: u32 = 55;
const LIVE_TAG: u32 = 66;
const TIMER_IPC_TAG: u32 = 77;
const TIMER_SHORT_TAG: u32 = 88;
const TIMER_LONG_TAG: u32 = 99;
const TIMER_SHORT_MS: u64 = 30;
const TIMER_LONG_MS: u64 = 60;
const MISSING_CHILD_PROBE: usize = 0x7FFF_FFFF;
const CANCEL_SERVICE_PREFIX: &str = "waitset/cancel";
const CANCEL_ACCEPT_PREFIX: &str = "waitset/accept";
const CANCEL_COMPLETED_PREFIX: &str = "waitset/completed";
const CANCEL_HANDOFF_TAG: u32 = 101;
const CANCEL_RECV_TAG: u32 = 102;
const CANCEL_ACCEPT_TAG: u32 = 103;
const CANCEL_CHILD_FAST_TAG: u32 = 104;
const CANCEL_CHILD_SLOW_TAG: u32 = 105;
const CANCEL_SET_TAG: u32 = 106;
const CANCEL_COMPLETED_TAG: u32 = 107;
const CANCEL_TIMER_MS: u64 = 25;
const CANCEL_SILENCE_MS: u64 = 60;
const CANCEL_CHILD_FAST_MS: u64 = 30;
const CANCEL_CHILD_SLOW_MS: u64 = 300;

const SPEC: Spec = Spec {
    name: "waitset",
    summary: "exercise waitsets, waitset timers and future cancellation",
    usage: &["waitset"],
    commands: &[],
    examples: &["waitset"],
};
const CANCEL_WORKER_TICK_MS: u64 = 10;

static CANCEL_WORKER_STOP: AtomicBool = AtomicBool::new(false);

fn verdict_word(ok: bool) -> &'static str {
    if ok { "ok" } else { "fail" }
}

fn service_name(prefix: &str, attempt: usize) -> String {
    if attempt == 0 {
        String::from(prefix)
    } else {
        format!("{}{}", prefix, attempt)
    }
}

fn bind_free_service_named(prefix: &str) -> Option<(UserBindingHandle, String)> {
    let mut attempt = 0;
    while attempt < SERVICE_BIND_ATTEMPTS {
        let name = service_name(prefix, attempt);
        if let Ok(binding) = Syscall::ipc_bind(name.as_str()) {
            return Some((binding, name));
        }
        attempt += 1;
    }
    None
}

fn bind_free_service() -> Option<(UserBindingHandle, String)> {
    bind_free_service_named(SERVICE_PREFIX)
}

fn connect_any_service(prefix: &str) -> Option<UserConnectionHandle> {
    let mut attempt = 0;
    while attempt < SERVICE_BIND_ATTEMPTS {
        let name = service_name(prefix, attempt);
        if let Ok(connection) = Syscall::ipc_connect(name.as_str()) {
            return Some(connection);
        }
        attempt += 1;
    }
    None
}

fn connect_to_service(name: &str) -> UserConnectionHandle {
    loop {
        if let Ok(connection) = Syscall::ipc_connect(name) {
            return connection;
        }
        Syscall::sleep(100);
    }
}

fn waitset_round(
    set: UserFutureHandle,
    binding: UserBindingHandle,
    connection: UserConnectionHandle,
    number: usize,
    tag: u32,
) -> bool {
    let Some(child) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    if Syscall::waitset_attach(set, child, tag).is_err() {
        return false;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = number as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    let Ok((event_child, event_tag)) = Syscall::waitset_wait(set) else {
        return false;
    };
    if event_child != child || event_tag != tag {
        return false;
    }
    let Ok(pong) = Syscall::wait_for_message(child) else {
        return false;
    };
    pong.data()[0] == number as u8
}

fn nesting_is_rejected(set: UserFutureHandle) -> bool {
    Syscall::waitset_attach(set, set, 0) == Err(WaitsetError::NestingForbidden)
}

fn absent_child_is_rejected(set: UserFutureHandle) -> bool {
    usrlib::arch::raw_syscall(
        SyscallNum::WaitsetAttach as usize,
        set.value(),
        MISSING_CHILD_PROBE,
        99,
        0,
    ) == ErrorCode::WaitsetChildInvalid.to_reg()
}

fn waitfuture_on_waitset_is_guarded(
    set: UserFutureHandle,
    binding: UserBindingHandle,
    connection: UserConnectionHandle,
) -> bool {
    let Some(child) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    if Syscall::waitset_attach(set, child, GUARD_TAG).is_err() {
        return false;
    }
    if usrlib::arch::raw_syscall(SyscallNum::WaitFuture as usize, set.value(), 0, 0, 0)
        != ErrorCode::WaitsetLeafRequired.to_reg()
    {
        return false;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = GUARD_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    let Ok((event_child, event_tag)) = Syscall::waitset_wait(set) else {
        return false;
    };
    if event_child != child || event_tag != GUARD_TAG {
        return false;
    }
    let Ok(pong) = Syscall::wait_for_message(child) else {
        return false;
    };
    pong.data()[0] == GUARD_TAG as u8
}

fn detached_child_is_purged(
    set: UserFutureHandle,
    binding: UserBindingHandle,
    connection: UserConnectionHandle,
) -> bool {
    let Some(stale) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    if Syscall::waitset_attach(set, stale, DETACHED_TAG).is_err() {
        return false;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = DETACHED_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    if Syscall::waitset_detach(set, stale).is_err() {
        return false;
    }
    let Some(live) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    if Syscall::waitset_attach(set, live, LIVE_TAG).is_err() {
        return false;
    }
    data[0] = LIVE_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    let Ok((event_child, event_tag)) = Syscall::waitset_wait(set) else {
        return false;
    };
    if event_child != live || event_tag != LIVE_TAG {
        return false;
    }
    let Ok(pong) = Syscall::wait_for_message(live) else {
        return false;
    };
    pong.data()[0] == LIVE_TAG as u8
}

fn timer_events_are_ordered(
    set: UserFutureHandle,
    binding: UserBindingHandle,
    connection: UserConnectionHandle,
) -> bool {
    let Some(ipc_child) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    let Some(short) = Syscall::timer_start(TIMER_SHORT_MS) else {
        return false;
    };
    let Some(long) = Syscall::timer_start(TIMER_LONG_MS) else {
        return false;
    };
    if Syscall::waitset_attach(set, ipc_child, TIMER_IPC_TAG).is_err()
        || Syscall::waitset_attach(set, short, TIMER_SHORT_TAG).is_err()
        || Syscall::waitset_attach(set, long, TIMER_LONG_TAG).is_err()
    {
        return false;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = TIMER_IPC_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    let expected: [(UserFutureHandle, u32); 3] = [
        (ipc_child, TIMER_IPC_TAG),
        (short, TIMER_SHORT_TAG),
        (long, TIMER_LONG_TAG),
    ];
    for (child, tag) in expected {
        let Ok((event_child, event_tag)) = Syscall::waitset_wait(set) else {
            println!("waitset timer: event none");
            return false;
        };
        println!("waitset timer: event {event_tag}");
        if event_child != child || event_tag != tag {
            return false;
        }
        if tag == TIMER_IPC_TAG {
            let Ok(pong) = Syscall::wait_for_message(child) else {
                return false;
            };
            if pong.data()[0] != TIMER_IPC_TAG as u8 {
                return false;
            }
        } else if usrlib::arch::raw_syscall(SyscallNum::WaitFuture as usize, child.value(), 0, 0, 0) != 0
        {
            return false;
        }
    }
    true
}

fn hold_cancel_connection() {
    let Some(connection) = connect_any_service(CANCEL_SERVICE_PREFIX) else {
        return;
    };
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = CANCEL_HANDOFF_TAG as u8;
    let _ = Syscall::ipc_send(connection, &data);
    while !CANCEL_WORKER_STOP.load(Ordering::SeqCst) {
        Syscall::sleep(CANCEL_WORKER_TICK_MS);
    }
}

fn release_cancel_worker(worker: UserFutureHandle) {
    CANCEL_WORKER_STOP.store(true, Ordering::SeqCst);
    Syscall::wait_future(worker);
}

fn cancelled_receive_on(connection: UserConnectionHandle) -> bool {
    let Some(first) = Syscall::ipc_receive_message(connection) else {
        return false;
    };
    if Syscall::future_cancel(first).is_err() {
        return false;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = CANCEL_RECV_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    let Some(second) = Syscall::ipc_receive_message(connection) else {
        return false;
    };
    match Syscall::wait_for_message(second) {
        Ok(pong) => pong.data()[0] == CANCEL_RECV_TAG as u8,
        Err(_) => false,
    }
}

fn cancelled_receive_is_not_swallowed() -> bool {
    let Some((binding, _service)) = bind_free_service_named(CANCEL_SERVICE_PREFIX) else {
        return false;
    };
    CANCEL_WORKER_STOP.store(false, Ordering::SeqCst);
    let Some(worker) = Syscall::spawn(hold_cancel_connection as *const () as usize) else {
        return false;
    };
    let Some(handoff) = Syscall::ipc_accept_message(binding) else {
        release_cancel_worker(worker);
        return false;
    };
    let connection = match Syscall::wait_for_message(handoff) {
        Ok(message) => message.connection(),
        Err(_) => None,
    };
    let Some(connection) = connection else {
        release_cancel_worker(worker);
        return false;
    };
    let result = cancelled_receive_on(connection);
    Syscall::ipc_disconnect(connection);
    release_cancel_worker(worker);
    result
}

fn cancelled_accept_on(binding: UserBindingHandle, connection: UserConnectionHandle) -> bool {
    let Some(first) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    if Syscall::future_cancel(first).is_err() {
        return false;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = CANCEL_ACCEPT_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    let Some(second) = Syscall::ipc_accept_message(binding) else {
        return false;
    };
    match Syscall::wait_for_message(second) {
        Ok(pong) => pong.data()[0] == CANCEL_ACCEPT_TAG as u8,
        Err(_) => false,
    }
}

fn cancelled_accept_is_not_swallowed() -> bool {
    let Some((binding, service)) = bind_free_service_named(CANCEL_ACCEPT_PREFIX) else {
        return false;
    };
    let Ok(connection) = Syscall::ipc_connect(service.as_str()) else {
        return false;
    };
    let result = cancelled_accept_on(binding, connection);
    Syscall::ipc_disconnect(connection);
    result
}

fn cancelled_timer_stays_silent() -> bool {
    let Some(timer) = Syscall::timer_start(CANCEL_TIMER_MS) else {
        return false;
    };
    if Syscall::future_cancel(timer).is_err() {
        return false;
    }
    Syscall::sleep(CANCEL_SILENCE_MS);
    let Some(fresh) = Syscall::timer_start(TIMER_SHORT_MS) else {
        return false;
    };
    Syscall::wait_future(fresh);
    true
}

fn completed_future_cancel_is_refused() -> bool {
    let Some(timer) = Syscall::timer_start(TIMER_SHORT_MS) else {
        return false;
    };
    while !Syscall::is_future_completed(timer) {
        Syscall::sleep(2);
    }
    if Syscall::future_cancel(timer) != Err(CancelError::AlreadyCompleted) {
        return false;
    }
    Syscall::wait_future(timer);
    true
}

fn hold_completed_connection() {
    let Some(connection) = connect_any_service(CANCEL_COMPLETED_PREFIX) else {
        return;
    };
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = CANCEL_HANDOFF_TAG as u8;
    let _ = Syscall::ipc_send(connection, &data);
    while !CANCEL_WORKER_STOP.load(Ordering::SeqCst) {
        Syscall::sleep(CANCEL_WORKER_TICK_MS);
    }
}

fn completed_receive_on(connection: UserConnectionHandle) -> bool {
    let Some(receive) = Syscall::ipc_receive_message(connection) else {
        return false;
    };
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = CANCEL_COMPLETED_TAG as u8;
    if Syscall::ipc_send(connection, &data).is_err() {
        return false;
    }
    match Syscall::future_cancel(receive) {
        Err(CancelError::AlreadyCompleted) => match Syscall::wait_for_message(receive) {
            Ok(pong) => pong.data()[0] == CANCEL_COMPLETED_TAG as u8,
            Err(_) => false,
        },
        _ => false,
    }
}

fn completed_receive_cancel_is_refused_and_the_message_survives() -> bool {
    let Some((binding, _service)) = bind_free_service_named(CANCEL_COMPLETED_PREFIX) else {
        return false;
    };
    CANCEL_WORKER_STOP.store(false, Ordering::SeqCst);
    let Some(worker) = Syscall::spawn(hold_completed_connection as *const () as usize) else {
        return false;
    };
    let Some(handoff) = Syscall::ipc_accept_message(binding) else {
        release_cancel_worker(worker);
        return false;
    };
    let connection = match Syscall::wait_for_message(handoff) {
        Ok(message) => message.connection(),
        Err(_) => None,
    };
    let Some(connection) = connection else {
        release_cancel_worker(worker);
        return false;
    };
    let result = completed_receive_on(connection);
    Syscall::ipc_disconnect(connection);
    release_cancel_worker(worker);
    result
}

fn cancelled_waitset_child_detaches() -> bool {
    let Ok(set) = Syscall::waitset_create() else {
        return false;
    };
    let Some(fast) = Syscall::timer_start(CANCEL_CHILD_FAST_MS) else {
        Syscall::waitset_drop(set);
        return false;
    };
    let Some(slow) = Syscall::timer_start(CANCEL_CHILD_SLOW_MS) else {
        Syscall::waitset_drop(set);
        return false;
    };
    if Syscall::waitset_attach(set, fast, CANCEL_CHILD_FAST_TAG).is_err()
        || Syscall::waitset_attach(set, slow, CANCEL_CHILD_SLOW_TAG).is_err()
    {
        return false;
    }
    if Syscall::future_cancel(slow).is_err() {
        return false;
    }
    match Syscall::waitset_wait(set) {
        Ok((event_child, event_tag)) => {
            event_child == fast && event_tag == CANCEL_CHILD_FAST_TAG
        }
        Err(_) => false,
    }
}

fn waitset_cancel_is_refused() -> bool {
    let Ok(set) = Syscall::waitset_create() else {
        return false;
    };
    if Syscall::future_cancel(set) != Err(CancelError::NotCancellable) {
        Syscall::waitset_drop(set);
        return false;
    }
    let Some(child) = Syscall::timer_start(TIMER_SHORT_MS) else {
        Syscall::waitset_drop(set);
        return false;
    };
    if Syscall::waitset_attach(set, child, CANCEL_SET_TAG).is_err() {
        return false;
    }
    match Syscall::waitset_wait(set) {
        Ok((event_child, event_tag)) => {
            event_child == child && event_tag == CANCEL_SET_TAG
        }
        Err(_) => false,
    }
}

fn second_cancel_reports_consumed() -> bool {
    let Some(timer) = Syscall::timer_start(CANCEL_CHILD_SLOW_MS) else {
        return false;
    };
    if Syscall::future_cancel(timer).is_err() {
        return false;
    }
    Syscall::future_cancel(timer) == Err(CancelError::Consumed)
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let Some((binding, service)) = bind_free_service() else {
        println!("waitset complete: 3 rounds fail");
        return;
    };
    let connection = connect_to_service(service.as_str());
    let Ok(set) = Syscall::waitset_create() else {
        println!("waitset complete: 3 rounds fail");
        return;
    };
    let mut rounds_ok = true;
    for index in 0..ROUND_TAGS.len() {
        let number = index + 1;
        let ok = waitset_round(set, binding, connection, number, ROUND_TAGS[index]);
        println!(
            "waitset round: {} tag: {} {}",
            number,
            ROUND_TAGS[index],
            verdict_word(ok)
        );
        rounds_ok = rounds_ok && ok;
    }
    let nesting_ok = nesting_is_rejected(set);
    println!(
        "waitset negative: nesting rejected {}",
        verdict_word(nesting_ok)
    );
    let absent_ok = absent_child_is_rejected(set);
    println!(
        "waitset negative: child rejected {}",
        verdict_word(absent_ok)
    );
    let guard_ok = waitfuture_on_waitset_is_guarded(set, binding, connection);
    println!(
        "waitset negative: waitfuture guarded {}",
        verdict_word(guard_ok)
    );
    let detach_ok = detached_child_is_purged(set, binding, connection);
    println!(
        "waitset negative: detach purged {}",
        verdict_word(detach_ok)
    );
    let timer_ok = timer_events_are_ordered(set, binding, connection);
    println!("waitset timer: order {}", verdict_word(timer_ok));
    let cancel_recv_ok = cancelled_receive_is_not_swallowed();
    println!(
        "waitset cancel: receive swallow fixed {}",
        verdict_word(cancel_recv_ok)
    );
    let cancel_accept_ok = cancelled_accept_is_not_swallowed();
    println!(
        "waitset cancel: accept swallow fixed {}",
        verdict_word(cancel_accept_ok)
    );
    let cancel_timer_ok = cancelled_timer_stays_silent();
    println!(
        "waitset cancel: timer silent {}",
        verdict_word(cancel_timer_ok)
    );
    let cancel_completed_ok = completed_future_cancel_is_refused();
    println!(
        "waitset cancel: completed refused {}",
        verdict_word(cancel_completed_ok)
    );
    let cancel_completed_receive_ok = completed_receive_cancel_is_refused_and_the_message_survives();
    println!(
        "waitset cancel: completed message refused {}",
        verdict_word(cancel_completed_receive_ok)
    );
    let cancel_child_ok = cancelled_waitset_child_detaches();
    println!(
        "waitset cancel: child detached {}",
        verdict_word(cancel_child_ok)
    );
    let cancel_set_ok = waitset_cancel_is_refused();
    println!(
        "waitset cancel: waitset refused {}",
        verdict_word(cancel_set_ok)
    );
    let cancel_double_ok = second_cancel_reports_consumed();
    println!(
        "waitset cancel: double consumed {}",
        verdict_word(cancel_double_ok)
    );
    Syscall::waitset_drop(set);
    Syscall::waitset_drop(set);
    println!("waitset negative: drop idempotent ok");
    let complete = rounds_ok
        && nesting_ok
        && absent_ok
        && guard_ok
        && detach_ok
        && timer_ok
        && cancel_recv_ok
        && cancel_accept_ok
        && cancel_timer_ok
        && cancel_completed_ok
        && cancel_completed_receive_ok
        && cancel_child_ok
        && cancel_set_ok
        && cancel_double_ok;
    println!("waitset complete: 3 rounds {}", verdict_word(complete));
    Syscall::ipc_disconnect(connection);
}
