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
fn the_mastered_iso_lists_whole_and_refuses_mount_until_an_engine_reads_it() {
    if !tests_integration::arch::requires_boot_disk(
        "the_mastered_iso_lists_whole_and_refuses_mount_until_an_engine_reads_it",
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
    let reply = run(
        &mut session,
        "mount ata0d1 /cd",
        "mount failed: Vfs(NotFormatted)",
    );
    assert!(
        reply.contains("NotFormatted"),
        "today's probe must refuse the iso honestly: {reply}"
    );
}
