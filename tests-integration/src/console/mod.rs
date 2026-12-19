use std::ffi::OsString;
use std::process::Child;

use crate::output::{self, SharedOutput};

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
}

impl Console {
    pub fn new(output: Box<dyn OutputChannel>) -> Console {
        Console { output }
    }

    pub fn output(&self) -> &dyn OutputChannel {
        &*self.output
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
