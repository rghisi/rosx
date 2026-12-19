use std::ffi::OsString;
use std::process::Child;
use std::sync::{Arc, Mutex};

use crate::output::{self, SharedOutput};

use io::ConsoleIo;
use keys::KeyInjector;

pub mod io;
pub mod keys;

pub trait OutputChannel {
    fn qemu_args(&self) -> Vec<OsString>;
    fn start(&self, child: &mut Child, sink: SharedOutput);
}

pub struct DebugconStdout;

impl OutputChannel for DebugconStdout {
    fn qemu_args(&self) -> Vec<OsString> {
        ["-serial", "none", "-parallel", "none"]
            .into_iter()
            .map(OsString::from)
            .collect()
    }

    fn start(&self, child: &mut Child, sink: SharedOutput) {
        if let Some(stdout) = child.stdout.take() {
            output::spawn_reader(stdout, sink);
        }
    }
}

pub struct Console {
    output: Box<dyn OutputChannel>,
    keys: Box<dyn KeyInjector>,
}

impl Console {
    pub fn new(output: Box<dyn OutputChannel>, keys: Box<dyn KeyInjector>) -> Console {
        Console { output, keys }
    }

    pub fn output(&self) -> &dyn OutputChannel {
        &*self.output
    }

    pub fn keys(&self) -> &dyn KeyInjector {
        &*self.keys
    }

    pub fn into_io(self, output: SharedOutput, stderr_tail: Arc<Mutex<String>>) -> ConsoleIo {
        ConsoleIo::new(output, self.keys, stderr_tail)
    }
}

#[cfg(test)]
mod tests {
    use super::{DebugconStdout, OutputChannel};

    #[test]
    fn debugcon_stdout_carries_exactly_the_disable_flags() {
        let args: Vec<String> = DebugconStdout
            .qemu_args()
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-serial", "none", "-parallel", "none"]);
    }
}
