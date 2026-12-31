use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use runner_core::BootMedium;
use runner_core::Capability;
use runner_core::FlowSupport;
use runner_core::ImageError;
use runner_core::PlatformFacts;
use runner_core::PlatformRunner;
use runner_core::SessionSpec;
use runner_core::UnsupportedRequest;

pub const PINNED_VERSION: &str = "b9df8e0d";

const PINNED_URL: &str = "https://distrib.app/storage/assets/4a1/e0d/cef/3838683bfacab6c0165447f4cf79f3ecf0f66664305025c8d81d7b7/PCSX-Redux-b9df8e0d-linux-x86_64.zip";
const PINNED_SHA256: &str = "45e1a81c93cc213f7ff6d019543944ccb97b0f9172163fe22191fb130c6a9cdc";
const APPIMAGE_MEMBER: &str = "PCSX-Redux-HEAD-x86_64.AppImage";
const KERNEL_LOAD_ADDR: u32 = 0x8001_0000;
const PS_EXE_HEADER_LEN: usize = 2048;
const SIO1_SERVER_PORT: u16 = 45761;
const WRAM_PREFIX: &str = "pcsx-redux-wram-";
const SHM_DIR: &str = "/dev/shm";

static PSX_FACTS: PlatformFacts = PlatformFacts {
    name: "psx",
    kernel_package: "psx",
    kernel_manifest: "arch/mips/psx/Cargo.toml",
    kernel_target_spec: "arch/mips/psx/rosx-psx.json",
    user_target_spec: "arch/mips/psx/rosx-psx-user.json",
    kernel_dir_name: "rosx-psx",
    kernel_binary: "psx",
    user_dir_name: "rosx-psx-user",
};

pub struct PsxRunner;

pub static PSX: PsxRunner = PsxRunner;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("arch/mips/psx-runner sits three levels under the workspace root")
        .to_path_buf()
}

fn resolve_install(env_dir: Option<&std::ffi::OsString>, tools_root: &Path) -> PathBuf {
    match env_dir {
        Some(dir) => PathBuf::from(dir),
        None => tools_root
            .join("pcsx-redux")
            .join(PINNED_VERSION),
    }
}

fn tools_root() -> PathBuf {
    workspace_root().join("target").join("tools")
}

fn emulator_binary(install: &Path) -> PathBuf {
    install.join("usr").join("bin").join("pcsx-redux")
}

fn bios_path(binary: &Path) -> PathBuf {
    binary
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("the emulator binary sits at <install>/usr/bin/pcsx-redux")
        .join("usr")
        .join("share")
        .join("pcsx-redux")
        .join("resources")
        .join("openbios.bin")
}

fn psx_command(binary: &Path, psexe: &Path, disc: &Path, portable_dir: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .arg("-no-gui-log")
        .arg("-no-ui")
        .arg("-interpreter")
        .arg("-8mb")
        .arg("-bios")
        .arg(bios_path(binary))
        .arg("-loadexe")
        .arg(psexe)
        .arg("-iso")
        .arg(disc)
        .arg("-run")
        .arg("-portable")
        .arg(portable_dir);
    command
}

fn disc_image(facts: &PlatformFacts) -> PathBuf {
    workspace_root()
        .join("target")
        .join(facts.user_dir_name)
        .join("disc.iso")
}

fn require_disc_image(disc: &Path) -> Result<(), String> {
    if disc.is_file() {
        Ok(())
    } else {
        Err(format!(
            "the psx disc {} does not exist; run `cargo xtask build psx` first",
            disc.display()
        ))
    }
}

fn sio_portable_dir(port: u16) -> PathBuf {
    tools_root().join(format!("pcsx-portable-{port}"))
}

fn sio_port(value: Option<&std::ffi::OsStr>) -> Result<u16, String> {
    match value {
        None => Ok(SIO1_SERVER_PORT),
        Some(value) => value.to_string_lossy().parse::<u16>().map_err(|err| {
            format!(
                "ROSX_PCSX_SIO1_PORT is set to {:?}, which is not a port number: {err}",
                value
            )
        }),
    }
}

fn sio_config_json(port: u16) -> String {
    r#"{"emulator":{"Debug":{"SIO1Mode":1,"SIO1Server":true,"SIO1ServerPort":__PORT__,"FirstChanceException":0}}}"#
        .replace("__PORT__", &port.to_string())
}

fn write_sio_config(dir: &Path, port: u16) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("pcsx.json"), sio_config_json(port))
}

fn stale_wram_files(shm_dir: &Path, pid_alive: impl Fn(u32) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(shm_dir) else {
        return Vec::new();
    };
    let mut stale = Vec::new();
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        let Some(pid) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(WRAM_PREFIX))
            .and_then(|rest| rest.parse::<u32>().ok())
        else {
            continue;
        };
        if !pid_alive(pid) {
            stale.push(path);
        }
    }
    stale
}

fn pid_is_running(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

fn remove_stale_wram_files() {
    for path in stale_wram_files(Path::new(SHM_DIR), pid_is_running) {
        let _ = std::fs::remove_file(&path);
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn llvm_tool(name: &str) -> Result<PathBuf, ImageError> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|err| {
            ImageError::new(format!(
                "cannot ask rustc for its sysroot to locate {name}: {err}"
            ))
        })?;
    if !sysroot.status.success() {
        return Err(ImageError::new(format!(
            "rustc --print sysroot failed while locating {name}"
        )));
    }
    let root = String::from_utf8_lossy(&sysroot.stdout).trim().to_string();
    let rustlib = Path::new(&root).join("lib").join("rustlib");
    let entries = std::fs::read_dir(&rustlib).map_err(|err| {
        ImageError::new(format!("cannot read {}: {err}", rustlib.display()))
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            ImageError::new(format!(
                "cannot scan {}: {err}",
                rustlib.display()
            ))
        })?;
        let candidate = entry.path().join("bin").join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(ImageError::new(format!(
        "{name} is not in the rustup toolchain at {root}; install the llvm-tools-preview component"
    )))
}

fn rom_image(kernel_elf: &Path, facts: &PlatformFacts) -> Option<PathBuf> {
    let target_dir = kernel_elf.parent()?.parent()?.parent()?;
    Some(target_dir.join(facts.user_dir_name).join("rom.img"))
}

fn elf_entry_point(elf: &[u8]) -> Result<u32, String> {
    if elf.len() < 0x20 || &elf[0..4] != b"\x7fELF" {
        return Err("not an ELF file".to_string());
    }
    if elf[4] != 1 {
        return Err(format!("ELF class {} is not ELF32", elf[4]));
    }
    if elf[5] != 1 {
        return Err("only little-endian ELFs are supported".to_string());
    }
    let entry = u32::from_le_bytes([elf[0x18], elf[0x19], elf[0x1a], elf[0x1b]]);
    Ok(entry)
}

fn pack_psexe(body: &[u8], pc: u32, addr: u32) -> Vec<u8> {
    let mut header = vec![0u8; PS_EXE_HEADER_LEN];
    header[0..8].copy_from_slice(b"PS-X EXE");
    header[0x10..0x14].copy_from_slice(&pc.to_le_bytes());
    header[0x14..0x18].copy_from_slice(&0u32.to_le_bytes());
    header[0x18..0x1c].copy_from_slice(&addr.to_le_bytes());
    header[0x1c..0x20].copy_from_slice(&(body.len() as u32).to_le_bytes());
    header[0x30..0x34].copy_from_slice(&0u32.to_le_bytes());
    header[0x71] = b'A';
    let mut image = header;
    image.extend_from_slice(body);
    image
}

fn parse_rom_base(nm_output: &str) -> Result<u32, String> {
    for line in nm_output.lines() {
        let mut fields = line.split_whitespace();
        let address = fields.next().unwrap_or_default();
        let rest: Vec<&str> = fields.collect();
        if rest.last() == Some(&"_rom_base") {
            return u32::from_str_radix(address, 16)
                .map_err(|_| format!("llvm-nm reports _rom_base at unreadable address {address:?}"));
        }
    }
    Err("llvm-nm reports no _rom_base symbol in the kernel ELF".to_string())
}

fn verify_sha256(sha256sum_output: &str, expected: &str) -> Result<(), String> {
    let actual = sha256sum_output
        .split_whitespace()
        .next()
        .ok_or_else(|| "sha256sum printed no digest".to_string())?;
    if actual == expected {
        Ok(())
    } else {
        Err(format!("the download's sha256 is {actual}, the pin says {expected}"))
    }
}

fn extract_zip(zip: &Path, dest: &Path) -> Result<(), ImageError> {
    let status = match on_path("unzip") {
        Some(tool) => Command::new(tool).arg("-o").arg(zip).arg("-d").arg(dest).status(),
        None => Command::new("python3")
            .args(["-m", "zipfile", "-e"])
            .arg(zip)
            .arg(dest)
            .status(),
    };
    let status = match status {
        Ok(status) => status,
        Err(err) => {
            return Err(ImageError::new(format!(
                "cannot run an unzip tool (unzip, else python3) on {}: {err}",
                zip.display()
            )));
        }
    };
    if !status.success() {
        return Err(ImageError::new(format!(
            "the unzip tool failed to unpack {}",
            zip.display()
        )));
    }
    #[cfg(unix)]
    make_executable(&dest.join(APPIMAGE_MEMBER))?;
    Ok(())
}

#[cfg(unix)]
fn make_executable(appimage: &Path) -> Result<(), ImageError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(appimage, std::fs::Permissions::from_mode(0o755)).map_err(|err| {
        ImageError::new(format!(
            "cannot make {} executable: {err}",
            appimage.display()
        ))
    })
}

impl PlatformRunner for PsxRunner {
    fn facts(&self) -> &PlatformFacts {
        &PSX_FACTS
    }

    fn prepare(&self) -> Result<(), ImageError> {
        remove_stale_wram_files();
        if let Some(dir) = std::env::var_os("ROSX_PCSX_REDUX") {
            let install = PathBuf::from(&dir);
            if emulator_binary(&install).is_file() {
                return Ok(());
            }
            return Err(ImageError::new(format!(
                "ROSX_PCSX_REDUX names {}, but {} is not an extracted PCSX-Redux install",
                install.display(),
                emulator_binary(&install).display()
            )));
        }
        if std::env::consts::OS != "linux" || std::env::consts::ARCH != "x86_64" {
            return Err(ImageError::new(
                "the psx runner downloads the pinned PCSX-Redux only on Linux x86_64; set ROSX_PCSX_REDUX to an extracted install directory",
            ));
        }
        let install = resolve_install(None, &tools_root());
        if emulator_binary(&install).is_file() {
            return Ok(());
        }
        let staging_parent = install.parent().expect("the install dir has a parent");
        std::fs::create_dir_all(staging_parent).map_err(|err| {
            ImageError::new(format!(
                "cannot create {}: {err}",
                staging_parent.display()
            ))
        })?;
        let staging = tempfile::Builder::new()
            .prefix("pcsx-redux-staging-")
            .tempdir_in(staging_parent)
            .map_err(|err| {
                ImageError::new(format!(
                    "cannot create a staging directory under {}: {err}",
                    staging_parent.display()
                ))
            })?;
        let zip = staging.path().join("pcsx-redux.zip");
        let curl = on_path("curl")
            .ok_or_else(|| ImageError::new("curl is not on PATH; the pinned PCSX-Redux cannot be downloaded"))?;
        let status = Command::new(curl)
            .args(["--fail", "--location", "--output"])
            .arg(&zip)
            .arg(PINNED_URL)
            .status()
            .map_err(|err| {
                ImageError::new(format!("cannot run curl to fetch the pinned PCSX-Redux: {err}"))
            })?;
        if !status.success() {
            return Err(ImageError::new(format!(
                "curl failed to fetch {PINNED_URL}"
            )));
        }
        let sha256sum = on_path("sha256sum").ok_or_else(|| {
            ImageError::new("sha256sum is not on PATH; the pinned PCSX-Redux cannot be verified")
        })?;
        let checked = Command::new(sha256sum).arg(&zip).output().map_err(|err| {
            ImageError::new(format!("cannot run sha256sum on {}: {err}", zip.display()))
        })?;
        if !checked.status.success() {
            return Err(ImageError::new(format!(
                "sha256sum failed on {}",
                zip.display()
            )));
        }
        verify_sha256(&String::from_utf8_lossy(&checked.stdout), PINNED_SHA256)
            .map_err(ImageError::new)?;
        extract_zip(&zip, staging.path())?;
        let appimage = staging.path().join(APPIMAGE_MEMBER);
        let status = Command::new(&appimage)
            .arg("--appimage-extract")
            .current_dir(staging.path())
            .status()
            .map_err(|err| {
                ImageError::new(format!(
                    "cannot run {} --appimage-extract: {err}",
                    appimage.display()
                ))
            })?;
        if !status.success() {
            return Err(ImageError::new(format!(
                "{} --appimage-extract failed",
                appimage.display()
            )));
        }
        let extracted = staging.path().join("squashfs-root");
        match std::fs::rename(&extracted, &install) {
            Ok(()) => Ok(()),
            Err(_) if emulator_binary(&install).is_file() => Ok(()),
            Err(err) => Err(ImageError::new(format!(
                "cannot move {} into place at {}: {err}",
                extracted.display(),
                install.display()
            ))),
        }
    }

    fn emulator_command(&self, spec: &SessionSpec) -> Result<Command, UnsupportedRequest> {
        let psexe = match &spec.boot {
            BootMedium::Disk(path) => path,
            BootMedium::Kernel { elf, .. } => {
                return Err(UnsupportedRequest::new(format!(
                    "psx boots one packed PS-EXE, not the bare kernel ELF {}",
                    elf.display()
                )));
            }
        };
        if !spec.data_disks.is_empty() {
            let asked: Vec<String> = spec
                .data_disks
                .iter()
                .map(|disk| disk.display().to_string())
                .collect();
            return Err(UnsupportedRequest::new(format!(
                "psx has no ATA disk controller; asked for data disks: {}",
                asked.join(", ")
            )));
        }
        if spec.nic.is_some() {
            return Err(UnsupportedRequest::new(
                "psx has no network card; asked for a NIC",
            ));
        }
        let env_dir = std::env::var_os("ROSX_PCSX_REDUX");
        let install = resolve_install(env_dir.as_ref(), &tools_root());
        let binary = emulator_binary(&install);
        if !binary.is_file() {
            return Err(UnsupportedRequest::new(format!(
                "PCSX-Redux is not installed at {}; the psx runner's prepare step downloads it, or ROSX_PCSX_REDUX names an extracted install",
                install.display()
            )));
        }
        let port = sio_port(std::env::var_os("ROSX_PCSX_SIO1_PORT").as_deref())
            .map_err(UnsupportedRequest::new)?;
        let disc = disc_image(self.facts());
        require_disc_image(&disc).map_err(UnsupportedRequest::new)?;
        let portable_dir = sio_portable_dir(port);
        write_sio_config(&portable_dir, port).map_err(|err| {
            UnsupportedRequest::new(format!(
                "cannot write the psx SIO1 config into {}: {err}",
                portable_dir.display()
            ))
        })?;
        Ok(psx_command(&binary, psexe, &disc, &portable_dir))
    }

    fn resolve_boot_medium(&self, kernel_elf: &Path) -> Result<BootMedium, ImageError> {
        if !kernel_elf.is_file() {
            return Err(ImageError::new(format!(
                "the psx kernel {} does not exist; run `cargo xtask build psx` first",
                kernel_elf.display()
            )));
        }
        let rom = rom_image(kernel_elf, &PSX_FACTS).ok_or_else(|| {
            ImageError::new(format!(
                "cannot derive the psx ROM path from {}",
                kernel_elf.display()
            ))
        })?;
        if !rom.is_file() {
            return Err(ImageError::new(format!(
                "the psx ROM {} does not exist; run `cargo xtask build psx` first",
                rom.display()
            )));
        }
        let objcopy = llvm_tool("llvm-objcopy")?;
        let nm = llvm_tool("llvm-nm")?;
        let elf_bytes =
            std::fs::read(kernel_elf).map_err(|err| ImageError::new(format!("cannot read {}: {err}", kernel_elf.display())))?;
        let entry = elf_entry_point(&elf_bytes)
            .map_err(|err| ImageError::new(format!("{}: {err}", kernel_elf.display())))?;
        let nm_out = Command::new(&nm).arg(kernel_elf).output().map_err(|err| {
            ImageError::new(format!("cannot run {} on {}: {err}", nm.display(), kernel_elf.display()))
        })?;
        if !nm_out.status.success() {
            return Err(ImageError::new(format!(
                "{} failed on {}",
                nm.display(),
                kernel_elf.display()
            )));
        }
        let rom_base = parse_rom_base(&String::from_utf8_lossy(&nm_out.stdout))
            .map_err(ImageError::new)?;
        let rom_offset = usize::try_from(rom_base)
            .ok()
            .and_then(|base| base.checked_sub(KERNEL_LOAD_ADDR as usize))
            .ok_or_else(|| {
                ImageError::new(format!(
                    "_rom_base {rom_base:#x} is below the kernel load address {KERNEL_LOAD_ADDR:#x}"
                ))
            })?;
        let staging = tempfile::tempdir().map_err(|err| {
            ImageError::new(format!("cannot create a staging directory: {err}"))
        })?;
        let body_path = staging.path().join("body.bin");
        let status = Command::new(&objcopy)
            .args(["-O", "binary"])
            .arg(kernel_elf)
            .arg(&body_path)
            .status()
            .map_err(|err| {
                ImageError::new(format!(
                    "cannot run {} to convert {}: {err}",
                    objcopy.display(),
                    kernel_elf.display()
                ))
            })?;
        if !status.success() {
            return Err(ImageError::new(format!(
                "{} failed to convert {}",
                objcopy.display(),
                kernel_elf.display()
            )));
        }
        let mut body = std::fs::read(&body_path)
            .map_err(|err| ImageError::new(format!("cannot read {}: {err}", body_path.display())))?;
        if body.len() > rom_offset {
            return Err(ImageError::new(format!(
                "the kernel body is {} bytes and overruns the ROM region at {rom_offset}",
                body.len()
            )));
        }
        body.resize(rom_offset, 0);
        let rom_bytes = std::fs::read(&rom)
            .map_err(|err| ImageError::new(format!("cannot read {}: {err}", rom.display())))?;
        body.extend_from_slice(&rom_bytes);
        let image = pack_psexe(&body, entry, KERNEL_LOAD_ADDR);
        let out = workspace_root()
            .join("target")
            .join("rosx-psx-boot.psexe");
        std::fs::write(&out, image)
            .map_err(|err| ImageError::new(format!("cannot write {}: {err}", out.display())))?;
        Ok(BootMedium::Disk(out))
    }

    fn interactive_data_disks(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn supports(&self, _capability: Capability) -> bool {
        false
    }

    fn flow_support(&self) -> FlowSupport {
        FlowSupport { boot_disk: false }
    }

    fn session_ended(&self) {
        let Ok(port) = sio_port(std::env::var_os("ROSX_PCSX_SIO1_PORT").as_deref()) else {
            return;
        };
        let _ = std::fs::remove_dir_all(sio_portable_dir(port));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn args_of(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_psx_build_facts_are_pinned() {
        let facts = PSX.facts();
        assert_eq!(facts.name, "psx");
        assert_eq!(facts.kernel_package, "psx");
        assert_eq!(facts.kernel_manifest, "arch/mips/psx/Cargo.toml");
        assert_eq!(
            facts.kernel_target_spec,
            "arch/mips/psx/rosx-psx.json"
        );
        assert_eq!(
            facts.user_target_spec,
            "arch/mips/psx/rosx-psx-user.json"
        );
        assert_eq!(facts.kernel_dir_name, "rosx-psx");
        assert_eq!(facts.kernel_binary, "psx");
        assert_eq!(facts.user_dir_name, "rosx-psx-user");
    }

    #[test]
    fn the_pinned_command_vector_leaves_safe_mode_for_sio1_raw() {
        let install = Path::new("/opt/pcsx-redux");
        let command = psx_command(
            &emulator_binary(install),
            Path::new("/tmp/boot.psexe"),
            Path::new("/tmp/disc.iso"),
            Path::new("/tmp/pcsx-portable"),
        );
        assert_eq!(
            command.get_program(),
            "/opt/pcsx-redux/usr/bin/pcsx-redux"
        );
        assert_eq!(
            args_of(&command),
            vec![
                "-no-gui-log",
                "-no-ui",
                "-interpreter",
                "-8mb",
                "-bios",
                "/opt/pcsx-redux/usr/share/pcsx-redux/resources/openbios.bin",
                "-loadexe",
                "/tmp/boot.psexe",
                "-iso",
                "/tmp/disc.iso",
                "-run",
                "-portable",
                "/tmp/pcsx-portable",
            ]
        );
    }

    #[test]
    fn a_missing_disc_is_refused_by_name() {
        let err = require_disc_image(Path::new("/nonexistent/rosx-psx-user/disc.iso"))
            .expect_err("refuses");
        assert!(err.contains("/nonexistent/rosx-psx-user/disc.iso"), "{err}");
        assert!(err.contains("cargo xtask build psx"), "{err}");
    }

    #[test]
    fn the_sio1_config_selects_raw_mode_and_parks_first_chance_exceptions() {
        assert_eq!(
            sio_config_json(SIO1_SERVER_PORT),
            r#"{"emulator":{"Debug":{"SIO1Mode":1,"SIO1Server":true,"SIO1ServerPort":45761,"FirstChanceException":0}}}"#
        );
    }

    #[test]
    fn the_sio_port_resolver_defaults_to_the_pinned_value_and_honours_the_override() {
        use std::ffi::OsStr;
        assert_eq!(sio_port(None), Ok(SIO1_SERVER_PORT));
        assert_eq!(sio_port(Some(OsStr::new("45762"))), Ok(45762));
        let bad = sio_port(Some(OsStr::new("nope"))).unwrap_err();
        assert!(bad.contains("ROSX_PCSX_SIO1_PORT"), "{bad}");
        let out_of_range = sio_port(Some(OsStr::new("70000"))).unwrap_err();
        assert!(out_of_range.contains("ROSX_PCSX_SIO1_PORT"), "{out_of_range}");
    }

    #[test]
    fn the_stale_wram_selection_takes_only_the_files_of_dead_pids() {
        let dir = tempfile::tempdir().expect("a temp dir");
        std::fs::write(dir.path().join("pcsx-redux-wram-111"), []).expect("write");
        std::fs::write(dir.path().join("pcsx-redux-wram-222"), []).expect("write");
        std::fs::write(dir.path().join("pcsx-redux-wram-note"), []).expect("write");
        std::fs::write(dir.path().join("memcard1.mcd"), []).expect("write");
        let stale = stale_wram_files(dir.path(), |pid| pid == 111);
        assert_eq!(stale, vec![dir.path().join("pcsx-redux-wram-222")]);
    }

    #[test]
    fn the_stale_wram_selection_of_a_missing_directory_is_empty() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let stale = stale_wram_files(&dir.path().join("nope"), |_| false);
        assert!(stale.is_empty());
    }

    #[test]
    fn the_liveness_oracle_answers_from_proc() {
        assert!(pid_is_running(std::process::id()));
        assert!(!pid_is_running(u32::MAX));
    }

    #[test]
    fn the_ps_exe_header_is_packed_to_the_pinned_layout() {
        let body = b"kernel-body";
        let image = pack_psexe(body, 0x8001_0000, KERNEL_LOAD_ADDR);
        assert_eq!(image.len(), PS_EXE_HEADER_LEN + body.len());
        assert_eq!(&image[0..8], b"PS-X EXE");
        assert_eq!(u32::from_le_bytes(image[0x10..0x14].try_into().unwrap()), 0x8001_0000);
        assert_eq!(u32::from_le_bytes(image[0x14..0x18].try_into().unwrap()), 0);
        assert_eq!(
            u32::from_le_bytes(image[0x18..0x1c].try_into().unwrap()),
            KERNEL_LOAD_ADDR
        );
        assert_eq!(
            u32::from_le_bytes(image[0x1c..0x20].try_into().unwrap()),
            body.len() as u32
        );
        assert_eq!(u32::from_le_bytes(image[0x30..0x34].try_into().unwrap()), 0);
        assert_eq!(image[0x71], b'A');
        assert_eq!(&image[PS_EXE_HEADER_LEN..], body);
    }

    #[test]
    fn the_elf32_entry_point_comes_from_the_header() {
        let mut elf = vec![0u8; 0x40];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 1;
        elf[5] = 1;
        elf[0x18..0x1c].copy_from_slice(&0x8001_0040u32.to_le_bytes());
        assert_eq!(elf_entry_point(&elf).unwrap(), 0x8001_0040);
        assert!(elf_entry_point(b"not an elf").is_err());
        elf[4] = 2;
        assert!(elf_entry_point(&elf).is_err());
        elf[4] = 1;
        elf[5] = 2;
        assert!(elf_entry_point(&elf).is_err());
    }

    #[test]
    fn the_rom_base_symbol_is_read_from_nm_output() {
        assert_eq!(
            parse_rom_base("8001a2c0 A _rom_base\n80010000 T _start\n").unwrap(),
            0x8001_a2c0
        );
        assert_eq!(
            parse_rom_base("8001a2c0 _rom_base\n").unwrap(),
            0x8001_a2c0
        );
        assert!(parse_rom_base("80010000 T _start\n").is_err());
        assert!(parse_rom_base("                 U _rom_base\n").is_err());
    }

    #[test]
    fn the_download_digest_must_match_the_pin() {
        assert!(verify_sha256(
            &format!("{PINNED_SHA256}  pcsx-redux.zip\n"),
            PINNED_SHA256
        )
        .is_ok());
        assert!(verify_sha256("deadbeef  pcsx-redux.zip\n", PINNED_SHA256).is_err());
        assert!(verify_sha256("", PINNED_SHA256).is_err());
    }

    #[test]
    fn the_env_var_names_the_install_and_else_the_pinned_tools_dir() {
        let root = Path::new("/ws");
        assert_eq!(
            resolve_install(Some(&OsString::from("/opt/pcsx")), root),
            PathBuf::from("/opt/pcsx")
        );
        assert_eq!(
            resolve_install(None, root),
            root.join("pcsx-redux").join(PINNED_VERSION)
        );
    }
}
