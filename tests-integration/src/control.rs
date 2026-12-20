use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crate::monitor::Monitor;

const CONNECT_CAP: Duration = Duration::from_secs(15);
const QUIT_CONNECT_CAP: Duration = Duration::from_secs(5);
const DIAGNOSTIC_CONNECT_CAP: Duration = Duration::from_secs(5);

pub struct QemuControl {
    socket: PathBuf,
    monitor: Option<Monitor>,
}

impl QemuControl {
    pub fn new(socket: PathBuf) -> QemuControl {
        QemuControl {
            socket,
            monitor: None,
        }
    }

    pub fn monitor_mut(&mut self) -> &mut Monitor {
        if self.monitor.is_none() {
            let monitor = self
                .connect(CONNECT_CAP)
                .unwrap_or_else(|err| panic!("failed to connect to the QEMU monitor: {err}"));
            self.monitor = Some(monitor);
        }
        self.monitor.as_mut().unwrap()
    }

    pub fn quit(&mut self) {
        if let Some(monitor) = self.monitor.as_mut() {
            let _ = monitor.quit();
        } else if let Ok(mut monitor) = self.connect(QUIT_CONNECT_CAP) {
            let _ = monitor.quit();
        }
    }

    pub fn register_snapshot(&mut self) -> String {
        if self.monitor.is_none() {
            match self.connect(DIAGNOSTIC_CONNECT_CAP) {
                Ok(monitor) => self.monitor = Some(monitor),
                Err(err) => return format!("the QEMU monitor could not be reached: {err}"),
            }
        }
        match self
            .monitor
            .as_mut()
            .expect("the connection was just ensured")
            .send_command("info registers")
        {
            Ok(reply) => reply,
            Err(err) => format!("`info registers` failed: {err}"),
        }
    }

    fn connect(&self, cap: Duration) -> io::Result<Monitor> {
        Monitor::connect_with_cap(&self.socket, cap).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!("QEMU monitor socket {}: {err}", self.socket.display()),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::QemuControl;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn a_missing_socket_yields_an_error_naming_the_socket() {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let control = QemuControl::new(dir.path().join("absent.sock"));
        let err = match control.connect(Duration::ZERO) {
            Ok(_) => panic!("the socket does not exist and must not connect"),
            Err(err) => err,
        };
        let message = err.to_string();
        assert!(message.contains("absent.sock"), "{message}");
        assert!(message.contains("No such file"), "{message}");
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
                    if command == "info registers" {
                        let _ = stream.write_all(b"PC0 0x0000000080200000\n(qemu) ");
                    } else {
                        let _ = stream.write_all(b"(qemu) ");
                    }
                    if command == "quit" {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    }

    fn fake_monitor_socket() -> (tempfile::TempDir, PathBuf, Arc<Mutex<Vec<Vec<String>>>>) {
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
        (dir, socket, connections)
    }

    #[test]
    fn the_register_snapshot_answers_over_the_open_connection() {
        let (_dir, socket, connections) = fake_monitor_socket();
        let mut control = QemuControl::new(socket);
        control.monitor_mut();
        let reply = control.register_snapshot();
        assert!(reply.contains("PC0 0x0000000080200000"), "{reply}");
        let connections = connections.lock().unwrap_or_else(|err| err.into_inner());
        assert_eq!(connections.len(), 1, "the snapshot must reuse the open connection");
        assert_eq!(connections[0], vec!["info registers".to_string()]);
    }

    #[test]
    fn the_register_snapshot_connects_when_no_connection_is_open() {
        let (_dir, socket, connections) = fake_monitor_socket();
        let mut control = QemuControl::new(socket);
        let reply = control.register_snapshot();
        assert!(reply.contains("PC0 0x0000000080200000"), "{reply}");
        let connections = connections.lock().unwrap_or_else(|err| err.into_inner());
        assert_eq!(connections.len(), 1, "one diagnostic connection is enough");
        assert_eq!(connections[0], vec!["info registers".to_string()]);
    }

    #[test]
    fn the_register_snapshot_names_an_unreachable_socket() {
        let dir = tempfile::tempdir().expect("failed to create a temporary directory");
        let mut control = QemuControl::new(dir.path().join("absent-monitor.sock"));
        let reply = control.register_snapshot();
        assert!(reply.contains("absent-monitor.sock"), "{reply}");
        assert!(reply.contains("could not be reached"), "{reply}");
    }
}
