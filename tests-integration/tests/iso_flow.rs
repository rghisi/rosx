use std::time::Duration;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(90);
const OP_BUDGET: Duration = Duration::from_secs(60);
const SECTOR_BYTES: usize = 512;
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fs/iso9660/fixtures/rosx-test.iso"
);

fn run(session: &mut QemuSession, command: &str, needle: &str) -> String {
    let mark = session.mark();
    session.send_line(command);
    session.expect_output_since(mark, needle, OP_BUDGET);
    if needle != "rose>" {
        session.expect_output_since(mark, "rose>", OP_BUDGET);
    }
    session.content_since(mark)
}

#[test]
fn the_mastered_iso_mounts_lists_and_reads_through_the_shell() {
    if !tests_integration::arch::requires_boot_disk(
        "the_mastered_iso_mounts_lists_and_reads_through_the_shell",
    ) {
        return;
    }
    let volume_dir = tempfile::tempdir().expect("tempdir for the iso copy");
    let disk = volume_dir.path().join("cd.iso");
    std::fs::copy(FIXTURE, &disk).expect("copy the committed iso fixture");
    let sectors = (std::fs::metadata(&disk)
        .expect("stat the iso copy")
        .len()
        / SECTOR_BYTES as u64) as u64;

    let mut session = QemuSession::spawn_with_hdd_disk(&disk);
    session.expect_output("[ATAD] ata0 drive1 ready:", BOOT_BUDGET);
    session.expect_output("[BLOCKD] ready", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);

    let listing = run(&mut session, "attach ata", "attach registered ata");
    assert!(
        listing.contains("ata0d1  ") && listing.contains(&format!("{sectors}x{SECTOR_BYTES}")),
        "the mastered image must be listed whole as ata0d1: {listing}"
    );
    assert!(
        !listing.contains("ata0d1p"),
        "an image without an MBR must not produce slices: {listing}"
    );

    run(&mut session, "mkdir /cd", "mkdir ok /cd");
    run(
        &mut session,
        "mount ata0d1 /cd",
        "mount ok device=ata0d1 dir=/cd",
    );

    let listing = run(&mut session, "ls /cd", "rose>");
    for name in [
        "data.bin",
        "empty.txt",
        "hello.txt",
        "init.cfg",
        "longer_n.tex",
        "many",
        "nested",
        "readme.txt",
        "shell",
    ] {
        assert!(listing.contains(name), "the root must list {name}: {listing}");
    }

    let listing = run(&mut session, "ls /cd/nested", "rose>");
    assert!(
        listing.contains("deep.txt"),
        "the nested directory must list its file: {listing}"
    );

    let content = run(&mut session, "cat /cd/hello.txt", "hello from the disc");
    assert!(
        content.contains("hello from the disc"),
        "the text file must read back through the mount: {content}"
    );
    let content = run(&mut session, "cat /cd/init.cfg", "init config");
    assert!(
        content.contains("init config"),
        "the second text file must read back too: {content}"
    );

    run(
        &mut session,
        "mkdir /cd/x",
        "mkdir failed: Vfs(Unsupported)",
    );
    run(
        &mut session,
        "rm /cd/hello.txt",
        "rm failed: Vfs(Unsupported)",
    );

    let listing = run(&mut session, "ls /cd", "rose>");
    assert!(
        listing.contains("hello.txt"),
        "the refused removal must leave the file in place: {listing}"
    );
}
