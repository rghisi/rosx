#![no_std]

extern crate alloc;

use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::ipc::Channel;
use usrlib::ipc::Connection;
use usrlib::ipc::KernelTransport;
use usrlib::syscall::Syscall;
use usrlib::println;

static SHARED_COUNTER: AtomicUsize = AtomicUsize::new(0);
static S2_STOP: AtomicBool = AtomicBool::new(false);
static S2_SPIN_TICKS: AtomicUsize = AtomicUsize::new(0);
static SHARED_CHANNEL: AtomicPtr<Channel> = AtomicPtr::new(null_mut());

const INCREMENTS_PER_WORKER: usize = 1000;
const YIELD_EVERY: usize = 100;
const PROGRESS_EVERY: usize = 250;
const S2_PROGRESS_EVERY: usize = 5_000_000;
const S3_WORKER_SEND_TAG: usize = 698_366;
const S3_MAIN_SEND_TAG: usize = 999_991;
const S4_WORKER_LAPS: usize = 20;
const S4_SLEEP_MS: u64 = 200;

const SPEC: Spec = Spec {
    name: "threads",
    summary: "exercise spawn, join and shared-state behaviour across tasks",
    usage: &["threads", "threads hazard"],
    commands: &[Command {
        name: "hazard",
        usage: "",
        summary: "run the image-lifetime hazard scenario; the bare call runs the safe scenarios",
    }],
    examples: &["threads", "threads hazard"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    match arguments.get(1).copied() {
        Some("hazard") => scenario_image_lifetime_hazard(),
        _ => run_safe_scenarios(),
    }
}

fn run_safe_scenarios() {
    scenario_shared_counter_spawn_and_join();
    scenario_spin_wait_cost();
    scenario_shared_connection_ownership();
    scenario_worker_exit_status();
}

fn scenario_shared_counter_spawn_and_join() {
    SHARED_COUNTER.store(0, Ordering::SeqCst);
    println!("S1 SPAWN two workers over one atomic counter");
    let first_worker = Syscall::spawn(worker_a as *const () as usize);
    let second_worker = Syscall::spawn(worker_b as *const () as usize);
    if let Some(handle) = first_worker {
        Syscall::wait_future(handle);
    }
    if let Some(handle) = second_worker {
        Syscall::wait_future(handle);
    }
    println!("S1 FINAL={}", SHARED_COUNTER.load(Ordering::SeqCst));
}

fn worker_a() {
    increment_shared_counter('A');
}

fn worker_b() {
    increment_shared_counter('B');
}

fn scenario_spin_wait_cost() {
    S2_STOP.store(false, Ordering::SeqCst);
    S2_SPIN_TICKS.store(0, Ordering::SeqCst);
    println!("S2 SPAWN pure spin worker waiting on an atomic flag");
    let spinner = Syscall::spawn(worker_spin_on_flag as *const () as usize);
    Syscall::sleep(500);
    Syscall::sleep(1);
    Syscall::sleep(1);
    Syscall::sleep(1);
    Syscall::sleep(1);
    S2_STOP.store(true, Ordering::SeqCst);
    if let Some(handle) = spinner {
        Syscall::wait_future(handle);
    }
    println!("S2 SPIN_TICKS={}", S2_SPIN_TICKS.load(Ordering::SeqCst));
}

fn worker_spin_on_flag() {
    let mut spins: usize = 0;
    while !S2_STOP.load(Ordering::SeqCst) {
        spins += 1;
        if spins % S2_PROGRESS_EVERY == 0 {
            println!("S2 spin ticks: {}", spins);
        }
    }
    S2_SPIN_TICKS.store(spins, Ordering::SeqCst);
}

fn scenario_shared_connection_ownership() {
    let Ok(connection) = Connection::<KernelTransport>::connect("random") else {
        println!("S3 SKIP no RANDOM server");
        return;
    };
    let channel = connection.into_channel();
    println!("S3 CONNECTED");
    SHARED_CHANNEL.store(
        &channel as *const Channel as *mut Channel,
        Ordering::SeqCst,
    );
    let worker = Syscall::spawn(worker_sends_on_shared_connection as *const () as usize);
    if let Some(handle) = worker {
        Syscall::wait_future(handle);
    }
    let frame = tag_frame(S3_MAIN_SEND_TAG);
    match channel.send(&frame) {
        Ok(()) => println!("S3 MAIN_SEND=ok"),
        Err(error) => println!("S3 MAIN_SEND={}", error),
    }
    match channel.try_receive() {
        Ok(Some(message)) => {
            let mut bytes = [0u8; core::mem::size_of::<usize>()];
            bytes.copy_from_slice(&message.data()[..core::mem::size_of::<usize>()]);
            let value = usize::from_ne_bytes(bytes);
            if value == S3_WORKER_SEND_TAG {
                println!(
                    "S3 CLIENT_MAILBOX_FIRST={} worker_message_misrouted_not_rejected",
                    S3_WORKER_SEND_TAG
                );
            } else {
                println!("S3 CLIENT_MAILBOX_FIRST={}", value);
            }
        }
        Ok(None) | Err(_) => println!("S3 CLIENT_MAILBOX_EMPTY"),
    }
    drop(channel);
}

fn tag_frame(tag: usize) -> [u8; system::ipc::MESSAGE_PAYLOAD_BYTES] {
    let mut frame = [0u8; system::ipc::MESSAGE_PAYLOAD_BYTES];
    frame[..core::mem::size_of::<usize>()].copy_from_slice(&tag.to_ne_bytes());
    frame
}

fn worker_sends_on_shared_connection() {
    let shared = SHARED_CHANNEL.load(Ordering::SeqCst);
    if shared.is_null() {
        println!("S3 WORKER_NO_CONNECTION");
        return;
    }
    let channel = unsafe { &*shared };
    let frame = tag_frame(S3_WORKER_SEND_TAG);
    match channel.send(&frame) {
        Ok(()) => println!("S3 WORKER_SEND=ok"),
        Err(error) => println!("S3 WORKER_SEND={}", error),
    }
}

fn scenario_worker_exit_status() {
    let Some(worker) = Syscall::spawn(status_worker as *const () as usize) else {
        println!("S5 SKIP cannot spawn");
        return;
    };
    match Syscall::wait_for_exit_status(worker) {
        Ok(status) => println!("S5 WORKER_EXIT={:?}", status),
        Err(error) => println!("S5 WORKER_EXIT_ERROR={:?}", error),
    }
}

fn status_worker() {}

fn scenario_image_lifetime_hazard() {
    println!("S4 SPAWN worker that outlives main without join");
    Syscall::spawn(worker_outliving_main as *const () as usize);
    println!("S4 MAIN_EXITING");
}

fn worker_outliving_main() {
    for lap in 1..=S4_WORKER_LAPS {
        println!("S4 WORKER_ALIVE {}", lap);
        Syscall::sleep(S4_SLEEP_MS);
    }
    println!("S4 WORKER_DONE");
}

fn increment_shared_counter(worker: char) {
    for step in 1..=INCREMENTS_PER_WORKER {
        SHARED_COUNTER.fetch_add(1, Ordering::SeqCst);
        if step % PROGRESS_EVERY == 0 {
            println!(
                "S1 WORKER {} AT {} COUNTER {}",
                worker,
                step,
                SHARED_COUNTER.load(Ordering::SeqCst)
            );
        }
        if step % YIELD_EVERY == 0 {
            Syscall::task_yield();
        }
    }
}
