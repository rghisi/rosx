use std::ffi::OsString;
use std::io::Write;
use std::process::Child;
use std::sync::{Arc, Mutex};

use crate::output::{self, SharedOutput};

use io::ConsoleIo;
use keys::{KeyInjector, MonitorSendkey};
use sio::{SioKeys, SioStdio};
use uart::{UartKeys, UartStdio};

pub mod io;
pub mod keys;
pub mod sio;
pub mod uart;

pub trait OutputChannel {
    fn qemu_args(&self) -> Vec<OsString>;
    fn wants_stdout(&self) -> bool {
        true
    }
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

    pub fn for_arch(arch: &str) -> Console {
        match arch {
            "x86_64" | "x86_64-mmu" | "x86_32" => Console::new(
                Box::new(DebugconStdout),
                Box::new(MonitorSendkey),
            ),
            "riscv64" | "riscv32" => Console::new(Box::new(UartStdio), Box::new(UartKeys::new())),
            "psx" => {
                let port = sio::port_from_env();
                let link = Arc::new(Mutex::new(None));
                Console::new(
                    Box::new(SioStdio::new(port, link.clone())),
                    Box::new(SioKeys::new(link)),
                )
            }
            other => panic!("no test console is registered for '{other}'"),
        }
    }

    pub fn output(&self) -> &dyn OutputChannel {
        &*self.output
    }

    pub fn keys(&self) -> &dyn KeyInjector {
        &*self.keys
    }

    pub fn attach_stdin(&mut self, stdin: Box<dyn Write + Send>) {
        self.keys.attach_stdin(stdin);
    }

    pub fn into_io(self, output: SharedOutput, stderr_tail: Arc<Mutex<String>>) -> ConsoleIo {
        ConsoleIo::new(output, self.keys, stderr_tail)
    }
}

#[cfg(test)]
mod tests {
    use super::{Console, DebugconStdout, OutputChannel};
    use super::keys::Delivery;

    #[test]
    fn debugcon_stdout_carries_exactly_the_disable_flags() {
        let args: Vec<String> = DebugconStdout
            .qemu_args()
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-serial", "none", "-parallel", "none"]);
    }

    #[test]
    fn every_x86_arch_selects_the_debugcon_and_monitor_console() {
        for arch in ["x86_64", "x86_64-mmu", "x86_32"] {
            let console = Console::for_arch(arch);
            let args: Vec<String> = console
                .output()
                .qemu_args()
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert_eq!(args, ["-serial", "none", "-parallel", "none"]);
            assert!(matches!(
                console.keys().delivery(),
                Delivery::Acked {
                    attempts: 3,
                    ..
                }
            ));
        }
    }

    #[test]
    fn both_riscv_arches_select_the_uart_console_with_direct_delivery() {
        for arch in ["riscv64", "riscv32"] {
            let console = Console::for_arch(arch);
            let args: Vec<String> = console
                .output()
                .qemu_args()
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            assert_eq!(args, ["-parallel", "none"]);
            assert!(matches!(console.keys().delivery(), Delivery::Direct));
            assert!(console.keys().wants_stdin());
        }
    }

    #[test]
    #[should_panic(expected = "no test console is registered for 'm68k'")]
    fn an_unregistered_arch_panics_naming_the_arch() {
        Console::for_arch("m68k");
    }
}
