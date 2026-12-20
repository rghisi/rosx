use std::ffi::OsString;
use std::fmt;
use std::io::Write;
use std::time::Duration;

use crate::control::QemuControl;
use crate::sendkey;

pub const KEY_ATTEMPTS: usize = 3;
pub const ECHO_ACK_CAP: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub enum Delivery {
    Acked { attempts: usize, cap: Duration },
    Direct,
}

#[derive(Debug)]
pub enum InjectError {
    Unmappable { c: char },
    MonitorSend { token: String, err: std::io::Error },
    StdinMissing { c: char },
    StdinWrite { c: char, err: std::io::Error },
}

impl fmt::Display for InjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InjectError::Unmappable { c } => {
                write!(f, "cannot send character {c:?} over monitor sendkey")
            }
            InjectError::MonitorSend { token, err } => {
                write!(f, "monitor command sendkey {token} failed: {err}")
            }
            InjectError::StdinMissing { c } => {
                write!(f, "cannot send character {c:?}: the console was never given the child's stdin")
            }
            InjectError::StdinWrite { c, err } => {
                write!(f, "writing character {c:?} to the console stdin failed: {err}")
            }
        }
    }
}

pub trait KeyInjector {
    fn qemu_args(&self) -> Vec<OsString>;
    fn inject(&mut self, control: &mut QemuControl, c: char) -> Result<(), InjectError>;
    fn delivery(&self) -> Delivery;
    fn wants_stdin(&self) -> bool {
        false
    }
    fn attach_stdin(&mut self, _stdin: Box<dyn Write + Send>) {}
}

pub struct MonitorSendkey;

impl KeyInjector for MonitorSendkey {
    fn qemu_args(&self) -> Vec<OsString> {
        Vec::new()
    }

    fn inject(&mut self, control: &mut QemuControl, c: char) -> Result<(), InjectError> {
        let token = sendkey::token_for(c).ok_or(InjectError::Unmappable { c })?;
        control
            .monitor_mut()
            .send_command(&format!("sendkey {token}"))
            .map_err(|err| InjectError::MonitorSend {
                token: token.to_string(),
                err,
            })?;
        Ok(())
    }

    fn delivery(&self) -> Delivery {
        Delivery::Acked {
            attempts: KEY_ATTEMPTS,
            cap: ECHO_ACK_CAP,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Delivery, MonitorSendkey, KeyInjector};
    use std::time::Duration;

    #[test]
    fn the_monitor_injector_reports_the_legacy_retry_policy() {
        match MonitorSendkey.delivery() {
            Delivery::Acked { attempts, cap } => {
                assert_eq!(attempts, 3);
                assert_eq!(cap, Duration::from_millis(500));
            }
            Delivery::Direct => panic!("the monitor injector is acked, not direct"),
        }
    }

    #[test]
    fn the_monitor_injector_adds_no_qemu_flags() {
        assert!(MonitorSendkey.qemu_args().is_empty());
    }
}
