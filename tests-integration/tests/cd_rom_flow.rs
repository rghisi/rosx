use std::time::Duration;
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(120);
const READ_BUDGET: Duration = Duration::from_secs(240);
const BLOCK_BYTES: u64 = 2048;

fn workspace_path(relative: &str) -> String {
    format!(
        "{}{relative}",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../")
    )
}

fn host_size(path: &str, hint: &str) -> u64 {
    std::fs::metadata(path)
        .unwrap_or_else(|error| {
            panic!("{path} is unreadable ({error}); {hint}");
        })
        .len()
}

fn run(session: &mut QemuSession, command: &str, needle: &str) -> String {
    let mark = session.mark();
    session.send_line(command);
    session.expect_output_since(mark, needle, OP_BUDGET);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    session.content_since(mark)
}

#[test]
fn the_psx_cd_rom_mounts_and_reads_the_mastered_app_set() {
    if tests_integration::arch::current().facts().name != "psx" {
        return;
    }
    let disc = workspace_path("target/rosx-psx-user/disc.iso");
    let mem = workspace_path("target/rosx-psx-user/release/mem");
    let disc_blocks = host_size(&disc, "run `cargo xtask build psx` first") / BLOCK_BYTES;
    let host_mem_bytes = host_size(&mem, "run `cargo xtask build psx` first");

    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);

    session.send_line("/srv/cdd &");
    session.expect_output("[CDD] CD-ROM ready", READ_BUDGET);
    session.send_line("/srv/blockd &");
    session.expect_output("[BLOCKD] ready", OP_BUDGET);

    let listing = run(&mut session, "attach cd", "attach registered cd");
    assert!(
        listing.contains("cd0d0"),
        "the mastered image must be listed as cd0d0: {listing}"
    );
    assert!(
        listing.contains(&format!("{disc_blocks}x{BLOCK_BYTES}")),
        "cd0d0 must carry the whole disc ({disc_blocks} blocks): {listing}"
    );

    run(&mut session, "mkdir /cd", "mkdir ok /cd");
    run(
        &mut session,
        "mount cd0d0 /cd",
        "mount ok device=cd0d0 dir=/cd",
    );

    let mark = session.mark();
    session.send_line("wc /cd/bin/mem");
    session.expect_output_since(mark, "rose>", READ_BUDGET);
    let report = session.content_since(mark);
    let bytes = report
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 3 {
                fields[2].parse::<u64>().ok()
            } else {
                None
            }
        })
        .next()
        .unwrap_or_else(|| panic!("wc must report one line of counts: {report}"));
    assert_eq!(
        bytes, host_mem_bytes,
        "the disc's /bin/mem must carry the host ELF's length (wc counts): {report}; \
         if the host number is roughly double the disc's, `cargo xtask check` rebuilt \
         the psx user apps unstripped after `cargo xtask build psx` stripped them — \
         run `cargo xtask build psx` again before the suite (docs/todo/psx-gate-rebuild-unstrips-release-elfs.md)"
    );
}
