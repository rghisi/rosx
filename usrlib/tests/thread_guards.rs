use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const NOT_SEND: &str =
    "pub fn moves_between_tasks(c: usrlib::ipc::Connection) { std::thread::spawn(move || drop(c)); }";
const NOT_SYNC: &str =
    "pub fn shared_between_tasks(c: &usrlib::ipc::Connection) { std::thread::spawn(move || drop(c)); }";
const CHANNEL_NOT_SEND: &str =
    "pub fn moves_channel_between_tasks(c: usrlib::ipc::Channel) { std::thread::spawn(move || drop(c)); }";
const CHANNEL_NOT_SYNC: &str =
    "pub fn shares_channel_between_tasks(c: &usrlib::ipc::Channel) { std::thread::spawn(move || drop(c)); }";
const SERVICE_NOT_SEND: &str =
    "pub fn moves_service_between_tasks(s: usrlib::ipc::Service) { std::thread::spawn(move || drop(s)); }";
const SERVICE_NOT_SYNC: &str =
    "pub fn shares_service_between_tasks(s: &usrlib::ipc::Service) { std::thread::spawn(move || drop(s)); }";
const EVENT_SOURCE_NOT_SEND: &str =
    "pub fn moves_event_source_between_tasks(s: usrlib::ipc::EventSource) { std::thread::spawn(move || drop(s)); }";
const EVENT_SOURCE_NOT_SYNC: &str =
    "pub fn shares_event_source_between_tasks(s: &usrlib::ipc::EventSource) { std::thread::spawn(move || drop(s)); }";
const POSITIVE_CONTROL: &str = "pub fn control(c: usrlib::ipc::Connection) { drop(c); }";
const PEER_MOVES: &str =
    "pub fn peer_moves_between_tasks(p: usrlib::ipc::Peer) { std::thread::spawn(move || drop(p)); }";
const PEER_SHARED: &str =
    "pub fn peer_shared_between_tasks(p: &'static usrlib::ipc::Peer) { std::thread::spawn(move || drop(p)); }";

fn usrlib_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn scratch_root() -> PathBuf {
    usrlib_directory()
        .parent()
        .unwrap()
        .join("target")
        .join("thread-guards")
}

fn check_snippet(name: &str, snippet: &str) -> Output {
    let crate_directory = scratch_root().join(name);
    fs::create_dir_all(crate_directory.join("src")).unwrap();
    fs::write(
        crate_directory.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[dependencies]\nusrlib = {{ path = {:?} }}\n\n[workspace]\n",
            usrlib_directory()
        ),
    )
    .unwrap();
    fs::write(crate_directory.join("src").join("lib.rs"), format!("{snippet}\n")).unwrap();
    Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .arg("check")
        .arg("--offline")
        .current_dir(&crate_directory)
        .env("CARGO_TARGET_DIR", scratch_root().join("target"))
        .output()
        .expect("failed to spawn cargo check")
}

fn assert_rejected_as_not_thread_movable(name: &str, snippet: &str) {
    let output = check_snippet(name, snippet);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "{name} compiled but must be rejected:\n{stderr}"
    );
    assert!(
        stderr.contains("between threads safely"),
        "{name} failed, but not for the thread-boundary reason:\n{stderr}"
    );
}

#[test]
fn a_connection_cannot_move_between_tasks() {
    assert_rejected_as_not_thread_movable("not_send", NOT_SEND);
}

#[test]
fn a_connection_cannot_be_shared_between_tasks() {
    assert_rejected_as_not_thread_movable("not_sync", NOT_SYNC);
}

#[test]
fn a_channel_cannot_move_between_tasks() {
    assert_rejected_as_not_thread_movable("channel_not_send", CHANNEL_NOT_SEND);
}

#[test]
fn a_channel_cannot_be_shared_between_tasks() {
    assert_rejected_as_not_thread_movable("channel_not_sync", CHANNEL_NOT_SYNC);
}

#[test]
fn a_service_cannot_move_between_tasks() {
    assert_rejected_as_not_thread_movable("service_not_send", SERVICE_NOT_SEND);
}

#[test]
fn a_service_cannot_be_shared_between_tasks() {
    assert_rejected_as_not_thread_movable("service_not_sync", SERVICE_NOT_SYNC);
}

#[test]
fn an_event_source_cannot_move_between_tasks() {
    assert_rejected_as_not_thread_movable("event_source_not_send", EVENT_SOURCE_NOT_SEND);
}

#[test]
fn an_event_source_cannot_be_shared_between_tasks() {
    assert_rejected_as_not_thread_movable("event_source_not_sync", EVENT_SOURCE_NOT_SYNC);
}

#[test]
fn the_positive_control_compiles() {
    let output = check_snippet("positive_control", POSITIVE_CONTROL);
    assert!(
        output.status.success(),
        "positive control must compile, so the negative probes are meaningful:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_peer_can_move_between_tasks() {
    let output = check_snippet("peer_moves", PEER_MOVES);
    assert!(
        output.status.success(),
        "Peer must be Send so any non-client task can send towards the client:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_peer_can_be_shared_between_tasks() {
    let output = check_snippet("peer_shared", PEER_SHARED);
    assert!(
        output.status.success(),
        "Peer must be Sync so any non-client task can send towards the client:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
