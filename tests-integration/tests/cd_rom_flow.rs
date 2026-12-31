use std::time::Duration;
use system::args::{MAX_ARGUMENT_BYTES, MAX_ARGUMENT_COUNT};
use system::boot_disk::{PSX_APPS, directory_of};
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(240);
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

fn content_checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2_166_136_261u32, |checksum, byte| {
        (checksum ^ u32::from(*byte)).wrapping_mul(16_777_619)
    })
}

fn expected_files() -> Vec<(String, usize, u32)> {
    PSX_APPS
        .iter()
        .map(|name| {
            let directory = directory_of(name).unwrap_or_else(|| {
                panic!("the disc roster app {name} has no directory")
            });
            let guest = format!("{}/{name}", directory.path());
            let host = workspace_path(&format!("target/rosx-psx-user/release/{name}"));
            let bytes = std::fs::read(&host).unwrap_or_else(|error| {
                panic!("{host} is unreadable ({error}); run `cargo xtask build psx` first")
            });
            (guest, bytes.len(), content_checksum(&bytes))
        })
        .collect()
}

fn checksum_command(files: &[&str]) -> String {
    let mut command = String::from("wc --checksum");
    for file in files {
        command.push(' ');
        command.push_str(file);
    }
    command
}

fn checksum_command_fits(files: &[&str]) -> bool {
    let argument_count = files.len() + 2;
    let encoded_size = "wc".len()
        + "--checksum".len()
        + files.iter().map(|file| file.len()).sum::<usize>()
        + argument_count;
    argument_count <= MAX_ARGUMENT_COUNT && encoded_size <= MAX_ARGUMENT_BYTES
}

fn checksum_batches(expected: &[(String, usize, u32)]) -> Vec<Vec<&str>> {
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    for (guest, _, _) in expected {
        let mut candidate = batch.clone();
        candidate.push(guest.as_str());
        if !batch.is_empty() && !checksum_command_fits(&candidate) {
            batches.push(batch);
            candidate = vec![guest.as_str()];
        }
        assert!(
            checksum_command_fits(&candidate),
            "one checksum argument exceeds the kernel argv limits: {guest}"
        );
        batch = candidate;
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    batches
}

#[test]
fn the_psx_boot_plan_boots_from_the_cd_rom() {
    if tests_integration::arch::current().facts().name != "psx" {
        return;
    }
    let disc = workspace_path("target/rosx-psx-user/disc.iso");
    let mem = workspace_path("target/rosx-psx-user/release/mem");
    let disc_blocks = host_size(&disc, "run `cargo xtask build psx` first") / BLOCK_BYTES;
    let host_mem_bytes = host_size(&mem, "run `cargo xtask build psx` first");

    let mut session = QemuSession::spawn();
    let boot = {
        let start = session.mark();
        session.expect_output("rose>", BOOT_BUDGET);
        session.content_since(start)
    };

    for banner in [
        "[CDD] CD-ROM ready",
        "[BLOCKD] ready",
        "attach registered cd",
        &format!("{disc_blocks}x{BLOCK_BYTES}"),
        "mount ok device=cd0d0",
    ] {
        assert!(
            boot.contains(banner),
            "the boot plan must bring the CD-ROM stack up by itself; the boot transcript lacks {banner:?}"
        );
    }

    let mark = session.mark();
    session.send_line("wc /bin/mem");
    session.expect_output_since(mark, "rose>", OP_BUDGET);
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

#[test]
fn the_psx_disc_files_match_the_host_bytes_under_cpu_contention() {
    if tests_integration::arch::current().facts().name != "psx" {
        return;
    }
    let expected = expected_files();
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);

    let contention_mark = session.mark();
    session.send_line("spinner busy &");
    session.expect_output_since(contention_mark, "spinner started", OP_BUDGET);
    session.expect_output_since(contention_mark, "rose>", OP_BUDGET);
    let launch = session.content_since(contention_mark);
    assert!(
        !launch.contains("spinner ready") && !launch.contains("spinner tick"),
        "the busy load must be silent:\n{launch}"
    );
    let ready_mark = session.mark();
    session.send_key('\n');
    session.expect_output_since(ready_mark, "rose>", OP_BUDGET);

    let mut report = String::new();
    for files in checksum_batches(&expected) {
        let mark = session.mark();
        session.send_line(&checksum_command(&files));
        session.expect_output_since(mark, "rose>", OP_BUDGET);
        report.push_str(&session.content_since(mark));
    }

    let ps_mark = session.mark();
    session.send_line("ps");
    session.expect_output_since(ps_mark, "rose>", OP_BUDGET);
    let processes = session.content_since(ps_mark);
    assert!(
        processes.lines().any(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            fields.len() == 5 && fields[4] == "spinner"
        }),
        "the contention load must still run after the last checksum batch:\n{processes}"
    );

    for (guest, expected_bytes, expected_checksum) in expected {
        let fields: Vec<&str> = report
            .lines()
            .filter_map(|line| {
                let fields: Vec<&str> = line.split_whitespace().collect();
                (fields.len() == 3
                    && fields[2] == guest
                    && fields[0].chars().all(|c| c.is_ascii_digit()))
                .then_some(fields)
            })
            .next()
            .unwrap_or_else(|| panic!("missing checksum report for {guest}:\n{report}"));
        let actual_bytes = fields[0]
            .parse::<usize>()
            .unwrap_or_else(|error| panic!("invalid byte count for {guest}: {error}\n{report}"));
        let actual_checksum = u32::from_str_radix(fields[1], 16)
            .unwrap_or_else(|error| panic!("invalid checksum for {guest}: {error}\n{report}"));
        assert_eq!(
            actual_bytes, expected_bytes,
            "byte count differs for {guest}:\n{report}"
        );
        assert_eq!(
            actual_checksum, expected_checksum,
            "content differs for {guest}; the disc and host ELFs must be byte-identical:\n{report}; \
             if the host ELF is roughly double the disc's, run `cargo xtask build psx` again \
             before the suite (docs/todo/psx-gate-rebuild-unstrips-release-elfs.md)"
        );
    }
}
