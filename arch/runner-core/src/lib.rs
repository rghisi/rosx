use std::path::Path;
use std::path::PathBuf;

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