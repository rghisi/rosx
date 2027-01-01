use std::env;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

mod arch;
mod bench_ab;
mod boot_disk;
mod boot_image;
mod boot_test;
mod check_arch;
mod check_help;
mod check_isa;
mod check_modes;
mod check_skills;
mod check_style;
mod disc;
mod json;
mod records;
mod rom_recipe;
mod rust_scan;

use arch::{ArchSpec, USER_APPS};
use runner_core::BootMedium;
use runner_core::Capability;
use runner_core::LaunchMode;
use runner_core::Nic;
use runner_core::SessionSpec;

const UNSTABLE: [&str; 3] = [
    "-Zbuild-std=core,alloc,compiler_builtins",
    "-Zbuild-std-features=compiler-builtins-mem",
    "-Zjson-target-spec",
];
const WAIT_LOG_ENV: &str = "ROSX_HARNESS_WAIT_LOG";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn cargo() -> Command {
    let mut cmd = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(workspace_root());
    cmd
}

fn run(cmd: &mut Command, description: &str) {
    println!("==> {description}");
    let status = cmd.status().expect("failed to spawn cargo");
    if !status.success() {
        eprintln!("failed: {description}");
        process::exit(status.code().unwrap_or(1));
    }
}

fn build_apps(spec: &ArchSpec) {
    let mut cmd = cargo();
    cmd.arg("build").arg("--release");
    for app in USER_APPS {
        cmd.arg("-p").arg(app);
    }
    cmd.arg("--target").arg(spec.user_target_spec);
    cmd.args(UNSTABLE);
    run(&mut cmd, &format!("build user-space ELF apps for {}", spec.name));
}

fn build_kernel(debug: bool, spec: &ArchSpec) {
    let mut cmd = cargo();
    cmd.arg("build");
    if !debug {
        cmd.arg("--release");
    }
    cmd.arg("-p").arg(spec.kernel_package);
    cmd.arg("--target").arg(spec.kernel_target_spec);
    cmd.args(UNSTABLE);
    run(&mut cmd, &format!("build {} kernel", spec.name));
}

fn launch(boot: BootMedium, spec: &ArchSpec) {
    let runner = runner_registry::find(spec.name).expect("registered arches are runnable");
    runner.prepare().unwrap_or_else(|err| {
        eprintln!("error: {}: {err}", spec.name);
        process::exit(1);
    });
    let session = SessionSpec {
        mode: LaunchMode::Interactive,
        boot,
        data_disks: runner.interactive_data_disks(),
        nic: runner
            .supports(Capability::Ne2k)
            .then_some(Nic::Ne2kPci),
    };
    let mut cmd = runner
        .emulator_command(&session)
        .expect("the interactive session is supported");
    run(&mut cmd, &format!("boot {} in the emulator", spec.name));
    runner.session_ended();
}

fn build_platform(debug: bool, spec: &ArchSpec) {
    let runner = runner_registry::find(spec.name).expect("registered arches are runnable");
    build_apps(spec);
    pack_rom(spec);
    if spec.name == "psx" {
        write_disc(spec);
    }
    build_kernel(debug, spec);
    if runner.flow_support().boot_disk {
        create_boot_disk(debug, spec);
    }
}

const INIT_CFG_NAME: &str = "init.cfg";

fn init_cfg_path(spec: &ArchSpec) -> PathBuf {
    workspace_root()
        .join(spec.kernel_manifest)
        .parent()
        .expect("a kernel manifest path has a parent directory")
        .join("src")
        .join(INIT_CFG_NAME)
}

fn read_init_cfg(spec: &ArchSpec) -> Result<Vec<u8>, String> {
    let path = init_cfg_path(spec);
    std::fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

fn collect_rom_files(
    spec: &ArchSpec,
    roster: &[&'static str],
    init_cfg: Vec<u8>,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Vec<(&'static str, Vec<u8>)> {
    let mut files: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for name in roster {
        if let Some(bytes) = read(name) {
            files.push((name, bytes));
        }
    }
    if rom_recipe::carries_ramdisk(roster, &arch::BOOTSTRAP_APPS) && spec.disc_apps.is_empty() {
        let recipe = rom_recipe::unpack_recipe(roster);
        files.push((rom_recipe::RECIPE_NAME, recipe.into_bytes()));
    }
    files.push((INIT_CFG_NAME, init_cfg));
    files
}

fn pack_rom(spec: &ArchSpec) {
    strip_apps(spec);
    pack_rom_with(spec.rom_apps, spec);
}

fn strip_apps(spec: &ArchSpec) {
    if spec.name != "psx" {
        return;
    }
    let strip = match check_isa::llvm_tool("llvm-strip") {
        Ok(path) => path,
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
    };
    let release_dir = spec.user_release_dir();
    let mut stripped = 0;
    for app in USER_APPS {
        let elf = release_dir.join(app);
        if !elf.is_file() {
            continue;
        }
        let status = Command::new(&strip).arg(&elf).status().unwrap_or_else(|err| {
            eprintln!("failed to spawn {}: {err}", strip.display());
            process::exit(1);
        });
        if !status.success() {
            eprintln!("{} failed to strip {}", strip.display(), elf.display());
            process::exit(status.code().unwrap_or(1));
        }
        stripped += 1;
    }
    println!("==> stripped {stripped} psx user ELFs");
}

fn pack_rom_with(roster: &[&'static str], spec: &ArchSpec) {
    let release_dir = spec.user_release_dir();
    let init_cfg = read_init_cfg(spec).unwrap_or_else(|error| {
        eprintln!("{error}; every platform ships src/init.cfg beside its kernel manifest");
        process::exit(1);
    });
    let mut files = collect_rom_files(spec, roster, init_cfg, |name| {
        let path = release_dir.join(name);
        match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(_) => {
                eprintln!(
                    "missing user ELF {}; run `cargo xtask apps {}` first",
                    path.display(),
                    spec.name
                );
                process::exit(1);
            }
        }
    });
    files.sort_by_key(|(name, _)| *name);
    let pairs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();
    let image = system::rom::encode(&pairs);
    let rom_path = spec.rom_path();
    if let Some(parent) = rom_path.parent() {
        std::fs::create_dir_all(parent).expect("failed to create the ROM directory");
    }
    std::fs::write(&rom_path, image).expect("failed to write ROM image");
    println!("==> packed ROM image {}", rom_path.display());
}

fn create_boot_disk(debug: bool, spec: &ArchSpec) {
    boot_disk::create_boot_disk(debug, spec);
}

fn write_disc(spec: &ArchSpec) {
    let mut directories: Vec<(&'static str, Vec<disc::Entry>)> = system::boot_disk::ALL_DIRECTORIES
        .iter()
        .map(|directory| (directory.name(), Vec::new()))
        .collect();
    directories.push(("tmp", Vec::new()));
    let release_dir = spec.user_release_dir();
    for name in spec.disc_apps {
        let directory = system::boot_disk::directory_of(name).unwrap_or_else(|| {
            eprintln!("app {name} is missing from the system::boot_disk treaty");
            process::exit(1);
        });
        let path = release_dir.join(name);
        let data = std::fs::read(&path).unwrap_or_else(|_| {
            eprintln!(
                "missing user ELF {}; run `cargo xtask build {}` first",
                path.display(),
                spec.name
            );
            process::exit(1);
        });
        directories
            .iter_mut()
            .find(|(dir, _)| *dir == directory.name())
            .expect("every app directory is on the disc")
            .1
            .push(disc::Entry::File {
                name: name.to_string(),
                data,
            });
    }
    let root = disc::Entry::Dir {
        name: "root".to_string(),
        children: directories
            .into_iter()
            .map(|(name, children)| disc::Entry::Dir {
                name: name.to_string(),
                children,
            })
            .collect(),
    };
    let image = disc::write(&root).unwrap_or_else(|error| {
        eprintln!("error: {error}");
        process::exit(1);
    });
    let path = spec.disc_path();
    std::fs::write(&path, image).expect("failed to write the disc image");
    println!("==> wrote the psx disc image {}", path.display());
}

fn create_flashable_image(debug: bool, spec: &ArchSpec) {
    let image = boot_disk::create_boot_disk(debug, spec);
    println!("==> created the {} unified boot disk {}", spec.name, image.display());
}

fn integration_arch() -> &'static ArchSpec {
    match env::var("ROSX_ARCH") {
        Ok(name) => arch::find(&name).unwrap_or_else(|| {
            eprintln!("unsupported ROSX_ARCH: {name}");
            process::exit(2);
        }),
        Err(_) => arch::x86_64(),
    }
}

fn wait_log_path(arch: &ArchSpec) -> PathBuf {
    workspace_root()
        .join("target")
        .join(format!("harness-waits-{}.log", arch.name))
}

fn print_wait_log(arch: &ArchSpec, path: &Path) {
    let contents = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("cannot read harness wait log {}: {err}", path.display()));
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "==> harness expired waits for {}:", arch.name);
    let _ = stdout.write_all(contents.as_bytes());
    let _ = stdout.flush();
}

fn run_tests(arch: &ArchSpec, skip_integration: bool) {
    build_apps(arch);
    pack_rom(arch);
    if !skip_integration && arch.name == "psx" {
        write_disc(arch);
    }
    let mut cmd = cargo();
    cmd.env("ROSX_ARCH", arch.name);
    let wait_log = if skip_integration {
        None
    } else {
        let path = wait_log_path(arch);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("failed to create the harness wait-log directory");
        }
        std::fs::write(&path, "").expect("failed to empty the harness wait log");
        cmd.env(WAIT_LOG_ENV, &path);
        Some(path)
    };
    if !skip_integration && env::var_os("ROSX_KERNEL_ELF").is_none_or(|value| value.is_empty()) {
        build_kernel(false, arch);
        cmd.env("ROSX_KERNEL_ELF", arch.kernel_elf("release"));
    }
    if !skip_integration
        && runner_registry::find(arch.name)
            .expect("registered arches are runnable")
            .flow_support()
            .boot_disk
    {
        boot_image::stage_chain_artifacts(boot_image::Stage2Flavor::for_arch(arch));
    }
    cmd.arg("test").arg("--workspace");
    let description = if skip_integration {
        cmd.arg("--exclude").arg("tests-integration");
        "run unit tests (integration excluded)"
    } else {
        "run all unit tests"
    };
    cmd.arg("--").arg("--test-threads=1");
    println!("==> {description}");
    let status = cmd.status().expect("failed to spawn cargo");
    if let Some(path) = wait_log {
        print_wait_log(arch, &path);
    }
    if !status.success() {
        eprintln!("failed: {description}");
        process::exit(status.code().unwrap_or(1));
    }
}

fn kernel_shuffle_command(extras: &[String]) {
    let seed = match extras {
        [seed] if seed.parse::<u64>().is_ok() => seed,
        _ => {
            eprintln!("kernel-shuffle expects one numeric seed");
            usage();
            process::exit(2);
        }
    };
    let mut cmd = cargo();
    cmd.args(["test", "-p", "kernel", "--", "--test-threads=1", "-Z", "unstable-options", "--shuffle-seed"]);
    cmd.arg(seed);
    run(&mut cmd, &format!("run kernel unit tests shuffled with seed {seed}"));
}

fn check_arch_command() {
    match check_arch::run(&workspace_root()) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(violations) if violations.is_empty() => println!("==> check-arch: dependency arrows and 486 feature floor hold"),
        Ok(violations) => {
            eprintln!("check-arch violations:");
            for violation in &violations {
                eprintln!("  {violation}");
            }
            process::exit(1);
        }
    }
}

fn check_modes_command() {
    match check_modes::run(&workspace_root()) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(violations) if violations.is_empty() => println!("==> check-modes: kernel/ holds no cfg(feature"),
        Ok(violations) => {
            eprintln!("check-modes violations:");
            for violation in &violations {
                eprintln!("  {violation}");
            }
            process::exit(1);
        }
    }
}

fn check_style_command(extras: &[String]) {
    let mut update = false;
    let mut allow_increase: Option<String> = None;
    let mut iter = extras.iter();
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--update-baseline" => update = true,
            "--allow-increase" => allow_increase = iter.next().cloned(),
            other => {
                eprintln!("unknown flag: {other}");
                usage();
                process::exit(2);
            }
        }
    }
    if update {
        match check_style::update_baseline(&workspace_root(), allow_increase.as_deref()) {
            Ok(messages) => messages.iter().for_each(|message| println!("==> {message}")),
            Err(message) => {
                eprintln!("error: {message}");
                process::exit(1);
            }
        }
        return;
    }
    match check_style::run(&workspace_root()) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(violations) if violations.is_empty() => println!("==> check-style: comments, #[allow], unsafe, 32-bit hazards, final newlines and records hold"),
        Ok(violations) => {
            eprintln!("check-style violations:");
            for violation in &violations {
                eprintln!("  {violation}");
            }
            process::exit(1);
        }
    }
}

fn install_hooks_command() {
    let mut cmd = Command::new("git");
    cmd.args(["config", "core.hooksPath", ".githooks"]).current_dir(workspace_root());
    run(&mut cmd, "point core.hooksPath at .githooks");
}

fn decisions_command() {
    match records::list_open(&workspace_root().join("docs")) {
        Ok(lines) => lines.iter().for_each(|line| println!("{line}")),
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
    }
}

fn gate_stages() {
    println!("==> check stage: check-style");
    check_style_command(&[]);
    println!("==> check stage: check-arch");
    check_arch_command();
    println!("==> check stage: check-modes");
    check_modes_command();
    println!("==> check stage: check-skills");
    check_skills_command();
    println!("==> check stage: check-help");
    check_help_command();
    println!("==> check stage: skill-smoke");
    run_skill_smoke();
    println!("==> check stage: check-raw-surface");
    check_raw_surface_command();
    println!("==> check stage: usrlib default surface");
    let mut cmd = cargo();
    cmd.args(["check", "-p", "usrlib"]);
    run(&mut cmd, "the IPC raw surface is crate-private without the raw feature");
    println!("==> check stage: check-isa");
    let spec = arch::find("x86_32").expect("x86_32 is a registered arch");
    build_apps(spec);
    build_kernel(false, spec);
    check_isa_command(spec);
    let psx = arch::find("psx").expect("psx is a registered arch");
    build_apps(psx);
    build_kernel(false, psx);
    check_isa_command(psx);
}

fn check_raw_surface_command() {
    const ALLOWED: [&str; 2] = [
        "apps/waitset/src/main.rs",
        "apps/shell/src/shell.rs",
    ];
    const FORBIDDEN: [&str; 6] = [
        "Syscall::ipc_",
        "ipc_connect_class",
        "ipc_send_value",
        "UserConnectionHandle",
        "UserBindingHandle",
        "UserDataHandle",
    ];
    let root = workspace_root();
    let mut violations: Vec<String> = Vec::new();
    let mut stack = vec![root.join("apps"), root.join("protocol")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if FORBIDDEN.iter().any(|token| text.contains(token))
                    && !ALLOWED.contains(&relative.as_str())
                {
                    violations.push(relative);
                }
            }
        }
    }
    if !violations.is_empty() {
        eprintln!("check-raw-surface violations (the raw IPC surface is crate-private; only apps/waitset and the shell stale probe may name the raw IPC entries, helpers or handle types):");
        for violation in &violations {
            eprintln!("  {violation}");
        }
        process::exit(1);
    }
    println!("    no app or protocol crate outside the two opt-ins names a raw IPC entry, helper or handle type");
}

fn run_skill_smoke() {
    let status = Command::new("bash")
        .arg(workspace_root().join("xtask/skill-smoke.sh"))
        .status()
        .expect("bash is available");
    if !status.success() {
        process::exit(1);
    }
}

fn check_skills_command() {
    match check_skills::run(&workspace_root()) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(violations) if violations.is_empty() => println!("==> check-skills: skill files, the AGENTS.md index and SKILLS.md agree"),
        Ok(violations) => {
            eprintln!("check-skills violations:");
            for violation in &violations {
                eprintln!("  {violation}");
            }
            process::exit(1);
        }
    }
}

fn check_help_command() {
    match check_help::run(&workspace_root()) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(violations) if violations.is_empty() => println!("==> check-help: every app in APP_DIRECTORIES ships a help spec"),
        Ok(violations) => {
            eprintln!("check-help violations:");
            for violation in &violations {
                eprintln!("  {violation}");
            }
            process::exit(1);
        }
    }
}

fn check_command() {
    gate_stages();
    println!("==> check stage: tests");
    run_tests(arch::x86_64(), true);
    println!("==> check stage: tests-integration unit tests");
    let mut cmd = cargo();
    cmd.args(["test", "-p", "tests-integration", "--lib", "--", "--test-threads=1"]);
    run(&mut cmd, "run the integration crate's own unit tests (no QEMU needed)");
    println!("==> check: all stages green");
}

const DEFAULT_VERIFY_PORTS: [&str; 2] = ["x86_64", "x86_64-mmu"];

struct VerifySelection {
    ports: Vec<&'static ArchSpec>,
    boot_test: bool,
}

fn parse_verify_args(args: &[String]) -> Result<VerifySelection, String> {
    let mut all = false;
    let mut boot_test = false;
    let mut named_ports = Vec::new();
    for arg in args {
        match arg.as_str() {
            "all" => all = true,
            "--boot-test" => boot_test = true,
            _ => {
                let spec = arch::find(arg).ok_or_else(|| arg.clone())?;
                named_ports.push(spec.name);
            }
        }
    }
    if all {
        boot_test = true;
    }
    let ports = arch::all_specs()
        .iter()
        .filter(|spec| {
            all || DEFAULT_VERIFY_PORTS.contains(&spec.name) || named_ports.contains(&spec.name)
        })
        .collect();
    Ok(VerifySelection { ports, boot_test })
}

fn build_verify_port(spec: &ArchSpec) {
    println!("==> verify stage: build {}", spec.name);
    build_apps(spec);
    pack_rom(spec);
    build_kernel(false, spec);
    if runner_registry::find(spec.name)
        .expect("registered arches are runnable")
        .flow_support()
        .boot_disk
    {
        create_boot_disk(false, spec);
        boot_disk::prepare_medium(false, spec);
    }
}

fn verify_scope_line(selection: &VerifySelection) -> String {
    let mut ran = vec!["gate"];
    ran.extend(selection.ports.iter().map(|spec| spec.name));
    if selection.boot_test {
        ran.push("boot-test");
    }
    let mut left: Vec<&'static str> = arch::all_specs()
        .iter()
        .map(|spec| spec.name)
        .filter(|name| !selection.ports.iter().any(|spec| spec.name == *name))
        .collect();
    if !selection.boot_test {
        left.push("boot-test");
    }
    if left.is_empty() {
        left.push("none");
    }
    format!(
        "==> verify scope: ran {}; left to CI: {}",
        ran.join(", "),
        left.join(", ")
    )
}

fn verify_command(selection: VerifySelection) {
    if env::var_os("ROSX_KERNEL_ELF").is_some_and(|value| !value.is_empty()) {
        eprintln!(
            "verify builds each arch's kernel itself; unset ROSX_KERNEL_ELF (it exists for the by-hand cargo test flow)"
        );
        process::exit(2);
    }
    gate_stages();
    if selection.boot_test {
        for name in ["x86_32", "x86_64"] {
            if selection.ports.iter().any(|spec| spec.name == name) {
                continue;
            }
            build_verify_port(arch::find(name).expect("boot-test ports are registered"));
        }
    }
    for spec in &selection.ports {
        build_verify_port(spec);
        println!("==> verify stage: integration {}", spec.name);
        run_tests(spec, false);
    }
    if selection.boot_test {
        println!("==> verify stage: boot-test");
        let skipped = boot_test::run_boot_test();
        if skipped > 0 {
            eprintln!("verify: boot-test skipped {skipped} checkpoint(s)");
            process::exit(1);
        }
    }
    println!("{}", verify_scope_line(&selection));
}

fn check_isa_command(spec: &ArchSpec) {
    match spec.name {
        "x86_32" => check_486_isa(spec),
        "psx" => check_mips1_isa(spec),
        name => {
            eprintln!(
                "check-isa audits the x86_32 486 baseline and the psx MIPS I baseline; {name} carries no such pin"
            );
            process::exit(2);
        }
    }
}

fn check_486_isa(spec: &ArchSpec) {
    let elfs: Vec<&str> = USER_APPS.to_vec();
    match check_isa::run_check_isa(spec, &elfs) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(failures) => {
            if failures.is_empty() {
                println!("==> check-isa {}: kernel and {} user ELFs are 486-clean", spec.name, elfs.len());
                return;
            }
            eprintln!("non-486 mnemonics found:");
            for failure in &failures {
                eprintln!("  {failure}");
            }
            process::exit(1);
        }
    }
}

fn check_mips1_isa(spec: &ArchSpec) {
    let elfs: Vec<&str> = USER_APPS.to_vec();
    match check_isa::run_check_isa_mips(spec, &elfs) {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(failures) => {
            if failures.is_empty() {
                println!("==> check-isa {}: kernel and {} user ELFs are MIPS I-clean", spec.name, elfs.len());
                return;
            }
            eprintln!("MIPS I violations found:");
            for failure in &failures {
                eprintln!("  {failure}");
            }
            process::exit(1);
        }
    }
}

fn check_isa_bootloader_command() {
    match check_isa::run_check_isa_bootloader() {
        Err(message) => {
            eprintln!("error: {message}");
            process::exit(1);
        }
        Ok(failures) => {
            if failures.is_empty() {
                println!(
                    "==> check-isa bootloader: {} bootloader ELFs are 486-clean",
                    check_isa::BOOTLOADER_ELF_NAMES.len()
                );
                return;
            }
            eprintln!("non-486 mnemonics found:");
            for failure in &failures {
                eprintln!("  {failure}");
            }
            process::exit(1);
        }
    }
}

fn usage() {
    eprintln!(
        "usage: cargo xtask <build [x86_64|x86_64-mmu|x86_32|riscv64|riscv32|psx] [--debug] | run [x86_64|x86_64-mmu|x86_32|riscv64|riscv32|psx] [--debug] | image [x86_64|x86_64-mmu|x86_32] [--debug] | apps [x86_64|x86_32|riscv64|riscv32|psx] | rom [x86_64|x86_32|riscv64|riscv32|psx] | check-isa [x86_32|psx] | check-isa bootloader | check-arch | check-modes | check-skills | check-style [--update-baseline [--allow-increase <reason>]] | kernel-shuffle <seed> | decisions | install-hooks | check | verify [all | <port>...] [--boot-test] | test [--skip-integration] | boot-image [32|64|floppy] | boot-test | boot-artifacts [x86_64|x86_64-mmu|x86_32] | bench-ab [--rounds <n> (default 1 under icount, else 3; minimum 2 outside icount)] [--accel kvm|tcg] [--icount|--no-icount] [--expect <pct>] <elf-a> <elf-b>>"
    );
}

fn parse_optional_flag(extras: &[String], flag: &str) -> bool {
    let mut found = false;
    for arg in extras {
        if arg == flag && !found {
            found = true;
        } else {
            eprintln!("unknown flag: {arg}");
            usage();
            process::exit(2);
        }
    }
    found
}

fn split_arch(extras: &[String]) -> (&'static ArchSpec, &[String]) {
    match extras.first() {
        Some(token) if !token.starts_with('-') => match arch::find(token) {
            Some(spec) => (spec, &extras[1..]),
            None => {
                eprintln!("unsupported arch: {token}");
                usage();
                process::exit(2);
            }
        },
        _ => (arch::x86_64(), extras),
    }
}

fn require_no_extras(extras: &[String]) {
    if let Some(arg) = extras.first() {
        eprintln!("unknown flag: {arg}");
        usage();
        process::exit(2);
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let subcommand = args.first().map(String::as_str).unwrap_or("build");
    let extras = args.get(1..).unwrap_or(&[]);
    match subcommand {
        "apps" => {
            let (spec, rest) = split_arch(extras);
            require_no_extras(rest);
            build_apps(spec);
        }
        "build" => {
            let (spec, rest) = split_arch(extras);
            let debug = parse_optional_flag(&rest, "--debug");
            build_platform(debug, spec);
            boot_disk::prepare_medium(debug, spec);
        }
        "run" => {
            let (spec, rest) = split_arch(extras);
            let debug = parse_optional_flag(&rest, "--debug");
            build_platform(debug, spec);
            let boot = boot_disk::prepare_medium(debug, spec);
            launch(boot, spec);
        }
        "image" => {
            let (spec, rest) = split_arch(extras);
            let debug = parse_optional_flag(&rest, "--debug");
            if !runner_registry::find(spec.name)
                .expect("registered arches are runnable")
                .flow_support()
                .boot_disk
            {
                eprintln!("{} has no boot disk to make flashable", spec.name);
                process::exit(2);
            }
            build_apps(spec);
            pack_rom(spec);
            build_kernel(debug, spec);
            create_flashable_image(debug, spec);
        }
        "rom" => {
            let (spec, rest) = split_arch(extras);
            require_no_extras(rest);
            pack_rom(spec);
        }
        "check-isa" => {
            if extras.first().map(String::as_str) == Some("bootloader") {
                check_isa_bootloader_command();
            } else {
                let (spec, rest) = split_arch(extras);
                require_no_extras(rest);
                check_isa_command(spec);
            }
        }
        "test" => {
            let skip_integration = parse_optional_flag(extras, "--skip-integration");
            run_tests(&integration_arch(), skip_integration);
            if !skip_integration {
                boot_test::run_boot_test();
            }
        }
        "check-style" => check_style_command(extras),
        "install-hooks" => {
            require_no_extras(extras);
            install_hooks_command();
        }
        "decisions" => {
            require_no_extras(extras);
            decisions_command();
        }
        "kernel-shuffle" => kernel_shuffle_command(extras),
        "check-skills" => {
            require_no_extras(extras);
            check_skills_command();
        }
        "check-arch" => {
            require_no_extras(extras);
            check_arch_command();
        }
        "check-modes" => {
            require_no_extras(extras);
            check_modes_command();
        }
        "check" => {
            require_no_extras(extras);
            check_command();
        }
        "verify" => {
            let selection = parse_verify_args(extras).unwrap_or_else(|arg| {
                eprintln!("unknown argument: {arg}");
                usage();
                process::exit(2);
            });
            verify_command(selection);
        }
        "boot-image" => {
            if extras.len() != 1 {
                eprintln!("boot-image expects exactly one of: 32, 64, floppy");
                usage();
                process::exit(2);
            }
            boot_image::boot_image_command(&extras[0]);
        }
        "boot-test" => {
            require_no_extras(extras);
            boot_test::run_boot_test();
        }
        "boot-artifacts" => {
            let (spec, rest) = split_arch(extras);
            require_no_extras(rest);
            boot_image::stage_chain_artifacts(boot_image::Stage2Flavor::for_arch(spec));
        }
        "bench-ab" => bench_ab::bench_ab_command(extras),
        "help" | "--help" | "-h" => usage(),
        other => {
            eprintln!("unknown subcommand: {other}");
            usage();
            process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::collect_rom_files;
    use super::parse_verify_args;
    use super::read_init_cfg;
    use super::rom_recipe;
    use super::verify_scope_line;
    use super::VerifySelection;
    use crate::arch;
    use runner_core::PlatformFacts;

    const BEYOND_BOOTSTRAP: [&str; 3] = ["shell", "init", "ps"];

    static ABSENT_PLATFORM: PlatformFacts = PlatformFacts {
        name: "absent-platform",
        kernel_package: "absent-kernel",
        kernel_manifest: "arch/absent/Cargo.toml",
        kernel_target_spec: "arch/absent/absent.json",
        user_target_spec: "arch/absent/absent-user.json",
        kernel_dir_name: "absent",
        kernel_binary: "absent",
        user_dir_name: "absent-user",
    };

    fn parse_verify(args: &[&str]) -> VerifySelection {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        parse_verify_args(&args).expect("valid verify arguments")
    }

    fn verify_port_names(selection: &VerifySelection) -> Vec<&'static str> {
        selection.ports.iter().map(|spec| spec.name).collect()
    }

    #[test]
    fn a_roster_beyond_the_bootstrap_packs_a_recipe_of_mkdir_and_copy_lines() {
        let spec = arch::ArchSpec {
            facts: &ABSENT_PLATFORM,
            rom_apps: &BEYOND_BOOTSTRAP,
            disc_apps: &[],
        };
        let files = collect_rom_files(
            &spec,
            &BEYOND_BOOTSTRAP,
            b"service rom:vfsd VFS\n".to_vec(),
            |name| Some(name.as_bytes().to_vec()),
        );
        let pairs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice()))
            .collect();
        let image = system::rom::encode(&pairs);
        let parsed = system::rom::RomImage::parse(&image).expect("the packed image parses");
        let recipe = parsed
            .files()
            .find(|entry| entry.name == rom_recipe::RECIPE_NAME)
            .expect("the recipe is packed");
        let text =
            core::str::from_utf8(&image[recipe.offset..recipe.offset + recipe.len])
                .expect("the recipe is text");
        let mut copies = 0;
        for (number, line) in text.lines().enumerate() {
            match line.split_once(' ') {
                Some(("mkdir", path)) => assert!(path.starts_with('/'), "line {number} {line:?}"),
                Some(("copy", rest)) => {
                    let (source, destination) = rest
                        .split_once(' ')
                        .unwrap_or_else(|| panic!("line {number} {line:?} has no destination"));
                    assert!(source.starts_with("rom:"), "line {number} {line:?}");
                    assert!(destination.starts_with('/'), "line {number} {line:?}");
                    copies += 1;
                }
                other => panic!("line {number} {line:?} has neither shape: {other:?}"),
            }
        }
        assert_eq!(copies, BEYOND_BOOTSTRAP.len(), "the packed recipe copies the roster");
    }

    #[test]
    fn a_bootstrap_only_roster_packs_no_recipe() {
        let spec = arch::ArchSpec {
            facts: &ABSENT_PLATFORM,
            rom_apps: &arch::BOOTSTRAP_APPS,
            disc_apps: &[],
        };
        let files = collect_rom_files(
            &spec,
            &arch::BOOTSTRAP_APPS,
            b"service rom:vfsd VFS\n".to_vec(),
            |name| Some(name.as_bytes().to_vec()),
        );
        assert!(files.iter().all(|(name, _)| *name != rom_recipe::RECIPE_NAME));
    }

    #[test]
    fn a_disc_booting_port_packs_no_recipe_even_beyond_the_bootstrap() {
        let spec = arch::ArchSpec {
            facts: &ABSENT_PLATFORM,
            rom_apps: &["init", "sio1d"],
            disc_apps: &["init", "sio1d", "shell"],
        };
        let files = collect_rom_files(
            &spec,
            spec.rom_apps,
            b"handoff rom:shell\n".to_vec(),
            |name| Some(name.as_bytes().to_vec()),
        );
        assert!(files.iter().all(|(name, _)| *name != rom_recipe::RECIPE_NAME));
    }

    #[test]
    fn a_roster_only_rom_carries_the_init_cfg_entry() {
        let spec = arch::ArchSpec {
            facts: &ABSENT_PLATFORM,
            rom_apps: &[],
            disc_apps: &[],
        };
        let files = collect_rom_files(&spec, &[], b"handoff rom:shell\n".to_vec(), |_| None);
        let pairs: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice()))
            .collect();
        let image = system::rom::encode(&pairs);
        let parsed = system::rom::RomImage::parse(&image).expect("the packed image parses");
        let entry = parsed
            .files()
            .find(|entry| entry.name == "init.cfg")
            .expect("init.cfg is packed");
        assert_eq!(
            &image[entry.offset..entry.offset + entry.len],
            b"handoff rom:shell\n",
            "the packed init.cfg carries the bytes verbatim"
        );
    }

    #[test]
    fn a_missing_init_cfg_file_errors_naming_its_path() {
        let spec = arch::ArchSpec {
            facts: &ABSENT_PLATFORM,
            rom_apps: &[],
            disc_apps: &[],
        };
        let error = read_init_cfg(&spec).expect_err("arch/absent has no src/init.cfg");
        assert!(
            error.contains("arch/absent/src/init.cfg"),
            "the error names the path it could not read: {error}"
        );
    }

    #[test]
    fn every_registered_platform_ships_its_init_cfg() {
        for spec in arch::all_specs() {
            let bytes = read_init_cfg(spec)
                .unwrap_or_else(|error| panic!("{}: {error}", spec.name));
            assert!(!bytes.is_empty(), "{} ships an empty init.cfg", spec.name);
        }
    }

    #[test]
    fn the_x86_64_ports_share_one_init_cfg() {
        let x86_64 = arch::find("x86_64").expect("x86_64 is a registered arch");
        let twin = arch::find("x86_64-mmu").expect("x86_64-mmu is a registered arch");
        assert_eq!(
            x86_64.user_dir_name, twin.user_dir_name,
            "the ports share one ROM path through the user dir"
        );
        assert_eq!(
            read_init_cfg(x86_64).expect("x86_64 ships an init.cfg"),
            read_init_cfg(twin).expect("x86_64-mmu ships an init.cfg"),
            "one init.cfg rides the shared ROM; the ports may share it only while \
             their files are equal (docs/todo/x86-64-ports-share-one-rom-path.md)"
        );
    }

    #[test]
    fn verify_without_arguments_selects_default_ports_without_boot_test() {
        let selection = parse_verify(&[]);
        assert_eq!(verify_port_names(&selection), ["x86_64", "x86_64-mmu"]);
        assert!(!selection.boot_test);
    }

    #[test]
    fn verify_named_ports_extend_the_defaults_in_registry_order() {
        let selection = parse_verify(&["psx", "x86_32"]);
        assert_eq!(
            verify_port_names(&selection),
            ["x86_64", "x86_64-mmu", "x86_32", "psx"]
        );
        assert!(!selection.boot_test);
    }

    #[test]
    fn verify_boot_test_flag_keeps_the_default_ports() {
        let selection = parse_verify(&["--boot-test"]);
        assert_eq!(verify_port_names(&selection), ["x86_64", "x86_64-mmu"]);
        assert!(selection.boot_test);
    }

    #[test]
    fn verify_all_selects_every_port_and_the_boot_test() {
        let selection = parse_verify(&["all"]);
        assert_eq!(
            verify_port_names(&selection),
            ["x86_64", "x86_64-mmu", "x86_32", "riscv64", "riscv32", "psx"]
        );
        assert!(selection.boot_test);
    }

    #[test]
    fn verify_repeated_ports_run_once() {
        let selection = parse_verify(&["x86_32", "x86_32"]);
        assert_eq!(
            verify_port_names(&selection),
            ["x86_64", "x86_64-mmu", "x86_32"]
        );
    }

    #[test]
    fn verify_named_default_port_runs_once() {
        let selection = parse_verify(&["x86_64-mmu"]);
        assert_eq!(verify_port_names(&selection), ["x86_64", "x86_64-mmu"]);
    }

    #[test]
    fn verify_all_with_other_valid_arguments_means_all() {
        let selection = parse_verify(&["x86_32", "all"]);
        assert_eq!(
            verify_port_names(&selection),
            ["x86_64", "x86_64-mmu", "x86_32", "riscv64", "riscv32", "psx"]
        );
        assert!(selection.boot_test);
    }

    #[test]
    fn verify_unknown_argument_is_rejected() {
        let args = vec!["nonsense".to_string()];
        assert_eq!(
            parse_verify_args(&args).err(),
            Some("nonsense".to_string())
        );
        let args = vec!["all".to_string(), "nonsense".to_string()];
        assert_eq!(
            parse_verify_args(&args).err(),
            Some("nonsense".to_string())
        );
    }

    #[test]
    fn verify_scope_line_names_the_default_run_and_ci_remainder() {
        let selection = parse_verify(&[]);
        assert_eq!(
            verify_scope_line(&selection),
            "==> verify scope: ran gate, x86_64, x86_64-mmu; left to CI: x86_32, riscv64, riscv32, psx, boot-test"
        );
    }

    #[test]
    fn verify_scope_line_names_boot_test_ran_and_no_ci_remainder() {
        let selection = parse_verify(&["all"]);
        assert_eq!(
            verify_scope_line(&selection),
            "==> verify scope: ran gate, x86_64, x86_64-mmu, x86_32, riscv64, riscv32, psx, boot-test; left to CI: none"
        );
    }
}
