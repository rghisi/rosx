#![no_std]

extern crate alloc;

mod plan;

use alloc::string::String;
use alloc::vec::Vec;
use crate::plan::{conf_lines, parse_program, parse_step, Program, Step, MAX_CONF_BYTES};
use system::rom::RomImage;
use usrlib::handle::UserFutureHandle;
use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::ipc::ipc_connect_class;
use usrlib::println;
use usrlib::rom::RomView;
use usrlib::syscall::Syscall;
use vfs_protocol::client::Vfs;
use vfs_protocol::wire::{MODE_CREATE, MODE_WRITE};

const PROBE_ATTEMPTS: usize = 100;
const PROBE_DELAY_MS: u64 = 100;
const EXITED_TAG: u32 = 1;

enum Image<'a> {
    Rom(&'a [u8]),
    Owned(Vec<u8>),
}

impl Image<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Image::Rom(bytes) => bytes,
            Image::Owned(bytes) => bytes,
        }
    }
}

const SPEC: Spec = Spec {
    name: "init",
    summary: "runs the boot plan from the ROM: starts the services and the shell; started by the kernel, do not run by hand",
    usage: &["init <config>"],
    commands: &[
        Command {
            name: "service",
            usage: "<program> <probe>",
            summary: "launch the program, then retry its IPC probe until the service binds or the probe budget runs out",
        },
        Command {
            name: "run",
            usage: "<program> [args...]",
            summary: "launch the program and wait for it to finish before the next step",
        },
        Command {
            name: "handoff",
            usage: "<program> [args...]",
            summary: "launch the program and end the plan; a failed hand-off falls through to the next step",
        },
        Command {
            name: "conf",
            usage: "<rom:<name>|/path>",
            summary: "run the file as more steps with the same grammar",
        },
        Command {
            name: "mkdir",
            usage: "<path>",
            summary: "create the directory on the mounted volume",
        },
        Command {
            name: "copy",
            usage: "rom:<name> <path>",
            summary: "write the ROM entry to the path on the mounted volume",
        },
    ],
    examples: &[
        "service rom:vfsd VFS",
        "run rom:mount ram /",
        "handoff rom:shell",
        "conf rom:unpack.recipe",
        "mkdir /bin",
        "copy rom:shell /bin/shell",
    ],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let Ok(view) = RomView::map() else {
        println!("[INIT] no ROM mapping");
        return;
    };
    run_plan(&view);
    let _ = view.release();
}

fn run_plan(view: &RomView) {
    let Ok(rom) = RomImage::parse(view.image()) else {
        println!("[INIT] no usable ROM image");
        return;
    };
    let arguments = usrlib::args();
    let Some(config) = arguments.get(1) else {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    };
    println!("[INIT] boot config {config}");
    if !run_conf(&rom, config) {
        println!("[INIT] plan exhausted without a successful hand-off");
    }
}

fn run_steps<'a>(
    rom: &RomImage<'_>,
    origin: &str,
    steps: impl Iterator<Item = (usize, &'a str)>,
) -> bool {
    for (number, line) in steps {
        match parse_step(line) {
            Err(error) => {
                println!("[INIT] {origin}:{number} malformed step {line:?}: {error:?}")
            }
            Ok(step) => {
                if run_one_step(rom, &step) {
                    return true;
                }
            }
        }
    }
    false
}

fn run_one_step(rom: &RomImage<'_>, step: &Step<'_>) -> bool {
    match step {
        Step::Service { name, probe } => {
            start_service(rom, name, probe);
            false
        }
        Step::Run { name, arguments } => {
            run_tool(rom, name, arguments);
            false
        }
        Step::Conf { path } => run_conf(rom, path),
        Step::Mkdir { path } => {
            make_directory(path);
            false
        }
        Step::Copy { source, destination } => {
            copy_from_rom(rom, source, destination);
            false
        }
        Step::Handoff { name, arguments } => hand_off(rom, name, arguments),
    }
}

fn run_conf(rom: &RomImage<'_>, token: &str) -> bool {
    match parse_program(token) {
        Some(Program::Rom(name)) => run_rom_conf(rom, token, name),
        _ => run_vfs_conf(rom, token),
    }
}

fn run_rom_conf(rom: &RomImage<'_>, token: &str, name: &str) -> bool {
    let Some(bytes) = usrlib::rom::find(rom, name) else {
        println!("[INIT] {token} not available");
        return false;
    };
    let Ok(text) = core::str::from_utf8(bytes) else {
        println!("[INIT] {token} is not text");
        return false;
    };
    run_steps(rom, token, conf_lines(text))
}

fn make_directory(path: &str) {
    let Ok(vfs) = Vfs::connect() else {
        println!("[INIT] mkdir {path} no filesystem service");
        return;
    };
    if let Err(error) = vfs.mkdir(path) {
        println!("[INIT] mkdir {path} failed: {error:?}");
    }
    vfs.disconnect();
}

fn copy_from_rom(rom: &RomImage<'_>, source: &str, destination: &str) {
    let Some(Program::Rom(name)) = parse_program(source) else {
        println!("[INIT] copy {source} is not a ROM entry");
        return;
    };
    let Some(bytes) = usrlib::rom::find(rom, name) else {
        println!("[INIT] copy {source} not available");
        return;
    };
    let Ok(vfs) = Vfs::connect() else {
        println!("[INIT] copy {destination} no filesystem service");
        return;
    };
    match vfs.open(destination, MODE_CREATE | MODE_WRITE) {
        Ok(mut file) => {
            if let Err(error) = file.write(bytes) {
                println!("[INIT] copy {destination} write failed: {error:?}");
            }
            if let Err(error) = file.close() {
                println!("[INIT] copy {destination} close failed: {error:?}");
            }
        }
        Err(error) => println!("[INIT] copy {destination} cannot create: {error:?}"),
    }
    vfs.disconnect();
}

fn run_vfs_conf(rom: &RomImage<'_>, path: &str) -> bool {
    let Ok(vfs) = Vfs::connect() else {
        println!("[INIT] {path} not available");
        return false;
    };
    let Ok(entity) = vfs.stat(path) else {
        println!("[INIT] {path} not available");
        vfs.disconnect();
        return false;
    };
    if entity.size > MAX_CONF_BYTES as u64 {
        println!("[INIT] {path} too large");
        vfs.disconnect();
        return false;
    }
    let bytes = match vfs.read_whole(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("[INIT] {path} cannot read: {error:?}");
            vfs.disconnect();
            return false;
        }
    };
    vfs.disconnect();
    let Ok(text) = core::str::from_utf8(&bytes) else {
        println!("[INIT] {path} is not text");
        return false;
    };
    run_steps(rom, path, conf_lines(text))
}

fn program_image<'a>(rom: &RomImage<'a>, token: &str) -> Option<Image<'a>> {
    match parse_program(token) {
        Some(Program::Rom(name)) | Some(Program::ImplicitRom(name)) => {
            usrlib::rom::find(rom, name).map(Image::Rom)
        }
        Some(Program::Vfs(path)) => read_from_vfs(path).map(Image::Owned),
        None => None,
    }
}

fn read_from_vfs(path: &str) -> Option<Vec<u8>> {
    let Ok(vfs) = Vfs::connect() else {
        println!("[INIT] {path} no filesystem service");
        return None;
    };
    let image = vfs.read_whole(path);
    vfs.disconnect();
    match image {
        Ok(image) => Some(image),
        Err(error) => {
            println!("[INIT] {path} cannot read: {error:?}");
            None
        }
    }
}

fn start_service(rom: &RomImage<'_>, token: &str, probe: &str) {
    let Some(image) = program_image(rom, token) else {
        println!("[INIT] {token} not available");
        return;
    };
    println!("[INIT] starting {token}");
    let Some(completion) = Syscall::load_with_args(image.bytes(), &argv(token, &[])) else {
        println!("[INIT] {token} cannot launch");
        return;
    };
    await_service(probe, completion);
}

fn watch_exit(completion: UserFutureHandle) -> Option<UserFutureHandle> {
    let watch = Syscall::waitset_create().ok()?;
    if Syscall::waitset_attach(watch, completion, EXITED_TAG).is_err() {
        Syscall::waitset_drop(watch);
        return None;
    }
    Some(watch)
}

fn exited(watch: Option<UserFutureHandle>) -> bool {
    watch.is_some_and(|set| Syscall::is_future_completed(set))
}

fn close_watch(watch: Option<UserFutureHandle>) {
    if let Some(set) = watch {
        Syscall::waitset_drop(set);
    }
}

fn await_service(probe: &str, completion: UserFutureHandle) {
    let watch = watch_exit(completion);
    for _ in 0..PROBE_ATTEMPTS {
        if probe_ready(probe) {
            println!("[INIT] {probe} ready");
            return;
        }
        Syscall::sleep(PROBE_DELAY_MS);
        if exited(watch) {
            close_watch(watch);
            println!("[INIT] {probe} service exited before ready");
            return;
        }
    }
    close_watch(watch);
    println!("[INIT] {probe} not ready");
}

fn probe_ready(probe: &str) -> bool {
    if probe.contains('/') {
        let Ok(connection) = Syscall::ipc_connect(probe) else {
            return false;
        };
        Syscall::ipc_disconnect(connection);
        return true;
    }
    let Ok(connection) = ipc_connect_class(probe) else {
        return false;
    };
    Syscall::ipc_disconnect(connection);
    true
}

fn run_tool(rom: &RomImage<'_>, token: &str, arguments: &[&str]) {
    let Some(image) = program_image(rom, token) else {
        println!("[INIT] {token} not available");
        return;
    };
    println!("[INIT] running {token}");
    match Syscall::load_with_args(image.bytes(), &argv(token, arguments)) {
        Some(future) => Syscall::wait_future(future),
        None => println!("[INIT] {token} cannot launch"),
    }
}

fn hand_off(rom: &RomImage<'_>, token: &str, arguments: &[&str]) -> bool {
    let Some(image) = program_image(rom, token) else {
        println!("[INIT] hand-off {token} unavailable");
        return false;
    };
    match Syscall::load_with_args(image.bytes(), &argv(token, arguments)) {
        Some(_) => {
            println!("[INIT] handing over to {token}");
            true
        }
        None => {
            println!("[INIT] {token} cannot launch");
            false
        }
    }
}

fn argv(token: &str, arguments: &[&str]) -> Vec<String> {
    let label = parse_program(token)
        .map(|program| program.name())
        .unwrap_or(token);
    let mut argv: Vec<String> = Vec::with_capacity(arguments.len() + 1);
    argv.push(String::from(label));
    argv.extend(arguments.iter().map(|argument| String::from(*argument)));
    argv
}
