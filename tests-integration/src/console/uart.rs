use std::ffi::OsString;
use std::io::Write;
use std::process::Child;

use crate::control::QemuControl;
use crate::output::{self, SharedOutput};

use super::OutputChannel;
use super::keys::{self, Delivery, InjectError, KeyInjector};

pub struct UartStdio;

impl OutputChannel for UartStdio {
    fn qemu_args(&self) -> Vec<OsString> {
        ["-parallel", "none"].into_iter().map(OsString::from).collect()
    }

    fn start(&self, child: &mut Child, sink: SharedOutput) {
        if let Some(stdout) = child.stdout.take() {
            output::spawn_crlf_normalizing_reader(stdout, sink);
        }
    }
}

pub struct UartKeys {
    stdin: Option<Box<dyn Write + Send>>,
}

impl UartKeys {
    pub fn new() -> UartKeys {
        UartKeys { stdin: None }
    }
}

impl Default for UartKeys {
    fn default() -> Self {
        UartKeys::new()
    }
}

impl KeyInjector for UartKeys {
    fn qemu_args(&self) -> Vec<OsString> {
        Vec::new()
    }

    fn wants_stdin(&self) -> bool {
        true
    }

    fn attach_stdin(&mut self, stdin: Box<dyn Write + Send>) {
        self.stdin = Some(stdin);
    }

    fn inject(&mut self, _control: &mut QemuControl, c: char) -> Result<(), InjectError> {
        let bytes = keys::encode_input_char(c).ok_or(InjectError::Unmappable { c })?;
        let stdin = self
            .stdin
            .as_mut()
            .ok_or(InjectError::StdinMissing { c })?;
        stdin
            .write_all(&bytes)
            .and_then(|_| stdin.flush())
            .map_err(|err| InjectError::StdinWrite { c, err })
    }

    fn delivery(&self) -> Delivery {
        Delivery::Direct
    }
}

#[cfg(test)]
mod tests {
    use super::{Delivery, InjectError, KeyInjector, UartKeys, UartStdio};
    use super::OutputChannel;
    use crate::control::QemuControl;
    use crate::output::SharedOutput;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    const CAT_ECHO_CAP: Duration = Duration::from_secs(10);

    fn control() -> QemuControl {
        QemuControl::new(PathBuf::from("absent-monitor.sock"))
    }

    #[test]
    fn the_uart_stdio_channel_disables_parallel_but_never_the_serial() {
        let args: Vec<String> = UartStdio
            .qemu_args()
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-parallel", "none"]);
    }

    #[test]
    fn the_uart_injector_is_direct_and_claims_the_stdin() {
        let keys = UartKeys::new();
        assert!(matches!(keys.delivery(), Delivery::Direct));
        assert!(keys.wants_stdin());
    }

    #[test]
    fn injecting_without_an_attached_stdin_fails_naming_the_character() {
        let mut keys = UartKeys::new();
        let mut control = control();
        let err = keys.inject(&mut control, 'a').unwrap_err();
        assert!(matches!(err, InjectError::StdinMissing { c: 'a' }));
        let message = err.to_string();
        assert!(message.contains("stdin"), "{message}");
    }

    #[test]
    fn a_cat_backed_child_proves_the_stdin_and_stdout_paths_in_order() {
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("cat must spawn");
        let sink = SharedOutput::new();
        UartStdio.start(&mut child, sink.clone());
        let stdin = child.stdin.take().expect("cat must have a stdin");
        let mut keys = UartKeys::new();
        keys.attach_stdin(Box::new(stdin));
        let mut control = control();
        for c in [
            'h',
            'i',
            '\n',
            input_protocol::wire::KEY_ARROW_UP,
            input_protocol::wire::KEY_ARROW_LEFT,
        ] {
            keys.inject(&mut control, c).expect("inject into cat");
        }
        let expected = "hi\n\u{1b}[A\u{1b}[D";
        let deadline = Instant::now() + CAT_ECHO_CAP;
        loop {
            let content = sink.snapshot_from(0);
            if content == expected {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "cat never echoed the encodings in order; got {content:?}, want {expected:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}
