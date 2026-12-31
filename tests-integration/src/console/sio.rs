use std::ffi::OsString;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::control::QemuControl;
use crate::output::{self, SharedOutput};

use super::OutputChannel;
use super::keys::{self, Delivery, InjectError, KeyInjector};

pub const PORT_ENV: &str = "ROSX_PCSX_SIO1_PORT";

const CONNECT_CAP: Duration = Duration::from_secs(30);
const CONNECT_POLL: Duration = Duration::from_millis(100);
const SIO_KEY_ATTEMPTS: usize = 1;
const SIO_ECHO_ACK_CAP: Duration = Duration::from_secs(2);

pub fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|err| {
        panic!("cannot bind an ephemeral port for the psx SIO1 session: {err}")
    });
    listener
        .local_addr()
        .map(|addr| addr.port())
        .unwrap_or_else(|err| panic!("the ephemeral port listener has no local address: {err}"))
}

pub fn port_from_env() -> u16 {
    std::env::var_os(PORT_ENV)
        .and_then(|value| value.into_string().ok())
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| {
            panic!(
                "{PORT_ENV} is not set; the harness picks the psx SIO1 port before it builds the session command"
            )
        })
}

pub struct SioStdio {
    port: u16,
    link: Arc<Mutex<Option<TcpStream>>>,
}

impl SioStdio {
    pub fn new(port: u16, link: Arc<Mutex<Option<TcpStream>>>) -> SioStdio {
        SioStdio { port, link }
    }

    fn connect(&self) -> TcpStream {
        let deadline = Instant::now() + CONNECT_CAP;
        loop {
            match TcpStream::connect(("127.0.0.1", self.port)) {
                Ok(stream) => {
                    stream.set_nodelay(true).unwrap_or_else(|err| {
                        panic!("cannot disable Nagle on the psx SIO1 console: {err}")
                    });
                    return stream;
                }
                Err(_) if Instant::now() < deadline => thread::sleep(CONNECT_POLL),
                Err(err) => panic!(
                    "the psx SIO1 server at 127.0.0.1:{} never accepted a connection within {CONNECT_CAP:?}: {err}",
                    self.port
                ),
            }
        }
    }
}

impl OutputChannel for SioStdio {
    fn qemu_args(&self) -> Vec<OsString> {
        Vec::new()
    }

    fn wants_stdout(&self) -> bool {
        false
    }

    fn start(&self, _child: &mut Child, sink: SharedOutput) {
        let stream = self.connect();
        let reader = stream
            .try_clone()
            .unwrap_or_else(|err| panic!("cannot clone the psx SIO1 console socket: {err}"));
        *self.link.lock().unwrap_or_else(|err| err.into_inner()) = Some(stream);
        output::spawn_reader(reader, sink);
    }
}

pub struct SioKeys {
    link: Arc<Mutex<Option<TcpStream>>>,
}

impl SioKeys {
    pub fn new(link: Arc<Mutex<Option<TcpStream>>>) -> SioKeys {
        SioKeys { link }
    }
}

impl KeyInjector for SioKeys {
    fn qemu_args(&self) -> Vec<OsString> {
        Vec::new()
    }

    fn inject(&mut self, _control: &mut QemuControl, c: char) -> Result<(), InjectError> {
        let bytes = keys::encode_input_char(c).ok_or(InjectError::Unmappable { c })?;
        let mut stream = {
            let link = self.link.lock().unwrap_or_else(|err| err.into_inner());
            link.as_ref()
                .ok_or(InjectError::SocketMissing { c })?
                .try_clone()
                .map_err(|err| InjectError::SocketWrite { c, err })?
        };
        stream
            .write_all(&bytes)
            .and_then(|_| stream.flush())
            .map_err(|err| InjectError::SocketWrite { c, err })
    }

    fn delivery(&self) -> Delivery {
        Delivery::Acked {
            attempts: SIO_KEY_ATTEMPTS,
            cap: SIO_ECHO_ACK_CAP,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::io::ConsoleIo;
    use std::io::Read;

    fn fake_server() -> (u16, thread::JoinHandle<Vec<u8>>) {
        fake_server_with_delay(Duration::ZERO)
    }

    fn fake_server_with_delay(delay: Duration) -> (u16, thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the fake server must bind");
        let port = listener
            .local_addr()
            .expect("the fake server must have an address")
            .port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("the console must connect");
            let mut received = Vec::new();
            let mut chunk = [0u8; 64];
            let mut first = true;
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        if first {
                            thread::sleep(delay);
                            first = false;
                        }
                        stream
                            .write_all(&chunk[..n])
                            .expect("the echo must write");
                        received.extend_from_slice(&chunk[..n]);
                        if chunk[..n].contains(&b'\n') {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            drop(stream);
            received
        });
        (port, handle)
    }

    fn control() -> QemuControl {
        QemuControl::new(std::path::PathBuf::from("absent-monitor.sock"))
    }

    #[test]
    fn the_free_port_is_ephemeral_and_bindable() {
        let port = free_port();
        let listener = TcpListener::bind(("127.0.0.1", port))
            .unwrap_or_else(|err| panic!("the freed port {port} must rebind: {err}"));
        drop(listener);
    }

    #[test]
    fn sio_input_uses_echo_acknowledged_delivery() {
        let link = Arc::new(Mutex::new(None));
        let injector = SioKeys::new(link);
        match injector.delivery() {
            Delivery::Acked { attempts, cap } => {
                assert_eq!(attempts, SIO_KEY_ATTEMPTS);
                assert!(cap > keys::ECHO_ACK_CAP);
            }
            Delivery::Direct => panic!("the SIO injector must wait for shell-command echoes"),
        }
    }

    #[test]
    fn the_pair_round_trips_bytes_through_the_server() {
        let (port, server) = fake_server();
        let link: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let stdio = SioStdio::new(port, link.clone());
        let mut keys = SioKeys::new(link.clone());

        let sink = SharedOutput::new();
        let stream = stdio.connect();
        let reader = stream.try_clone().expect("the reader clone");
        *link.lock().unwrap() = Some(stream);
        output::spawn_reader(reader, sink.clone());

        let mut control = control();
        for c in ['h', 'i', '\n'] {
            keys.inject(&mut control, c).expect("the inject must write");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if sink.snapshot_from(0) == "hi\n" {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the echo never arrived; got {:?}",
                sink.snapshot_from(0)
            );
            thread::sleep(Duration::from_millis(10));
        }
        let received = server.join().expect("the fake server must finish");
        assert_eq!(received, b"hi\n");
    }

    #[test]
    fn sio_input_waits_for_a_late_echo_without_resending() {
        let (port, server) = fake_server_with_delay(Duration::from_millis(750));
        let link: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let stdio = SioStdio::new(port, link.clone());
        let sink = SharedOutput::new();
        let stream = stdio.connect();
        let reader = stream.try_clone().expect("the reader clone");
        *link.lock().unwrap() = Some(stream);
        output::spawn_reader(reader, sink.clone());

        let mut io = ConsoleIo::new(
            sink.clone(),
            Box::new(SioKeys::new(link)),
            Arc::new(Mutex::new(String::new())),
        );
        let mut control = control();
        io.send_line(&mut control, "x");

        let received = server.join().expect("the fake server must finish");
        assert_eq!(received, b"x\n");
        sink.wait_for(|content| content.contains("x\n"), Duration::from_secs(2))
            .expect("the delayed echo must arrive");
    }

    #[test]
    fn the_injector_refuses_a_character_before_the_link_is_up() {
        let link: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let mut keys = SioKeys::new(link);
        let mut control = control();
        let err = keys.inject(&mut control, 'a').unwrap_err();
        assert!(matches!(err, InjectError::SocketMissing { c: 'a' }));
        let message = err.to_string();
        assert!(message.contains("SIO1"), "{message}");
    }
}
