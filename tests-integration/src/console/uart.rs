use std::ffi::OsString;
use std::io::Write;
use std::process::Child;

use crate::control::QemuControl;
use crate::output::{self, SharedOutput};

use super::OutputChannel;
use super::keys::{Delivery, InjectError, KeyInjector};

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

    fn encode(c: char) -> Option<Vec<u8>> {
        match c {
            input_protocol::wire::KEY_ESCAPE => Some(vec![0x1b]),
            input_protocol::wire::KEY_ARROW_UP => Some(vec![0x1b, b'[', b'A']),
            input_protocol::wire::KEY_ARROW_DOWN => Some(vec![0x1b, b'[', b'B']),
            input_protocol::wire::KEY_ARROW_RIGHT => Some(vec![0x1b, b'[', b'C']),
            input_protocol::wire::KEY_ARROW_LEFT => Some(vec![0x1b, b'[', b'D']),
            c if c < '\x7f' => Some(vec![c as u8]),
            _ => None,
        }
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
        let bytes = UartKeys::encode(c).ok_or(InjectError::Unmappable { c })?;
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
    use riscv_generic::ansi_input::AnsiInput;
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
    fn every_encoding_round_trips_through_the_guest_decoder() {
        let chars = [
            'a', 'Z', '0', ' ', '~', '\n', '\x08', '\x03', '\x1b',
            input_protocol::wire::KEY_ARROW_UP,
            input_protocol::wire::KEY_ARROW_DOWN,
            input_protocol::wire::KEY_ARROW_RIGHT,
            input_protocol::wire::KEY_ARROW_LEFT,
        ];
        for c in chars {
            let bytes = UartKeys::encode(c).unwrap_or_else(|| panic!("{c:?} must encode"));
            let mut decoder = AnsiInput::new();
            let mut decoded = Vec::new();
            for byte in &bytes {
                if let Some(char) = decoder.push(*byte) {
                    decoded.push(char);
                }
            }
            if c == '\x1b' {
                assert!(decoded.is_empty(), "a lone ESC stays pending: {decoded:?}");
                assert_eq!(decoder.take_pending_escape(), Some(c));
            } else {
                assert_eq!(decoded, vec![c], "encoding of {c:?} decoded to {decoded:?}");
            }
        }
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
