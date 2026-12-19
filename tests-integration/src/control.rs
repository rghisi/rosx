use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crate::monitor::Monitor;

const CONNECT_CAP: Duration = Duration::from_secs(15);
const QUIT_CONNECT_CAP: Duration = Duration::from_secs(5);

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
}
