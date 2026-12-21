use std::path::{Path, PathBuf};
use std::time::Duration;
use system::boot_disk;
use tests_integration::arch;
use tests_integration::fat_disk::{built_elf, create_bootable, tools_available, FatDisk};
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const DISK_BYTES: usize = 12 * 1024 * 1024;
const GREETING: &[u8] = b"greetings from the FAT root\n";
const MENU: &[u8] = b"boot files live under /boot\n";
const CONF_NESTING: &[u8] = b"# boot additions\n\nrun /bin/mkdir /fromconf\nconf /more.cfg\n";
const CONF_MORE: &[u8] = b"run /bin/mkdir /nested\n";
const CONF_HANDOFF: &[u8] = b"handoff /bin/shell\n";
const CONF_MALFORMED: &[u8] =
    b"# a comment\n\nstart vfsd\nservice rom:vfsd\nrun /bin/mkdir /fromconf\n";
const CONF_REFUSAL_LIMIT_BYTES: usize = 4096;

fn skip_reason() -> Option<&'static str> {
    if arch::current().facts().name != "x86_32" {
        return Some("the FAT boot disk flow belongs to the x86_32 port");
    }
    if !tools_available() {
        return Some("mtools not installed, skipping the FAT boot disk flow");
    }
    None
}

fn conf_skip_reason() -> Option<&'static str> {
    if !tools_available() {
        return Some("mtools not installed, skipping the conf boot disk flow");
    }
    None
}

fn run(session: &mut QemuSession, command: &str) -> String {
    let mark = session.mark();
    session.send_line(command);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    session.content_since(mark)
}

fn build_boot_disk(staging: &Path, with_apps: bool) -> FatDisk {
    let disk = create_bootable(staging, "boot-disk.img", DISK_BYTES);
    disk.write_seed(GREETING, "::greeting.txt");
    disk.make_directory("::/boot");
    disk.write_seed(MENU, "::/boot/menu.txt");
    disk.install_initrd();
    if with_apps {
        for directory in [boot_disk::Directory::Bin, boot_disk::Directory::Srv] {
            disk.make_directory(&format!("::/{}", directory.name()));
        }
        for app in ["shell", "mkdir"] {
            let directory = boot_disk::directory_of(app).expect("the taxonomy covers the staged apps");
            let elf = built_elf(app);
            disk.copy(&elf, &format!("::{}/{app}", directory.name()));
        }
    }
    disk
}

#[test]
fn boot_disk_mounts_the_root_and_hands_off_the_disk_shell() {
    if !tests_integration::arch::requires_boot_disk("boot_disk_mounts_the_root_and_hands_off_the_disk_shell") {
        return;
    }
    if let Some(reason) = skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), true);

    let mut session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("attach registered ATA", BOOT_BUDGET);
    session.expect_output("mount ok device=ata0d0p0 dir=/", BOOT_BUDGET);
    session.expect_output("[INIT] /srv/pcid not available", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);

    let listing = run(&mut session, "ls");
    assert!(
        listing.contains("greeting.txt"),
        "the FAT root must serve the filesystem: {listing}"
    );
    assert!(
        !listing.contains("vfsd"),
        "the namespace answers from the mounted volume alone: {listing}"
    );

    let boot_listing = run(&mut session, "ls /boot");
    assert!(
        boot_listing.contains("menu.txt"),
        "nested FAT directories must read through the root mount: {boot_listing}"
    );

    run(&mut session, "mkdir /data");
    let listing = run(&mut session, "ls");
    assert!(
        listing.contains("data"),
        "the FAT root mount must be writable: {listing}"
    );
}

#[test]
fn a_conf_file_runs_its_steps_and_nests_into_another_conf() {
    if !tests_integration::arch::requires_boot_disk("a_conf_file_runs_its_steps_and_nests_into_another_conf") {
        return;
    }
    if let Some(reason) = conf_skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), true);
    disk.write_seed(CONF_NESTING, "::/init.cfg");
    disk.write_seed(CONF_MORE, "::/more.cfg");

    let mut session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("mount ok device=ata0d0p0 dir=/", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);

    session.expect_output("rose>", BOOT_BUDGET);
    let boot = session.content_since(0);
    let hand_off = boot
        .find("[INIT] handing over to /bin/shell")
        .expect("the plan still hands over");
    let first = boot
        .find("[INIT] running /bin/mkdir")
        .expect("the conf file ran its mkdir step");
    let second = boot[first + 1..]
        .find("[INIT] running /bin/mkdir")
        .map(|offset| first + 1 + offset)
        .expect("the nested conf file ran its mkdir step");
    assert!(
        first < second && second < hand_off,
        "both mkdir runs must precede the hand-off: first {first}, second {second}, hand-off {hand_off}"
    );

    let listing = run(&mut session, "ls");
    assert!(
        listing.contains("fromconf") && listing.contains("nested"),
        "the conf steps must have created both directories: {listing}"
    );
}

#[test]
fn a_disk_without_an_init_cfg_logs_and_still_reaches_the_shell() {
    if !tests_integration::arch::requires_boot_disk("a_disk_without_an_init_cfg_logs_and_still_reaches_the_shell") {
        return;
    }
    if let Some(reason) = conf_skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), true);

    let session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("[INIT] /init.cfg not available", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);
}

#[test]
fn a_conf_handoff_ends_init_before_the_plans_own_handoff() {
    if !tests_integration::arch::requires_boot_disk("a_conf_handoff_ends_init_before_the_plans_own_handoff") {
        return;
    }
    if let Some(reason) = conf_skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), true);
    disk.write_seed(CONF_HANDOFF, "::/init.cfg");

    let session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("rose>", BOOT_BUDGET);

    let boot = session.content_since(0);
    assert_eq!(
        boot.matches("[INIT] handing over").count(),
        1,
        "the conf hand-off must be the only one: {boot}"
    );
    assert!(
        !boot.contains("[INIT] starting /srv/pcid"),
        "the conf hand-off must end the plan before the service steps: {boot}"
    );
}

#[test]
fn an_oversized_conf_is_refused_and_the_plan_continues() {
    if !tests_integration::arch::requires_boot_disk("an_oversized_conf_is_refused_and_the_plan_continues") {
        return;
    }
    if let Some(reason) = conf_skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), true);
    let oversized = vec![b'#'; CONF_REFUSAL_LIMIT_BYTES + 1];
    disk.write_seed(&oversized, "::/init.cfg");

    let session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("[INIT] /init.cfg too large", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);
}

#[test]
fn a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues() {
    if !tests_integration::arch::requires_boot_disk("a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues") {
        return;
    }
    if let Some(reason) = conf_skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), true);
    disk.write_seed(CONF_MALFORMED, "::/init.cfg");

    let session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("[INIT] /init.cfg:3 malformed step", BOOT_BUDGET);
    session.expect_output("[INIT] /init.cfg:4 malformed step", BOOT_BUDGET);
    session.expect_output("[INIT] running /bin/mkdir", BOOT_BUDGET);
    session.expect_output("mkdir ok /fromconf", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);
}

fn built_boot_disk() -> Option<PathBuf> {
    let image = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target")
        .join("rosx-i486-boot-disk.img");
    image.is_file().then_some(image)
}

#[test]
fn the_built_boot_disk_boots_to_the_disk_shell() {
    if !tests_integration::arch::requires_boot_disk("the_built_boot_disk_boots_to_the_disk_shell") {
        return;
    }
    if arch::current().facts().name != "x86_32" || !tools_available() {
        eprintln!("skipped: the built boot disk belongs to the x86_32 flow with mtools");
        return;
    }
    let Some(image) = built_boot_disk() else {
        eprintln!("skipped: no target/rosx-i486-boot-disk.img, run `cargo xtask build x86_32` first");
        return;
    };
    let mut session = QemuSession::spawn_with_master_disk(&image);
    session.expect_output("mount ok device=ata0d0p0 dir=/", BOOT_BUDGET);
    session.expect_output("[INIT] starting /srv/pcid", BOOT_BUDGET);
    session.expect_output("[INIT] PCI ready", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);

    let listing = run(&mut session, "ls /games");
    assert!(
        listing.contains("snake") && listing.contains("tetris"),
        "the built disk carries the games through /games: {listing}"
    );
}

#[test]
fn a_mounted_root_without_a_shell_falls_back_to_the_rom_shell() {
    if !tests_integration::arch::requires_boot_disk("a_mounted_root_without_a_shell_falls_back_to_the_rom_shell") {
        return;
    }
    if let Some(reason) = skip_reason() {
        eprintln!("skipped: {reason}");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = build_boot_disk(staging.path(), false);

    let mut session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("[ROM] ", BOOT_BUDGET);
    session.expect_output("mount ok device=ata0d0p0 dir=/", BOOT_BUDGET);
    session.expect_output("[INIT] hand-off /bin/shell unavailable", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to rom:shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);
    let boot = session.content_since(0);
    let hand_off = boot
        .find("[INIT] handing over to rom:shell")
        .expect("the fallback hands off to the ROM shell");
    let release = boot
        .find("[ROM] released addr=")
        .expect("the fallback boot releases the ROM too");
    let prompt = boot.find("rose>").expect("the fallback shell reaches its prompt");
    assert!(
        hand_off < release && release < prompt,
        "the release follows the rom:shell hand-off and precedes the prompt: \
         hand-off {hand_off}, release {release}, prompt {prompt}"
    );

    let listing = run(&mut session, "ls");
    assert!(
        listing.contains("greeting.txt"),
        "the fallback shell still sees the mounted FAT root: {listing}"
    );
}

#[test]
fn a_disk_without_an_initrd_panics_naming_the_missing_rom() {
    if !tests_integration::arch::requires_boot_disk("a_disk_without_an_initrd_panics_naming_the_missing_rom") {
        return;
    }
    if !tools_available() {
        eprintln!("skipped: mtools not installed, skipping the absent-initrd flow");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the initrd-less disk");
    let disk = create_bootable(staging.path(), "no-initrd.img", DISK_BYTES);

    let session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("no initrd (INITRD.BIN missing on the boot volume)", BOOT_BUDGET);
    let transcript = session.content_since(0);
    assert!(
        !transcript.contains("rose>"),
        "a kernel without its ROM must never reach a shell: {transcript}"
    );
}
