use crate::command::Command;
use crate::controller::{Completion, StageLauncher, Wiring};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use input_protocol::wire;
use system::args::{MAX_ARGUMENT_BYTES, MAX_ARGUMENT_COUNT};
use system::boot_disk::SEARCH_PATH;
use system::pipe::{
    KPIPED_SERVICE_NAME, PipeId, PipeReply, decode_reply, encode_close_request,
    encode_create_request, encode_marker,
};
use usrlib::exit::ExitStatus;
use usrlib::handle::UserFutureHandle;
use usrlib::ipc::Channel;
use usrlib::ipc::Connection;
use usrlib::ipc::KernelTransport;
use usrlib::ipc::Retry;
use usrlib::ipc::Selector;
use usrlib::println;
use usrlib::syscall::Syscall;
use vfs_protocol::client::{ClientError, EntityKind, Vfs, VfsFile};
use vfs_protocol::wire::VfsError;

const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
const READ_CHUNK_BYTES: usize = 4096;
const CHILD_EVENT_TAG: u32 = 0;
const CONTROL_EVENT_TAG: u32 = u32::MAX;
const KPIPED_CONNECT_ATTEMPTS: u32 = 10;

pub fn run(cmd: &Command) -> Option<UserFutureHandle> {
    let prepared = prepare_all(core::slice::from_ref(cmd))?;
    let Some(prepared) = prepared.into_iter().next() else {
        return None;
    };
    if cmd.background {
        return start_stage(&prepared, &Wiring::console());
    }
    let watcher = ControlWatcher::open();
    let handle = start_stage(&prepared, &Wiring::console());
    let Some(handle) = handle else {
        drop(watcher);
        return None;
    };
    wait_for_foreground(handle, &prepared.name, watcher);
    None
}

pub struct Prepared {
    name: String,
    args: Vec<String>,
    path: String,
    size: u64,
}

pub fn prepare_all(commands: &[Command]) -> Option<Vec<Prepared>> {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("No filesystem: {:?}", error);
            return None;
        }
    };
    let mut prepared = Vec::with_capacity(commands.len());
    for command in commands {
        match prepare_one(&vfs, command) {
            Some(entry) => prepared.push(entry),
            None => {
                vfs.disconnect();
                return None;
            }
        }
    }
    vfs.disconnect();
    Some(prepared)
}

fn prepare_one(vfs: &Vfs, command: &Command) -> Option<Prepared> {
    let located = match resolve(vfs, &command.name) {
        Ok(Some(located)) => located,
        Ok(None) => {
            println!("Unknown command: {}", command.name);
            return None;
        }
        Err(error) => {
            println!("Cannot stat {}: {:?}", command.name, error);
            return None;
        }
    };
    if located.kind == EntityKind::Directory {
        println!("Not an executable: {}", command.name);
        return None;
    }
    Some(Prepared {
        name: command.name.clone(),
        args: command.args.clone(),
        path: located.path,
        size: located.size,
    })
}

fn start_stage(prepared: &Prepared, wiring: &Wiring) -> Option<UserFutureHandle> {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("No filesystem: {:?}", error);
            return None;
        }
    };
    let mut file = match vfs.open(prepared.path.as_str(), 0) {
        Ok(file) => file,
        Err(ClientError::Vfs(VfsError::NotFound)) => {
            println!("Unknown command: {}", prepared.name);
            vfs.disconnect();
            return None;
        }
        Err(error) => {
            println!("Cannot open {}: {:?}", prepared.name, error);
            vfs.disconnect();
            return None;
        }
    };
    let image = read_whole_file(&mut file, &prepared.name, prepared.size);
    let _ = file.close();
    vfs.disconnect();
    let image = image?;
    if !image.starts_with(ELF_MAGIC) {
        println!("Not an executable: {}", prepared.name);
        return None;
    }
    let marker = marker_for(wiring);
    let argument_count = prepared.args.len() + 1 + usize::from(marker.is_some());
    if argument_count > MAX_ARGUMENT_COUNT {
        println!("Too many arguments: maximum is {}", MAX_ARGUMENT_COUNT);
        return None;
    }
    let encoded_size = prepared.name.len()
        + prepared.args.iter().map(|arg| arg.len()).sum::<usize>()
        + argument_count
        + marker.as_ref().map_or(0, |marker| marker.len());
    if encoded_size > MAX_ARGUMENT_BYTES {
        println!(
            "Arguments too large: maximum is {} bytes",
            MAX_ARGUMENT_BYTES
        );
        return None;
    }
    let mut argv = Vec::with_capacity(argument_count);
    argv.push(prepared.name.clone());
    argv.extend(prepared.args.iter().cloned());
    if let Some(marker) = marker {
        argv.push(marker);
    }
    match Syscall::load_with_args(&image, &argv) {
        Some(handle) => Some(handle),
        None => {
            println!("Cannot launch: {}", prepared.name);
            None
        }
    }
}

fn marker_for(wiring: &Wiring) -> Option<String> {
    let stdin = wiring.stdin.map(PipeId::from_raw);
    let stdout = wiring.stdout.map(PipeId::from_raw);
    if stdin.is_none() && stdout.is_none() {
        return None;
    }
    Some(encode_marker(stdin, stdout))
}

struct Located {
    path: String,
    kind: EntityKind,
    size: u64,
}

fn resolve(vfs: &Vfs, name: &str) -> Result<Option<Located>, ClientError> {
    if name.starts_with('/') {
        return match vfs.stat(name) {
            Ok(entity) => Ok(Some(Located {
                path: String::from(name),
                kind: entity.kind,
                size: entity.size,
            })),
            Err(ClientError::Vfs(VfsError::NotFound)) => Ok(None),
            Err(error) => Err(error),
        };
    }
    for directory in SEARCH_PATH {
        let path = format!("{}/{}", directory.path(), name);
        match vfs.stat(path.as_str()) {
            Ok(entity) => {
                return Ok(Some(Located {
                    path,
                    kind: entity.kind,
                    size: entity.size,
                }));
            }
            Err(ClientError::Vfs(VfsError::NotFound)) => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn read_whole_file(file: &mut VfsFile<'_>, name: &str, size: u64) -> Option<Vec<u8>> {
    let mut image: Vec<u8> = Vec::new();
    let mut staging = [0u8; READ_CHUNK_BYTES];
    while (image.len() as u64) < size {
        let wanted = (size - image.len() as u64).min(READ_CHUNK_BYTES as u64) as usize;
        match file.read(&mut staging[..wanted]) {
            Ok(0) => {
                println!("Cannot read {}: truncated image", name);
                return None;
            }
            Ok(count) => image.extend_from_slice(&staging[..count]),
            Err(error) => {
                println!("Cannot read {}: {:?}", name, error);
                return None;
            }
        }
    }
    Some(image)
}

pub struct KernelPipeline {
    prepared: Vec<Prepared>,
    handles: Vec<Option<UserFutureHandle>>,
    statuses: Vec<Option<Option<ExitStatus>>>,
    fired: Vec<bool>,
    kpiped: Option<Connection>,
    watcher: Option<ControlWatcher>,
    control_closed: bool,
    waitset_failed: bool,
}

impl KernelPipeline {
    pub fn new(prepared: Vec<Prepared>) -> Self {
        let count = prepared.len();
        Self {
            prepared,
            handles: vec![None; count],
            statuses: vec![None; count],
            fired: vec![false; count],
            kpiped: None,
            watcher: None,
            control_closed: false,
            waitset_failed: false,
        }
    }

    pub fn finish(&mut self) {
        self.close_watch();
        drop(self.kpiped.take());
    }

    fn close_watch(&mut self) {
        self.watcher = None;
    }

    fn ensure_kpiped(&mut self) -> Option<&Connection> {
        if self.kpiped.is_none() {
            self.kpiped = Some(
                Connection::<KernelTransport>::connect_path_with(
                    KPIPED_SERVICE_NAME,
                    Retry::Attempts(KPIPED_CONNECT_ATTEMPTS),
                )
                .ok()?,
            );
        }
        self.kpiped.as_ref()
    }

    fn await_by_status(&mut self) -> Completion {
        for index in 0..self.handles.len() {
            if self.handles[index].is_some() && self.statuses[index].is_none() {
                self.stage_status(index);
                return Completion::StageDone(index);
            }
        }
        Completion::StageDone(self.handles.len().saturating_sub(1))
    }

    fn wait_broke(&mut self, selector: Selector) -> Completion {
        self.waitset_failed = true;
        drop(selector);
        self.close_watch();
        self.await_by_status()
    }
}

impl Drop for KernelPipeline {
    fn drop(&mut self) {
        self.finish();
    }
}

impl StageLauncher for KernelPipeline {
    fn create_link(&mut self) -> Option<u32> {
        let connection = self.ensure_kpiped()?;
        let reply = connection.call(&encode_create_request()).ok()?;
        match decode_reply(reply.data()) {
            Some(PipeReply::Created { id }) => Some(id.raw()),
            _ => None,
        }
    }

    fn open_control(&mut self) {
        if self.watcher.is_none() && !self.control_closed {
            self.watcher = ControlWatcher::open();
        }
    }

    fn start_stage(&mut self, index: usize, wiring: Wiring) -> Option<()> {
        let handle = start_stage(&self.prepared[index], &wiring)?;
        self.handles[index] = Some(handle);
        Some(())
    }

    fn kill_stage(&mut self, index: usize) {
        if let Some(Some(handle)) = self.handles.get(index).copied() {
            let _ = Syscall::kill(handle);
        }
    }

    fn close_link(&mut self, link: u32, end: u8) {
        if let Some(connection) = &self.kpiped {
            let request = encode_close_request(PipeId::from_raw(link), end);
            let _ = connection.notify(&request);
        }
    }

    fn await_completion(&mut self) -> Completion {
        if self.waitset_failed {
            return self.await_by_status();
        }
        if self.watcher.is_none() && !self.control_closed {
            match ControlWatcher::open() {
                Some(watcher) => self.watcher = Some(watcher),
                None => {
                    self.waitset_failed = true;
                    return self.await_by_status();
                }
            }
        }
        let Ok(mut selector) = Selector::new() else {
            self.waitset_failed = true;
            self.close_watch();
            return self.await_by_status();
        };
        let control_attached = match self.watcher.as_ref() {
            Some(watcher) => selector
                .add_receive(&watcher.channel, CONTROL_EVENT_TAG)
                .is_ok(),
            None => true,
        };
        if !control_attached {
            return self.wait_broke(selector);
        }
        let mut children_attached = true;
        for index in 0..self.handles.len() {
            if self.fired[index] {
                continue;
            }
            if let Some(handle) = self.handles[index] {
                if selector.add_future(handle, index as u32).is_err() {
                    children_attached = false;
                    break;
                }
            }
        }
        if !children_attached {
            return self.wait_broke(selector);
        }
        loop {
            match selector.wait() {
                Ok(CONTROL_EVENT_TAG) => {
                    let is_interrupt = self
                        .watcher
                        .as_ref()
                        .and_then(|watcher| watcher.channel.receive().ok())
                        .is_some_and(|message| {
                            wire::frame_tag(message.data()) == wire::TAG_CONTROL
                        });
                    if is_interrupt {
                        self.control_closed = true;
                        self.watcher = None;
                        return Completion::Interrupted;
                    }
                }
                Ok(tag) => {
                    let index = tag as usize;
                    if index < self.fired.len() {
                        self.fired[index] = true;
                    }
                    return Completion::StageDone(index);
                }
                Err(_) => return self.wait_broke(selector),
            }
        }
    }

    fn stage_status(&mut self, index: usize) -> Option<ExitStatus> {
        if let Some(cached) = self.statuses[index] {
            return cached;
        }
        let result = match self.handles[index] {
            Some(handle) => match Syscall::wait_for_exit_status(handle) {
                Ok(status) => Some(status),
                Err(error) => {
                    println!("Cannot watch {}: {}", self.prepared[index].name, error);
                    None
                }
            },
            None => None,
        };
        self.statuses[index] = Some(result);
        result
    }

    fn stage_completed(&mut self, index: usize) -> bool {
        self.handles[index].is_some_and(|handle| Syscall::is_future_completed(handle))
    }
}

struct ControlWatcher {
    channel: Channel,
}

impl ControlWatcher {
    fn open() -> Option<ControlWatcher> {
        let channel = Connection::<KernelTransport>::connect_path(wire::SERVICE_NAME_INPUTD)
            .ok()?
            .into_channel();
        if channel.send(&wire::encode_watch()).is_err() {
            return None;
        }
        Some(ControlWatcher { channel })
    }
}

impl Drop for ControlWatcher {
    fn drop(&mut self) {
        let _ = self.channel.send(&wire::encode_unwatch());
    }
}

fn wait_for_foreground(child: UserFutureHandle, name: &str, watcher: Option<ControlWatcher>) {
    let Some(watcher) = watcher else {
        report_wait(child, name);
        return;
    };
    let Ok(mut selector) = Selector::new() else {
        drop(watcher);
        report_wait(child, name);
        return;
    };
    if selector
        .add_receive(&watcher.channel, CONTROL_EVENT_TAG)
        .is_err()
        || selector.add_future(child, CHILD_EVENT_TAG).is_err()
    {
        drop(selector);
        drop(watcher);
        report_wait(child, name);
        return;
    }
    loop {
        match selector.wait() {
            Ok(tag) if tag == CHILD_EVENT_TAG => break,
            Ok(_) => {
                let is_interrupt = watcher
                    .channel
                    .receive()
                    .map(|message| wire::frame_tag(message.data()) == wire::TAG_CONTROL)
                    .unwrap_or(false);
                if is_interrupt {
                    println!("^C");
                    let _ = Syscall::kill(child);
                }
            }
            Err(_) => break,
        }
    }
    drop(selector);
    drop(watcher);
    report_wait(child, name);
}

fn report_wait(child: UserFutureHandle, name: &str) {
    match Syscall::wait_for_exit_status(child) {
        Ok(status) => report_exit(name, status),
        Err(error) => println!("Cannot watch {}: {}", name, error),
    }
}

fn report_exit(name: &str, status: ExitStatus) {
    match status {
        ExitStatus::Clean(0) => {}
        ExitStatus::Clean(code) => println!("{} exited with code {}", name, code),
        ExitStatus::Panicked => println!("{} panicked", name),
        ExitStatus::Interrupted => {}
        ExitStatus::Unknown { reason, code } => {
            println!("{} exited with reason {} code {}", name, reason, code)
        }
    }
}
