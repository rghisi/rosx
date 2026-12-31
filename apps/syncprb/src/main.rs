#![no_std]

extern crate alloc;

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use usrlib::handle::UserFutureHandle;
use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::println;
use usrlib::sync::{Condvar, Mutex};
use usrlib::syscall::Syscall;

const PHILOSOPHERS: usize = 5;
const MEALS_PER_PHILOSOPHER: usize = 3;
const SMOKER_ROUNDS: usize = 2;
const SMOKER_SEQUENCE: [usize; 6] = [0, 1, 2, 0, 1, 2];
const SMOKER_PAIRS: [u8; 3] = [0b110, 0b101, 0b011];
const BUFFER_CAPACITY: usize = 4;
const BUFFER_PRODUCERS: usize = 2;
const BUFFER_CONSUMERS: usize = 2;
const ITEMS_PER_PRODUCER: usize = 8;
const BUFFER_ITEMS: usize = BUFFER_PRODUCERS * ITEMS_PER_PRODUCER;

const SPEC: Spec = Spec {
    name: "syncprb",
    summary: "exercise mutexes, condition variables and whole-program thread cleanup",
    usage: &["syncprb <philosophers|smokers|buffer|hang>"],
    commands: &[
        Command {
            name: "philosophers",
            usage: "",
            summary: "run five diners with ordered fork acquisition",
        },
        Command {
            name: "smokers",
            usage: "",
            summary: "run the three-smoker ingredient table",
        },
        Command {
            name: "buffer",
            usage: "",
            summary: "run producers and consumers over a bounded queue",
        },
        Command {
            name: "hang",
            usage: "",
            summary: "block the whole program for the Ctrl-C cleanup test",
        },
    ],
    examples: &[
        "syncprb philosophers",
        "syncprb smokers",
        "syncprb buffer",
        "syncprb hang",
    ],
};

static ABORT: AtomicBool = AtomicBool::new(false);

static FORKS: [Mutex<()>; PHILOSOPHERS] = [
    Mutex::new(()),
    Mutex::new(()),
    Mutex::new(()),
    Mutex::new(()),
    Mutex::new(()),
];
static FORK_HOLDERS: [AtomicUsize; PHILOSOPHERS] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static NEXT_PHILOSOPHER: AtomicUsize = AtomicUsize::new(0);
static MEALS_DONE: AtomicUsize = AtomicUsize::new(0);
static PHILOSOPHER_FAILED: AtomicBool = AtomicBool::new(false);

struct SmokerState {
    table: u8,
    served: [usize; 3],
    smoked: [usize; 3],
    failed: bool,
}

impl SmokerState {
    const fn new() -> Self {
        Self {
            table: 0,
            served: [0; 3],
            smoked: [0; 3],
            failed: false,
        }
    }
}

static SMOKER_STATE: Mutex<SmokerState> = Mutex::new(SmokerState::new());
static SMOKER_COND: Condvar = Condvar::new();

struct BufferState {
    queue: [u32; BUFFER_CAPACITY],
    head: usize,
    tail: usize,
    count: usize,
    seen: [usize; BUFFER_ITEMS],
    failed: bool,
}

impl BufferState {
    const fn new() -> Self {
        Self {
            queue: [0; BUFFER_CAPACITY],
            head: 0,
            tail: 0,
            count: 0,
            seen: [0; BUFFER_ITEMS],
            failed: false,
        }
    }
}

static BUFFER_STATE: Mutex<BufferState> = Mutex::new(BufferState::new());
static BUFFER_NOT_EMPTY: Condvar = Condvar::new();
static BUFFER_NOT_FULL: Condvar = Condvar::new();
static NEXT_BUFFER_PRODUCER: AtomicUsize = AtomicUsize::new(0);

static HANG_LOCK: Mutex<()> = Mutex::new(());
static HANG_COND: Condvar = Condvar::new();
static HANG_READY: AtomicUsize = AtomicUsize::new(0);

fn spawn_workers(entries: &[fn()]) -> (Vec<UserFutureHandle>, bool) {
    let mut handles = Vec::new();
    let mut spawned = true;
    for &entry in entries {
        match Syscall::spawn(entry as *const () as usize) {
            Some(handle) => handles.push(handle),
            None => spawned = false,
        }
    }
    (handles, spawned)
}

fn join_workers(handles: Vec<UserFutureHandle>) {
    for handle in handles {
        Syscall::wait_future(handle);
    }
}

fn request_abort() {
    ABORT.store(true, Ordering::SeqCst);
    SMOKER_COND.notify_all();
    BUFFER_NOT_EMPTY.notify_all();
    BUFFER_NOT_FULL.notify_all();
    HANG_COND.notify_all();
}

fn fail(case: &str) -> ! {
    println!("SYNCPROBE {case} FAIL");
    Syscall::exit(1);
}

fn verdict(case: &str, ok: bool) {
    if ok {
        println!("SYNCPROBE {case} PASS");
    } else {
        fail(case);
    }
}

fn fork_acquired(index: usize) {
    if FORK_HOLDERS[index].fetch_add(1, Ordering::SeqCst) != 0 {
        PHILOSOPHER_FAILED.store(true, Ordering::SeqCst);
    }
}

fn fork_released(index: usize) {
    if FORK_HOLDERS[index].fetch_sub(1, Ordering::SeqCst) != 1 {
        PHILOSOPHER_FAILED.store(true, Ordering::SeqCst);
    }
}

fn philosopher_worker() {
    let id = NEXT_PHILOSOPHER.fetch_add(1, Ordering::SeqCst);
    if id >= PHILOSOPHERS {
        PHILOSOPHER_FAILED.store(true, Ordering::SeqCst);
        return;
    }
    let other = (id + 1) % PHILOSOPHERS;
    let (first, second) = if id < other { (id, other) } else { (other, id) };
    for _ in 0..MEALS_PER_PHILOSOPHER {
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        {
            let _first = FORKS[first].lock();
            fork_acquired(first);
            Syscall::task_yield();
            let _second = FORKS[second].lock();
            fork_acquired(second);
            Syscall::task_yield();
            MEALS_DONE.fetch_add(1, Ordering::SeqCst);
            fork_released(second);
            fork_released(first);
        }
    }
}

fn philosophers() -> bool {
    ABORT.store(false, Ordering::SeqCst);
    NEXT_PHILOSOPHER.store(0, Ordering::SeqCst);
    MEALS_DONE.store(0, Ordering::SeqCst);
    PHILOSOPHER_FAILED.store(false, Ordering::SeqCst);
    for holder in &FORK_HOLDERS {
        holder.store(0, Ordering::SeqCst);
    }
    let (handles, spawned) = spawn_workers(&[
        philosopher_worker,
        philosopher_worker,
        philosopher_worker,
        philosopher_worker,
        philosopher_worker,
    ]);
    if !spawned {
        request_abort();
    }
    join_workers(handles);
    spawned
        && !PHILOSOPHER_FAILED.load(Ordering::SeqCst)
        && MEALS_DONE.load(Ordering::SeqCst) == PHILOSOPHERS * MEALS_PER_PHILOSOPHER
        && FORK_HOLDERS
            .iter()
            .all(|holder| holder.load(Ordering::SeqCst) == 0)
}

fn smoker_agent() {
    for &pair in &SMOKER_SEQUENCE {
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        let mut state = SMOKER_STATE.lock();
        while state.table != 0 {
            if ABORT.load(Ordering::SeqCst) {
                return;
            }
            state = SMOKER_COND.wait(state);
        }
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        state.table = SMOKER_PAIRS[pair];
        state.served[pair] += 1;
        Syscall::task_yield();
        SMOKER_COND.notify_all();
    }
}

fn smoker(id: usize) {
    for _ in 0..SMOKER_ROUNDS {
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        let mut state = SMOKER_STATE.lock();
        while state.table != SMOKER_PAIRS[id] {
            if ABORT.load(Ordering::SeqCst) {
                return;
            }
            state = SMOKER_COND.wait(state);
        }
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        state.smoked[id] += 1;
        state.table = 0;
        Syscall::task_yield();
        SMOKER_COND.notify_all();
    }
}

fn smoker_zero() {
    smoker(0);
}

fn smoker_one() {
    smoker(1);
}

fn smoker_two() {
    smoker(2);
}

fn smokers() -> bool {
    ABORT.store(false, Ordering::SeqCst);
    let (handles, spawned) = spawn_workers(&[
        smoker_zero,
        smoker_one,
        smoker_two,
        smoker_agent,
    ]);
    if !spawned {
        request_abort();
    }
    join_workers(handles);
    if !spawned {
        return false;
    }
    let state = SMOKER_STATE.lock();
    !state.failed
        && state.table == 0
        && (0..3).all(|id| {
            state.served[id] == SMOKER_ROUNDS && state.smoked[id] == SMOKER_ROUNDS
        })
}

fn buffer_producer() {
    let id = NEXT_BUFFER_PRODUCER.fetch_add(1, Ordering::SeqCst);
    if id >= BUFFER_PRODUCERS {
        return;
    }
    for item in 0..ITEMS_PER_PRODUCER {
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        let value = (id * ITEMS_PER_PRODUCER + item) as u32;
        let mut state = BUFFER_STATE.lock();
        while state.count == BUFFER_CAPACITY {
            if ABORT.load(Ordering::SeqCst) {
                return;
            }
            state = BUFFER_NOT_FULL.wait(state);
        }
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        let tail = state.tail;
        state.queue[tail] = value;
        state.tail = (tail + 1) % BUFFER_CAPACITY;
        state.count += 1;
        Syscall::task_yield();
        BUFFER_NOT_EMPTY.notify_all();
    }
}

fn buffer_consumer() {
    for _ in 0..(BUFFER_ITEMS / BUFFER_CONSUMERS) {
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        let mut state = BUFFER_STATE.lock();
        while state.count == 0 {
            if ABORT.load(Ordering::SeqCst) {
                return;
            }
            state = BUFFER_NOT_EMPTY.wait(state);
        }
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        let head = state.head;
        let value = state.queue[head];
        state.head = (head + 1) % BUFFER_CAPACITY;
        state.count -= 1;
        if (value as usize) < BUFFER_ITEMS {
            state.seen[value as usize] += 1;
        } else {
            state.failed = true;
        }
        Syscall::task_yield();
        BUFFER_NOT_FULL.notify_all();
    }
}

fn buffer() -> bool {
    ABORT.store(false, Ordering::SeqCst);
    NEXT_BUFFER_PRODUCER.store(0, Ordering::SeqCst);
    let mut entries = Vec::new();
    for _ in 0..BUFFER_PRODUCERS {
        entries.push(buffer_producer as fn());
    }
    for _ in 0..BUFFER_CONSUMERS {
        entries.push(buffer_consumer as fn());
    }
    let (handles, spawned) = spawn_workers(&entries);
    if !spawned {
        request_abort();
    }
    join_workers(handles);
    if !spawned {
        return false;
    }
    let state = BUFFER_STATE.lock();
    !state.failed
        && state.count == 0
        && (0..BUFFER_ITEMS).all(|index| state.seen[index] == 1)
}

fn hang_worker() {
    let mut guard = HANG_LOCK.lock();
    HANG_READY.fetch_add(1, Ordering::SeqCst);
    loop {
        if ABORT.load(Ordering::SeqCst) {
            return;
        }
        guard = HANG_COND.wait(guard);
    }
}

fn hang() -> ! {
    ABORT.store(false, Ordering::SeqCst);
    HANG_READY.store(0, Ordering::SeqCst);
    let (handles, spawned) = spawn_workers(&[hang_worker, hang_worker]);
    if !spawned {
        request_abort();
        join_workers(handles);
        fail("hang");
    }
    while HANG_READY.load(Ordering::SeqCst) < 2 {
        Syscall::task_yield();
    }
    println!("SYNCPROBE hang PASS");
    let mut guard = HANG_LOCK.lock();
    loop {
        guard = HANG_COND.wait(guard);
    }
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    match arguments.get(1).copied() {
        Some("philosophers") => verdict("philosophers", philosophers()),
        Some("smokers") => verdict("smokers", smokers()),
        Some("buffer") => verdict("buffer", buffer()),
        Some("hang") => hang(),
        Some(_) => {
            println!("{}", help::usage_error(&SPEC));
            fail("unknown");
        }
        None => println!("{}", help::render(&SPEC, help::Topic::Overview)),
    }
}
