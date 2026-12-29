use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

pub struct PlatformFacts {
    pub name: &'static str,
    pub kernel_package: &'static str,
    pub kernel_manifest: &'static str,
    pub kernel_target_spec: &'static str,
    pub user_target_spec: &'static str,
    pub kernel_dir_name: &'static str,
    pub kernel_binary: &'static str,
    pub user_dir_name: &'static str,
}

impl PlatformFacts {
    pub fn boot_disk_path(&self, target_dir: &Path) -> PathBuf {
        target_dir.join(format!("{}-boot-disk.img", self.kernel_dir_name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    Interactive,
    Headless,
}

#[derive(Debug)]
pub struct ImageError(String);

impl ImageError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImageError {}

#[derive(Debug)]
pub struct UnsupportedRequest(String);

impl UnsupportedRequest {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for UnsupportedRequest {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UnsupportedRequest {}

pub enum Nic {
    Ne2kIsa { multicast: String },
    Ne2kPci,
    Ne2kPciForward { host_port: u16, guest_port: u16 },
}

pub enum BootMedium {
    Disk(PathBuf),
    Kernel { elf: PathBuf, initrd: PathBuf },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Ata,
    Ne2k,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlowSupport {
    pub boot_disk: bool,
}

pub struct SessionSpec {
    pub mode: LaunchMode,
    pub boot: BootMedium,
    pub data_disks: Vec<PathBuf>,
    pub nic: Option<Nic>,
}

pub trait PlatformRunner: Sync {
    fn facts(&self) -> &PlatformFacts;
    fn prepare(&self) -> Result<(), ImageError> {
        Ok(())
    }
    fn emulator_command(&self, spec: &SessionSpec) -> Result<Command, UnsupportedRequest>;
    fn resolve_boot_medium(&self, kernel_elf: &Path) -> Result<BootMedium, ImageError>;
    fn interactive_data_disks(&self) -> Vec<PathBuf>;
    fn supports(&self, capability: Capability) -> bool;
    fn flow_support(&self) -> FlowSupport;
    fn session_ended(&self) {}
}

#[cfg(test)]
mod tests {
    use super::PlatformFacts;
    use std::path::Path;

    const FACTS: PlatformFacts = PlatformFacts {
        name: "test",
        kernel_package: "test-kernel",
        kernel_manifest: "arch/test/Cargo.toml",
        kernel_target_spec: "arch/test/rosx.json",
        user_target_spec: "arch/test/rosx-user.json",
        kernel_dir_name: "test-dir",
        kernel_binary: "test-binary",
        user_dir_name: "test-user",
    };

    #[test]
    fn boot_disk_path_is_the_kernel_dir_name_rule_under_the_target_dir() {
        assert_eq!(
            FACTS.boot_disk_path(Path::new("/build/target")),
            Path::new("/build/target/test-dir-boot-disk.img")
        );
    }
}
