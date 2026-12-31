use std::env;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use runner_core::BootMedium;
use runner_core::LaunchMode;
use runner_core::Nic;
use runner_core::SessionSpec;

use crate::accel;
use crate::console::io::ConsoleIo;
use crate::console::Console;
use crate::control::QemuControl;
use crate::fat_disk;
use crate::kernel_build;
use crate::output::SharedOutput;

const STDERR_TAIL_BYTES: usize = 4096;
const DROP_REAP_CAP: Duration = Duration::from_secs(5);
const DROP_POLL_INTERVAL: Duration = Duration::from_millis(100);
const DISK_MOUNT_BUDGET: Duration = Duration::from_secs(90);
const SCRATCH_DISK_BYTES: usize = 1024 * 1024;
const MBR_SIGNATURE_OFFSET: usize = 510;
const MBR_PARTITION_TABLE_OFFSET: usize = 446;
const MBR_ENTRY_BYTES: usize = 16;

pub struct QemuSession {
    child: Mutex<Child>,
    io: ConsoleIo,
    control: Mutex<QemuControl>,
    temp_dir: Option<tempfile::TempDir>,
    cmdline: String,
}

impl QemuSession {
    pub fn spawn() -> QemuSession {
        QemuSession::spawn_with_scratch(None)
    }

    pub fn spawn_with_scratch_disk() -> QemuSession {
        QemuSession::spawn_with_scratch(Some(SCRATCH_DISK_BYTES))
    }

    pub fn spawn_with_partitioned_hdd_disk(disk: &Path) -> QemuSession {
        let mut image = std::fs::read(disk).expect("failed to read the hdd image to carve");
        stamp_mbr_entry(&mut image, 1, 0x83, 2048, 65_536);
        stamp_mbr_entry(&mut image, 2, 0x82, 67_584, 4_096);
        image[MBR_SIGNATURE_OFFSET] = 0x55;
        image[MBR_SIGNATURE_OFFSET + 1] = 0xAA;
        std::fs::write(disk, image).expect("failed to write the carved hdd image");
        QemuSession::spawn_with_hdd_disk(disk)
    }

    pub fn spawn_with_corrupt_partitioned_hdd_disk(disk: &Path) -> QemuSession {
        let mut image = std::fs::read(disk).expect("failed to read the hdd image to corrupt");
        image[MBR_PARTITION_TABLE_OFFSET..MBR_SIGNATURE_OFFSET].fill(0xCD);
        image[MBR_SIGNATURE_OFFSET] = 0x55;
        image[MBR_SIGNATURE_OFFSET + 1] = 0xAA;
        std::fs::write(disk, image).expect("failed to write the corrupted hdd image");
        QemuSession::spawn_with_hdd_disk(disk)
    }

    pub fn spawn_with_master_disk(disk: &Path) -> QemuSession {
        let temp_dir = tempfile::TempDir::new().expect("failed to create temporary directory");
        let kernel_elf = kernel_build::kernel_elf();
        let master = temp_dir.path().join("boot-disk.img");
        std::fs::copy(disk, &master).unwrap_or_else(|err| {
            panic!(
                "failed to copy {} into the session before stamping: {err}",
                disk.display()
            )
        });
        fat_disk::stamp_bootable(&master, &kernel_elf);
        let command = headless_command(master, Vec::new(), None);
        Self::spawn_capturing(
            command,
            temp_dir,
            Console::for_arch(crate::arch::current().facts().name),
        )
    }

    pub fn spawn_with_hdd_disk(disk: &Path) -> QemuSession {
        let temp_dir = tempfile::TempDir::new().expect("failed to create temporary directory");
        let boot_disk = boot_master(temp_dir.path());
        let command = headless_command(boot_disk, vec![disk.to_path_buf()], None);
        Self::spawn_capturing(
            command,
            temp_dir,
            Console::for_arch(crate::arch::current().facts().name),
        )
    }

    fn spawn_with_scratch(scratch_bytes: Option<usize>) -> QemuSession {
        let temp_dir = tempfile::TempDir::new().expect("failed to create temporary directory");
        let command = if crate::arch::current().flow_support().boot_disk {
            let boot_disk = boot_master(temp_dir.path());
            let data_disks = match scratch_bytes {
                Some(bytes) => {
                    let scratch = temp_dir.path().join("scratch-disk.img");
                    std::fs::write(&scratch, vec![0u8; bytes])
                        .expect("failed to create scratch disk image");
                    vec![scratch]
                }
                None => Vec::new(),
            };
            headless_command(boot_disk, data_disks, None)
        } else {
            if scratch_bytes.is_some() {
                panic!(
                    "{} has no boot disk, so a scratch disk is meaningless",
                    crate::arch::current().facts().name
                );
            }
            kernel_command()
        };
        Self::spawn_capturing(
            command,
            temp_dir,
            Console::for_arch(crate::arch::current().facts().name),
        )
    }

    pub fn spawn_ne2k_isa(multicast: &str) -> QemuSession {
        let temp_dir = tempfile::TempDir::new().expect("failed to create temporary directory");
        let boot_disk = boot_master(temp_dir.path());
        let command = headless_command(
            boot_disk,
            Vec::new(),
            Some(Nic::Ne2kIsa {
                multicast: multicast.to_string(),
            }),
        );
        Self::spawn_capturing(
            command,
            temp_dir,
            Console::for_arch(crate::arch::current().facts().name),
        )
    }

    pub fn spawn_ne2k_pci() -> QemuSession {
        let temp_dir = tempfile::TempDir::new().expect("failed to create temporary directory");
        let boot_disk = boot_master(temp_dir.path());
        let command = headless_command(boot_disk, Vec::new(), Some(Nic::Ne2kPci));
        Self::spawn_capturing(
            command,
            temp_dir,
            Console::for_arch(crate::arch::current().facts().name),
        )
    }

    pub fn spawn_ne2k_pci_forward(host_port: u16, guest_port: u16) -> QemuSession {
        let temp_dir = tempfile::TempDir::new().expect("failed to create temporary directory");
        let boot_disk = boot_master(temp_dir.path());
        let command = headless_command(
            boot_disk,
            Vec::new(),
            Some(Nic::Ne2kPciForward {
                host_port,
                guest_port,
            }),
        );
        Self::spawn_capturing(
            command,
            temp_dir,
            Console::for_arch(crate::arch::current().facts().name),
        )
    }

    fn spawn_capturing(
        mut command: Command,
        temp_dir: tempfile::TempDir,
        mut console: Console,
    ) -> QemuSession {
        let psx = is_psx();
        let requested = accel::requested();
        if psx {
            if requested.is_some() || accel::icount_requested() {
                panic!(
                    "{} and {} are QEMU knobs; the psx port has no such switch",
                    accel::ACCEL_ENV, accel::ICOUNT_ENV
                );
            }
        } else {
            if requested == Some(accel::Accel::Kvm) && !accel::kvm_usable() {
                panic!(
                    "{}=kvm was requested but /dev/kvm is not usable; the run aborts instead of falling back to another accelerator",
                    accel::ACCEL_ENV
                );
            }
            if let Some(value) = requested {
                command.arg("-accel").arg(value.as_str());
            }
            if accel::icount_requested() {
                if requested != Some(accel::Accel::Tcg) {
                    panic!(
                        "{} is set but {} is not tcg; icount is a TCG execution mode and the run refuses to guess",
                        accel::ICOUNT_ENV,
                        accel::ACCEL_ENV
                    );
                }
                command.arg(accel::ICOUNT_ARGS[0]).arg(accel::ICOUNT_ARGS[1]);
            }
        }
        let monitor_socket = temp_dir.path().join("monitor.sock");
        if !psx {
            command
                .arg("-monitor")
                .arg(format!(
                    "unix:{},server=on,wait=off",
                    monitor_socket.display()
                ));
        }
        for arg in console.output().qemu_args() {
            command.arg(arg);
        }
        for arg in console.keys().qemu_args() {
            command.arg(arg);
        }
        let program = command.get_program().to_string_lossy().into_owned();
        let wants_stdin = console.keys().wants_stdin();
        let wants_stdout = console.output().wants_stdout();
        let mut child = command
            .stdin(if wants_stdin {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(if wants_stdout {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|err| {
                panic!(
                    "failed to spawn {program}; install QEMU and ensure it is on the PATH: {err}"
                )
            });

        if wants_stdin {
            let stdin = child
                .stdin
                .take()
                .expect("a piped stdin must exist for a console that claims it");
            console.attach_stdin(Box::new(stdin));
        }

        let output = SharedOutput::new();
        console.output().start(&mut child, output.clone());

        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let sink = stderr_tail.clone();
            thread::spawn(move || {
                let mut reader = stderr;
                let mut chunk = [0u8; 1024];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut tail = sink.lock().unwrap_or_else(|err| err.into_inner());
                            tail.push_str(&String::from_utf8_lossy(&chunk[..n]));
                            if tail.len() > STDERR_TAIL_BYTES {
                                let mut cut = tail.len() - STDERR_TAIL_BYTES;
                                while !tail.is_char_boundary(cut) {
                                    cut += 1;
                                }
                                tail.replace_range(..cut, "");
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
        }

        QemuSession {
            child: Mutex::new(child),
            io: console.into_io(output, stderr_tail.clone()),
            control: Mutex::new(QemuControl::new(monitor_socket)),
            temp_dir: Some(temp_dir),
            cmdline: format_command_line(&command),
        }
    }

    pub fn qemu_cmdline(&self) -> &str {
        &self.cmdline
    }

    pub fn temp_dir(&self) -> &Path {
        self.temp_dir
            .as_ref()
            .expect("temp dir is only released during drop")
            .path()
    }

    pub fn is_running(&self) -> bool {
        let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
        matches!(child.try_wait(), Ok(None))
    }

    pub fn stderr_tail(&self) -> String {
        self.io.stderr_tail()
    }

    pub fn exit_status(&mut self) -> Option<std::process::ExitStatus> {
        let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
        child.try_wait().ok().flatten()
    }

    pub fn shutdown(&mut self) {
        self.quit_qemu();
        self.reap_child();
    }

    pub fn expect_output(&self, substr: &str, timeout: Duration) {
        if let Err(message) = self.io.expect_output(substr, timeout) {
            panic!("{message}\nqemu registers:\n{}", self.diagnostic_registers());
        }
    }

    pub fn expect_disk_boot(&self) {
        self.expect_output("mount ok device=ata0d0p0 dir=/", DISK_MOUNT_BUDGET);
    }

    pub fn mark(&self) -> usize {
        self.io.mark()
    }

    pub fn expect_output_since(&self, mark: usize, needle: &str, timeout: Duration) {
        if let Err(message) = self.io.expect_output_since(mark, needle, timeout) {
            panic!("{message}\nqemu registers:\n{}", self.diagnostic_registers());
        }
    }

    pub fn wait_until_since(
        &self,
        mark: usize,
        pred: impl Fn(&str) -> bool,
        timeout: Duration,
    ) -> Result<usize, String> {
        self.io.wait_until_since(mark, pred, timeout)
    }

    pub fn wait_until_since_or_dump(
        &self,
        mark: usize,
        pred: impl Fn(&str) -> bool,
        timeout: Duration,
    ) -> Result<usize, String> {
        self.io
            .wait_until_since(mark, pred, timeout)
            .map_err(|tail| format!("{tail}\nqemu registers:\n{}", self.diagnostic_registers()))
    }

    fn diagnostic_registers(&self) -> String {
        if is_psx() {
            return "the psx port has no QEMU monitor; the session output above is the diagnostic"
                .to_string();
        }
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        control.register_snapshot()
    }

    pub fn content_since(&self, mark: usize) -> String {
        self.io.content_since(mark)
    }

    pub fn send_key(&mut self, c: char) {
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        self.io.send_key(&mut control, c);
    }

    pub fn send_text(&mut self, s: &str) {
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        self.io.send_text(&mut control, s);
    }

    pub fn send_line(&mut self, s: &str) {
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        self.io.send_line(&mut control, s);
    }

    pub fn send_line_unacked(&mut self, s: &str) {
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        self.io.send_line_unacked(&mut control, s);
    }

    pub fn run_command(
        &mut self,
        line: &str,
        done: impl Fn(&str) -> bool,
        attempts: usize,
        budget: Duration,
    ) -> String {
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        self.io
            .run_command(&mut control, line, done, attempts, budget)
    }
}

fn format_command_line(command: &Command) -> String {
    let mut line = command.get_program().to_string_lossy().into_owned();
    for arg in command.get_args() {
        line.push(' ');
        line.push_str(&arg.to_string_lossy());
    }
    line
}

fn boot_master(dir: &Path) -> PathBuf {
    let kernel_elf = kernel_build::kernel_elf();
    fat_disk::create_boot_master(dir, &kernel_elf)
        .path()
        .to_path_buf()
}

fn headless_command(boot_disk: PathBuf, data_disks: Vec<PathBuf>, nic: Option<Nic>) -> Command {
    let runner = crate::arch::current();
    runner.prepare().expect("the runner prepares its emulator");
    let session = SessionSpec {
        mode: LaunchMode::Headless,
        boot: BootMedium::Disk(boot_disk),
        data_disks,
        nic,
    };
    set_psx_session_port();
    runner
        .emulator_command(&session)
        .expect("the headless session is supported")
}

fn kernel_command() -> Command {
    let runner = crate::arch::current();
    runner.prepare().expect("the runner prepares its emulator");
    let boot = runner
        .resolve_boot_medium(&kernel_build::kernel_elf())
        .unwrap_or_else(|err| {
            panic!("the runner cannot resolve the boot medium: {err}")
        });
    let session = SessionSpec {
        mode: LaunchMode::Headless,
        boot,
        data_disks: Vec::new(),
        nic: None,
    };
    set_psx_session_port();
    runner.emulator_command(&session).expect("the headless session is supported")
}

fn is_psx() -> bool {
    crate::arch::current().facts().name == "psx"
}

fn set_psx_session_port() {
    if !is_psx() {
        return;
    }
    let port = crate::console::sio::free_port().to_string();
    unsafe {
        std::env::set_var(crate::console::sio::PORT_ENV, port);
    }
}

fn stamp_mbr_entry(image: &mut [u8], slot: usize, type_id: u8, start_lba: u32, sector_count: u32) {
    let entry = &mut image[MBR_PARTITION_TABLE_OFFSET + slot * MBR_ENTRY_BYTES..][..MBR_ENTRY_BYTES];
    entry[4] = type_id;
    entry[8..12].copy_from_slice(&start_lba.to_le_bytes());
    entry[12..16].copy_from_slice(&sector_count.to_le_bytes());
}

fn should_keep_temp_dir(value: Option<&OsStr>) -> bool {
    value.map_or(false, |v| !v.is_empty())
}

impl Drop for QemuSession {
    fn drop(&mut self) {
        self.quit_qemu();
        self.reap_child();
        crate::arch::current().session_ended();
        self.release_temp_dir();
    }
}

impl QemuSession {
    fn quit_qemu(&mut self) {
        if is_psx() {
            let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
            let _ = child.kill();
            return;
        }
        let mut control = self.control.lock().unwrap_or_else(|err| err.into_inner());
        control.quit();
    }

    fn reap_child(&mut self) {
        let deadline = Instant::now() + DROP_REAP_CAP;
        loop {
            let status = {
                let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
                child.try_wait()
            };
            match status {
                Ok(Some(_)) => return,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
                        let _ = child.kill();
                        let _ = child.wait();
                        return;
                    }
                    thread::sleep(DROP_POLL_INTERVAL);
                }
                Err(_) => {
                    let mut child = self.child.lock().unwrap_or_else(|err| err.into_inner());
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
            }
        }
    }

    fn release_temp_dir(&mut self) {
        if let Some(temp_dir) = self.temp_dir.take() {
            if should_keep_temp_dir(env::var_os("ROSX_QEMU_KEEP_TMP").as_deref()) {
                let path = temp_dir.keep();
                eprintln!(
                    "ROSX_QEMU_KEEP_TMP is set; retained test temp dir at {}",
                    path.display()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{format_command_line, should_keep_temp_dir};
    use std::ffi::OsStr;
    use std::process::Command;

    #[test]
    fn command_line_captures_program_and_arguments() {
        let mut command = Command::new("qemu-system-x86_64");
        command.arg("-display").arg("none");
        assert_eq!(
            format_command_line(&command),
            "qemu-system-x86_64 -display none"
        );
    }

    #[test]
    fn keep_tmp_disabled_when_unset() {
        assert!(!should_keep_temp_dir(None));
    }

    #[test]
    fn keep_tmp_disabled_when_empty() {
        assert!(!should_keep_temp_dir(Some(OsStr::new(""))));
    }

    #[test]
    fn keep_tmp_enabled_when_non_empty() {
        assert!(should_keep_temp_dir(Some(OsStr::new("1"))));
    }
}
