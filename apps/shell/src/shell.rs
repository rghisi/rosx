use usrlib::{print, println};
use usrlib::exit::ExitStatus;
use usrlib::handle::UserFutureHandle;
use usrlib::ipc::{Connection, Frame, KernelTransport, Message, ipc_connect_class, ipc_send_value};
use usrlib::syscall::Syscall;
use system::ipc::MESSAGE_PAYLOAD_BYTES;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use crate::command::Command;
use crate::controller::{self, Reap};
use crate::launcher;
use crate::pipeline::{self, PipelineError};
use vfs_protocol::client::{ClientError, Vfs};

static PROMPT: &str = "\x1B[32mrose>\x1B[m ";

struct SingleJob {
    name: String,
    future: UserFutureHandle,
}

struct PipelineEntry {
    launcher: Box<dyn controller::StageLauncher>,
    job: controller::PipelineJob,
}

static COMMANDS: [(&str, fn(&Command)); 5] = [
    ("ls", ls),
    ("clear", clear),
    ("rose", rose),
    ("sleep", sleep),
    ("random", random),
];

fn lookup_command(name: &str) -> Option<fn(&Command)> {
    COMMANDS
        .iter()
        .find(|(command_name, _)| *command_name == name)
        .map(|(_, handler)| *handler)
}

pub fn main() {

    println!("ROSE Shell");
    rose(&Command {
        name: String::new(),
        args: Vec::new(),
        background: false,
    });
    prompt();
    
    let mut buffer = String::new();
    let mut single_jobs: Vec<SingleJob> = Vec::new();
    let mut pipeline_jobs: Vec<PipelineEntry> = Vec::new();
    
    loop {
        let c = Syscall::read_char();
        
        if c == '\n' {
            println!();

            match pipeline::parse(&buffer) {
                Err(error) => println!("{}", pipeline_error(&error)),
                Ok(parsed) if parsed.stages.len() <= 1 => {
                    if let Some(cmd) = Command::parse(&buffer) {
                        match lookup_command(&cmd.name) {
                            Some(command) => {
                                if cmd.background {
                                    println!("Built-in runs in the foreground: {}", cmd.name);
                                }
                                command(&cmd);
                            }
                            None => {
                                if let Some(future) = launcher::run(&cmd) {
                                    println!("{} started", cmd.name);
                                    single_jobs.push(SingleJob { name: cmd.name.clone(), future });
                                }
                            }
                        }
                    }
                }
                Ok(parsed) => {
                    if let Some(builtin) = parsed
                        .stages
                        .iter()
                        .find(|stage| lookup_command(&stage.name).is_some())
                    {
                        println!("Built-in cannot be piped: {}", builtin.name);
                    } else {
                        run_pipeline(parsed, &mut pipeline_jobs);
                    }
                }
            }
            
            buffer.clear();
            reap_single_jobs(&mut single_jobs);
            reap_pipeline_jobs(&mut pipeline_jobs);
            prompt();
        } else if c == '\x08' {
            if !buffer.is_empty() {
                buffer.pop();
                print!("\x08");
            }
        } else if c == '\x03' {
            println!("^C");
            buffer.clear();
            prompt();
        } else if !input_protocol::wire::is_command_char(c) {
            print!("{}", c);
            buffer.push(c);
        }
    }
}

fn pipeline_error(error: &PipelineError) -> String {
    match error {
        PipelineError::EmptyStage => String::from("Pipeline has an empty stage"),
        PipelineError::MarkerArgument => {
            String::from("Cannot pass a stdio marker as an argument")
        }
    }
}

fn run_pipeline(parsed: pipeline::Pipeline, pipeline_jobs: &mut Vec<PipelineEntry>) {
    let Some(prepared) = launcher::prepare_all(&parsed.stages) else {
        return;
    };
    let mut kernel = launcher::KernelPipeline::new(prepared);
    if parsed.background {
        match controller::start_background(&parsed.stages, &mut kernel) {
            Ok(job) => {
                println!("{} started", job.name);
                pipeline_jobs.push(PipelineEntry {
                    launcher: Box::new(kernel),
                    job,
                });
            }
            Err(lines) => {
                for line in lines {
                    println!("{}", line);
                }
            }
        }
    } else {
        let outcome = controller::run_foreground(&parsed.stages, &mut kernel);
        for line in outcome.lines {
            println!("{}", line);
        }
    }
}

fn reap_single_jobs(jobs: &mut Vec<SingleJob>) {
    let mut index = 0;
    while index < jobs.len() {
        if Syscall::is_future_completed(jobs[index].future) {
            let job = jobs.remove(index);
            match Syscall::wait_for_exit_status(job.future) {
                Ok(status) => report_finished(&job.name, status),
                Err(error) => println!("Cannot watch {}: {}", job.name, error),
            }
        } else {
            index += 1;
        }
    }
}

fn reap_pipeline_jobs(jobs: &mut Vec<PipelineEntry>) {
    let mut index = 0;
    while index < jobs.len() {
        let finished = {
            let entry = &mut jobs[index];
            match controller::reap(&mut entry.job, entry.launcher.as_mut()) {
                Reap::Quiet => None,
                Reap::Finished { name, status } => Some((name, status)),
            }
        };
        match finished {
            Some((name, status)) => {
                jobs.remove(index);
                match status {
                    Some(status) => report_finished(&name, status),
                    None => println!("{} finished", name),
                }
            }
            None => index += 1,
        }
    }
}

fn report_finished(name: &str, status: ExitStatus) {
    match status {
        ExitStatus::Clean(0) => println!("{} finished", name),
        ExitStatus::Clean(code) => println!("{} exited with code {}", name, code),
        ExitStatus::Panicked => println!("{} panicked", name),
        ExitStatus::Interrupted => println!("{} interrupted", name),
        ExitStatus::Faulted => println!("{} faulted", name),
        ExitStatus::Unknown { reason, code } => {
            println!("{} exited with reason {} code {}", name, reason, code)
        }
    }
}

fn prompt() {
    print!("{}", PROMPT);
}

fn rose(_cmd: &Command) {
    println!("\x1B[40m\x1B[31m       _");
    println!("\x1B[40m\x1B[31m     _( )_");
    println!("\x1B[40m\x1B[31m    (_(%)_)    \x1B[32m_");
    println!("\x1B[40m\x1B[31m      (_)\x1B[32m     (_)");
    println!("\x1B[40m\x1B[32m        |    _//");
    println!("\x1B[40m\x1B[32m         \\  //");
    println!("\x1B[40m\x1B[32m          \\//");
    println!("\x1B[40m\x1B[32m           |");
}

fn clear(_cmd: &Command) {
    print!("\x1B[2J\x1B[H");
}

fn ls(cmd: &Command) {
    match cmd.args.first() {
        None => {
            COMMANDS.iter().for_each(|(command, _)| print!("{}\t", command));
            println!();
            list_through(|vfs| vfs.list("/"));
        }
        Some(path) => list_through(|vfs| vfs.list(path.as_str())),
    }
}

fn list_through(request: impl Fn(&Vfs) -> Result<Vec<String>, ClientError>) {
    match Vfs::connect() {
        Ok(vfs) => {
            match request(&vfs) {
                Ok(names) => {
                    if !names.is_empty() {
                        names.iter().for_each(|name| print!("{}\t", name));
                        println!();
                    }
                }
                Err(error) => println!("Cannot list files: {:?}", error),
            }
            vfs.disconnect();
        }
        Err(error) => println!("No filesystem: {:?}", error),
    }
}

fn sleep(_cmd: &Command) {
    Syscall::sleep(1000);
}

fn random(_cmd: &Command) {
    let stale_probe = ipc_connect_class("random").ok();
    if let Some(connection) = stale_probe {
        Syscall::ipc_disconnect(connection);
    }
    for _ in 1..260 {
        let Ok(connection) = Connection::<KernelTransport>::connect("random") else {
            println!("Connection failed");
            continue;
        };
        match connection.call(&value_frame(123456)) {
            Ok(reply) => {
                println!("RANDOM Value requested");
                println!("RANDOM Value: {}", value_of(&reply));
            }
            Err(error) => println!("RANDOM Value not received: {error}"),
        }
    }
    if stale_probe.is_some() {
        if let Some(stale) = stale_probe {
            match ipc_send_value(stale, 0) {
                Err(_) => println!("RANDOM Stale rejected"),
                Ok(()) => println!("RANDOM Stale accepted"),
            }
        }
        let Ok(fresh) = Connection::<KernelTransport>::connect("random") else {
            println!("Connection failed");
            return;
        };
        match fresh.call(&value_frame(123456)) {
            Ok(reply) => println!("RANDOM Fresh value: {}", value_of(&reply)),
            Err(error) => println!("RANDOM Value not received: {error}"),
        }
    }
}

fn value_frame(value: usize) -> Frame {
    let mut frame = [0u8; MESSAGE_PAYLOAD_BYTES];
    frame[..core::mem::size_of::<usize>()].copy_from_slice(&value.to_ne_bytes());
    frame
}

fn value_of(reply: &Message) -> usize {
    let mut bytes = [0u8; core::mem::size_of::<usize>()];
    bytes.copy_from_slice(&reply.data()[..core::mem::size_of::<usize>()]);
    usize::from_ne_bytes(bytes)
}
