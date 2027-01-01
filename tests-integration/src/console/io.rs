use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::control::QemuControl;
use crate::output::{strip_ansi, SharedOutput};

use super::keys::{Delivery, KeyInjector};

pub struct ConsoleIo {
    output: SharedOutput,
    keys: Box<dyn KeyInjector>,
    stderr_tail: Arc<Mutex<String>>,
}

fn wait_log_path() -> Option<PathBuf> {
    std::env::var_os("ROSX_HARNESS_WAIT_LOG")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn report_expired(seconds: Duration, subject: &str, log_path: Option<&Path>, write_stderr: bool) {
    let line = format!("[harness] expired {}s: {subject}\n", seconds.as_secs_f64());
    if write_stderr {
        let mut stderr = std::io::stderr();
        let _ = stderr.write_all(line.as_bytes());
        let _ = stderr.flush();
    }
    if let Some(path) = log_path {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap_or_else(|err| panic!("cannot open harness wait log {}: {err}", path.display()));
        file.write_all(line.as_bytes())
            .unwrap_or_else(|err| panic!("cannot write harness wait log {}: {err}", path.display()));
    }
}

impl ConsoleIo {
    pub fn new(
        output: SharedOutput,
        keys: Box<dyn KeyInjector>,
        stderr_tail: Arc<Mutex<String>>,
    ) -> ConsoleIo {
        ConsoleIo {
            output,
            keys,
            stderr_tail,
        }
    }

    pub fn mark(&self) -> usize {
        self.output.len()
    }

    pub fn expect_output(&self, substr: &str, timeout: Duration) -> Result<(), String> {
        self.expect_from_mark(0, substr, timeout)
    }

    pub fn expect_output_since(&self, mark: usize, needle: &str, timeout: Duration) -> Result<(), String> {
        self.expect_from_mark(mark, needle, timeout)
    }

    pub fn wait_until_since(
        &self,
        mark: usize,
        pred: impl Fn(&str) -> bool,
        timeout: Duration,
    ) -> Result<usize, String> {
        self.output.wait_for_since(mark, pred, timeout)
    }

    pub fn content_since(&self, mark: usize) -> String {
        strip_ansi(&self.output.snapshot_from(mark))
    }

    pub fn stderr_tail(&self) -> String {
        self.stderr_tail
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    fn expect_from_mark(&self, mark: usize, needle: &str, timeout: Duration) -> Result<(), String> {
        if let Err(output_tail) = self
            .output
            .wait_for_since(mark, |delta| delta.contains(needle), timeout)
        {
            let stderr_tail = self.stderr_tail();
            if mark == 0 {
                return Err(format!(
                    "timed out after {timeout:?} waiting for output containing {needle:?}\ncaptured output tail:\n{output_tail}\nqemu stderr tail:\n{stderr_tail}"
                ));
            }
            return Err(format!(
                "timed out after {timeout:?} waiting for output containing {needle:?} after mark {mark}\ncaptured output tail:\n{output_tail}\nqemu stderr tail:\n{stderr_tail}"
            ));
        }
        Ok(())
    }

    pub fn send_key(&mut self, control: &mut QemuControl, c: char) {
        if let Err(err) = self.keys.inject(control, c) {
            panic!("{err}");
        }
    }

    fn send_key_acked(&mut self, control: &mut QemuControl, c: char) {
        let log_path = wait_log_path();
        self.send_key_acked_with_log(control, c, log_path.as_deref(), true);
    }

    fn send_key_acked_with_log(
        &mut self,
        control: &mut QemuControl,
        c: char,
        log_path: Option<&Path>,
        write_stderr: bool,
    ) {
        match self.keys.delivery() {
            Delivery::Direct => self.send_key(control, c),
            Delivery::Acked { attempts, cap } => {
                for _attempt in 1..=attempts {
                    let mark = self.mark();
                    self.send_key(control, c);
                    let acknowledged = self
                        .output
                        .wait_for_since(mark, |delta| delta.contains(c), cap);
                    if acknowledged.is_ok() {
                        return;
                    }
                    report_expired(cap, &format!("key {c:?}"), log_path, write_stderr);
                }
                panic!(
                    "keystroke for {c:?} never echoed after {attempts} sendkey attempts\n{}",
                    self.content_since(0)
                );
            }
        }
    }

    pub fn send_text(&mut self, control: &mut QemuControl, s: &str) {
        for c in s.chars() {
            self.send_key_acked(control, c);
        }
    }

    pub fn send_line(&mut self, control: &mut QemuControl, s: &str) {
        self.send_text(control, s);
        self.send_key(control, '\n');
    }

    pub fn send_line_unacked(&mut self, control: &mut QemuControl, s: &str) {
        for c in s.chars() {
            self.send_key(control, c);
        }
        self.send_key(control, '\n');
    }

    pub fn run_command(
        &mut self,
        control: &mut QemuControl,
        line: &str,
        done: impl Fn(&str) -> bool,
        attempts: usize,
        budget: Duration,
    ) -> String {
        let log_path = wait_log_path();
        self.run_command_with_log(control, line, done, attempts, budget, log_path.as_deref(), true)
    }

    fn run_command_with_log(
        &mut self,
        control: &mut QemuControl,
        line: &str,
        done: impl Fn(&str) -> bool,
        attempts: usize,
        budget: Duration,
        log_path: Option<&Path>,
        write_stderr: bool,
    ) -> String {
        let mark = self.mark();
        for _attempt in 0..attempts {
            self.send_line(control, line);
            let waited = self.wait_until_since(mark, |delta| {
                done(delta) || delta.contains("Unknown command")
            }, budget);
            if waited.is_err() {
                report_expired(budget, line, log_path, write_stderr);
            }
            if done(&self.content_since(mark)) {
                break;
            }
        }
        self.content_since(mark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::keys::{InjectError, MonitorSendkey};
    use std::ffi::OsString;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::thread;

    struct FakeInjector {
        sent: Arc<Mutex<Vec<char>>>,
        delivery: Delivery,
        sink: SharedOutput,
        drop_until: usize,
        response: Option<String>,
    }

    impl KeyInjector for FakeInjector {
        fn qemu_args(&self) -> Vec<OsString> {
            Vec::new()
        }

        fn inject(&mut self, _control: &mut QemuControl, c: char) -> Result<(), InjectError> {
            {
                let mut sent = self.sent.lock().unwrap_or_else(|err| err.into_inner());
                sent.push(c);
                if sent.len() > self.drop_until {
                    self.sink.push(&c.to_string());
                }
            }
            if c == '\n' {
                if let Some(response) = &self.response {
                    self.sink.push(response);
                }
            }
            Ok(())
        }

        fn delivery(&self) -> Delivery {
            self.delivery
        }
    }

    fn console_with(output: SharedOutput, fake: FakeInjector) -> ConsoleIo {
        ConsoleIo::new(
            output.clone(),
            Box::new(fake),
            Arc::new(Mutex::new(String::new())),
        )
    }

    fn fake(sent: Arc<Mutex<Vec<char>>>, delivery: Delivery, sink: SharedOutput) -> FakeInjector {
        FakeInjector {
            sent,
            delivery,
            sink,
            drop_until: 0,
            response: None,
        }
    }

    fn unused_control() -> QemuControl {
        QemuControl::new(PathBuf::from("/nonexistent/rosx-test-monitor.sock"))
    }

    #[test]
    fn characters_are_injected_in_order() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut io = console_with(
            output.clone(),
            fake(sent.clone(), Delivery::Direct, output.clone()),
        );
        let mut control = unused_control();
        io.send_text(&mut control, "abc");
        assert_eq!(*sent.lock().unwrap(), vec!['a', 'b', 'c']);
    }

    #[test]
    fn a_dropped_keystroke_is_retried_until_the_echo_arrives() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(
            sent.clone(),
            Delivery::Acked {
                attempts: 3,
                cap: Duration::from_millis(20),
            },
            output.clone(),
        );
        injector.drop_until = 1;
        let mut io = console_with(output.clone(), injector);
        let mut control = unused_control();
        io.send_key_acked_with_log(&mut control, 'x', None, false);
        assert_eq!(*sent.lock().unwrap(), vec!['x', 'x']);
        assert!(io.content_since(0).contains('x'));
    }

    #[test]
    #[should_panic(expected = "keystroke for 'q' never echoed after 2 sendkey attempts")]
    fn exhausting_the_attempts_panics_naming_the_character_and_the_count() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(
            sent.clone(),
            Delivery::Acked {
                attempts: 2,
                cap: Duration::from_millis(5),
            },
            output.clone(),
        );
        injector.drop_until = usize::MAX;
        let mut io = console_with(output.clone(), injector);
        let mut control = unused_control();
        io.send_key_acked_with_log(&mut control, 'q', None, false);
    }

    #[test]
    fn direct_delivery_never_waits_for_an_echo() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(sent.clone(), Delivery::Direct, output.clone());
        injector.drop_until = usize::MAX;
        let mut io = console_with(output.clone(), injector);
        let mut control = unused_control();
        io.send_key(&mut control, 'z');
        assert_eq!(*sent.lock().unwrap(), vec!['z']);
    }

    #[test]
    fn unacked_lines_send_once_without_waiting_for_echoes() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(
            sent.clone(),
            Delivery::Acked {
                attempts: 3,
                cap: Duration::from_millis(5),
            },
            output.clone(),
        );
        injector.drop_until = usize::MAX;
        let mut io = console_with(output.clone(), injector);
        let mut control = unused_control();
        io.send_line_unacked(&mut control, "q");
        assert_eq!(*sent.lock().unwrap(), vec!['q', '\n']);
    }

    #[test]
    fn run_command_sends_once_when_done_holds() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(sent.clone(), Delivery::Direct, output.clone());
        injector.response = Some("done-marker".to_string());
        let mut io = console_with(output.clone(), injector);
        let mut control = unused_control();
        let result = io.run_command(
            &mut control,
            "ping",
            |delta| delta.contains("done-marker"),
            3,
            Duration::from_millis(50),
        );
        assert!(result.contains("done-marker"));
        assert_eq!(*sent.lock().unwrap(), vec!['p', 'i', 'n', 'g', '\n']);
    }

    #[test]
    fn run_command_resends_until_the_attempts_run_out_on_unknown_command() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(sent.clone(), Delivery::Direct, output.clone());
        injector.response = Some("Unknown command".to_string());
        let mut io = console_with(output.clone(), injector);
        let mut control = unused_control();
        let result = io.run_command(
            &mut control,
            "ping",
            |delta| delta.contains("done-marker"),
            2,
            Duration::from_millis(20),
        );
        assert!(result.contains("Unknown command"));
        assert_eq!(
            *sent.lock().unwrap(),
            vec!['p', 'i', 'n', 'g', '\n', 'p', 'i', 'n', 'g', '\n']
        );
    }

    #[test]
    fn an_expired_command_budget_writes_one_report_line() {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let log = dir.path().join("waits.log");
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(sent, Delivery::Direct, output.clone());
        injector.response = Some("not-done".to_string());
        let mut io = console_with(output, injector);
        let mut control = unused_control();
        io.run_command_with_log(
            &mut control,
            "ping",
            |delta| delta.contains("done-marker"),
            1,
            Duration::from_millis(5),
            Some(&log),
            false,
        );
        let report = std::fs::read_to_string(log).expect("the expired wait was logged");
        assert_eq!(report.lines().count(), 1, "{report}");
        assert!(report.starts_with("[harness] expired "), "{report}");
        assert!(report.contains(": ping"), "{report}");
    }

    #[test]
    fn a_met_command_condition_writes_no_report_line() {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let log = dir.path().join("waits.log");
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(sent, Delivery::Direct, output.clone());
        injector.response = Some("done-marker".to_string());
        let mut io = console_with(output, injector);
        let mut control = unused_control();
        io.run_command_with_log(
            &mut control,
            "ping",
            |delta| delta.contains("done-marker"),
            1,
            Duration::from_millis(5),
            Some(&log),
            false,
        );
        assert!(!log.exists(), "a met condition must not create a report");
    }

    #[test]
    fn an_expired_key_ack_writes_one_report_line() {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let log = dir.path().join("waits.log");
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let mut injector = fake(
            sent.clone(),
            Delivery::Acked {
                attempts: 2,
                cap: Duration::from_millis(5),
            },
            output.clone(),
        );
        injector.drop_until = 1;
        let mut io = console_with(output, injector);
        let mut control = unused_control();
        io.send_key_acked_with_log(&mut control, 'x', Some(&log), false);
        assert_eq!(*sent.lock().unwrap(), vec!['x', 'x']);
        let report = std::fs::read_to_string(log).expect("the expired key wait was logged");
        assert_eq!(report.lines().count(), 1, "{report}");
        assert!(report.contains(": key 'x'"), "{report}");
    }

    #[test]
    fn the_mark_window_excludes_earlier_pushes() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let io = console_with(output.clone(), fake(sent, Delivery::Direct, output.clone()));
        output.push("before ");
        let mark = io.mark();
        output.push("after");
        assert_eq!(io.content_since(mark), "after");
        assert_eq!(io.content_since(0), "before after");
    }

    #[test]
    fn a_timeout_error_names_the_needle_and_the_wait() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let output = SharedOutput::new();
        let io = console_with(output.clone(), fake(sent, Delivery::Direct, output.clone()));
        let err = io
            .expect_output("boot-marker", Duration::from_millis(20))
            .expect_err("empty output never contains the needle");
        assert!(err.contains("boot-marker"), "{err}");
        assert!(err.contains("timed out"), "{err}");
        let err = io
            .expect_output_since(7, "boot-marker", Duration::from_millis(20))
            .expect_err("empty output never contains the needle");
        assert!(err.contains("after mark 7"), "{err}");
    }

    #[test]
    #[should_panic(expected = "cannot send character '!' over monitor sendkey")]
    fn the_monitor_injector_panics_on_an_unmappable_character() {
        let mut io = ConsoleIo::new(
            SharedOutput::new(),
            Box::new(MonitorSendkey),
            Arc::new(Mutex::new(String::new())),
        );
        let mut control = unused_control();
        io.send_key(&mut control, '!');
    }

    fn serve_fake_monitor(stream: UnixStream, connections: &Arc<Mutex<Vec<Vec<String>>>>) {
        let mut stream = stream;
        connections
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .push(Vec::new());
        let _ = stream.write_all(b"(qemu) ");
        let mut reader = BufReader::new(stream.try_clone().expect("failed to clone the stream"));
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let command = line.trim().to_string();
                    connections
                        .lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .last_mut()
                        .expect("the connection was open a moment ago")
                        .push(command.clone());
                    let _ = stream.write_all(b"(qemu) ");
                    if command == "quit" {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    }

    #[test]
    fn shutdown_after_keystrokes_reuses_the_one_monitor_connection() {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let socket = dir.path().join("monitor.sock");
        let listener = UnixListener::bind(&socket).expect("failed to bind the fake monitor");
        let connections = Arc::new(Mutex::new(Vec::new()));
        let served = connections.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.expect("the fake monitor accepted a connection");
                let served = served.clone();
                thread::spawn(move || serve_fake_monitor(stream, &served));
            }
        });

        let mut control = QemuControl::new(socket);
        let mut io = ConsoleIo::new(
            SharedOutput::new(),
            Box::new(MonitorSendkey),
            Arc::new(Mutex::new(String::new())),
        );
        io.send_key(&mut control, 'a');
        control.quit();

        let connections = connections.lock().unwrap_or_else(|err| err.into_inner());
        assert_eq!(connections.len(), 1, "quit must not open a second connection");
        assert_eq!(
            connections[0],
            vec!["sendkey a".to_string(), "quit".to_string()]
        );
    }
}
