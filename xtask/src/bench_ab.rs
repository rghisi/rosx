use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};

pub const CONTROL_PREFIX: &str = "alloc_cached size=";
pub const CONTROL_MAX_SIZE: u64 = 2048;
pub const CONTROL_DRIFT_LIMIT_PCT: f64 = 3.0;

pub fn rounds_policy(icount: bool) -> (usize, usize) {
    if icount {
        (1, 1)
    } else {
        (3, 2)
    }
}

pub fn resolve_rounds(requested: Option<usize>, icount: bool) -> Result<usize, String> {
    let (default, minimum) = rounds_policy(icount);
    match requested {
        None => Ok(default),
        Some(rounds) if rounds >= minimum => Ok(rounds),
        Some(1) if !icount => Err(
            "--rounds 1 needs icount: outside icount the judge alternates kernel order and host contention moves real-time rows"
                .to_string(),
        ),
        Some(rounds) => Err(format!(
            "--rounds {rounds} is below the minimum {minimum} for this mode"
        )),
    }
}

pub fn median(values: &[u64]) -> u64 {
    let mut sorted: Vec<u64> = values.to_vec();
    sorted.sort_unstable();
    let len = sorted.len();
    match len {
        0 => 0,
        1 => sorted[0],
        _ if len % 2 == 1 => sorted[len / 2],
        _ => {
            let low = sorted[len / 2 - 1];
            let high = sorted[len / 2];
            (low + high + 1) / 2
        }
    }
}

#[derive(Clone, Copy)]
pub struct Sample {
    pub ops: u64,
    pub elapsed_ms: u64,
}

pub const TICK_GRID_MS: u64 = 10;
pub const TSC_GRID_MS: u64 = 1;

pub fn record_grid_ms(icount: bool) -> u64 {
    if icount {
        TSC_GRID_MS
    } else {
        TICK_GRID_MS
    }
}

pub fn quantization_pct(elapsed_ms: u64, grid_ms: u64) -> f64 {
    (grid_ms * 100) as f64 / elapsed_ms as f64
}

pub fn spread_pct(values: &[u64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let low = *values.iter().min().unwrap();
    let high = *values.iter().max().unwrap();
    if low == 0 {
        return f64::INFINITY;
    }
    (high - low) as f64 / low as f64 * 100.0
}

pub fn floor_pct(samples_a: &[Sample], samples_b: &[Sample], grid_ms: u64) -> f64 {
    let ops_a: Vec<u64> = samples_a.iter().map(|sample| sample.ops).collect();
    let ops_b: Vec<u64> = samples_b.iter().map(|sample| sample.ops).collect();
    let spread = spread_pct(&ops_a).max(spread_pct(&ops_b));
    let grid_a = grid_step_pct(samples_a, grid_ms);
    let grid_b = grid_step_pct(samples_b, grid_ms);
    spread + grid_a + grid_b
}

fn grid_step_pct(samples: &[Sample], grid_ms: u64) -> f64 {
    samples
        .iter()
        .filter(|sample| sample.elapsed_ms > 0)
        .map(|sample| sample.elapsed_ms)
        .min()
        .map(|elapsed_ms| quantization_pct(elapsed_ms, grid_ms))
        .unwrap_or(f64::INFINITY)
}

pub fn parse_raw_best_row(line: &str) -> Option<(String, u64, u64)> {
    let rest = line.strip_prefix("bench.")?;
    let (head, tail) = rest.split_once(' ')?;
    let phase = head.strip_suffix(".best")?;
    let identity_end = tail.find(" iterations=")?;
    let identity = format!("{phase} {}", &tail[..identity_end]);
    let elapsed = tail
        .find(" elapsed_ms=")
        .and_then(|index| tail[index + " elapsed_ms=".len()..].split(' ').next())
        .and_then(|value| value.parse::<u64>().ok())?;
    let ops = tail
        .find(" ops_per_sec=")
        .and_then(|index| tail[index + " ops_per_sec=".len()..].split(' ').next())
        .and_then(|value| value.parse::<u64>().ok())?;
    Some((identity, elapsed, ops))
}

pub fn delta_pct(base: u64, other: u64) -> f64 {
    if base == 0 {
        return f64::INFINITY;
    }
    (base as f64 - other as f64) / base as f64 * 100.0
}

pub fn verdict(delta: f64, floor: f64, expect_pct: Option<f64>) -> &'static str {
    if floor.is_infinite() {
        return "inconclusive";
    }
    if delta.abs() > floor {
        "above floor"
    } else if let Some(expect) = expect_pct {
        if floor > expect {
            "inconclusive"
        } else {
            "within floor"
        }
    } else {
        "within floor"
    }
}

pub fn is_control_row(identity: &str) -> bool {
    let Some(size_text) = identity.strip_prefix(CONTROL_PREFIX) else {
        return false;
    };
    let Some(size) = size_text.split(' ').next().and_then(|token| token.parse::<u64>().ok())
    else {
        return false;
    };
    size <= CONTROL_MAX_SIZE
}

pub fn exactness(med_a: u64, med_b: u64) -> &'static str {
    if med_a == med_b {
        "exact"
    } else {
        "changed"
    }
}

pub fn parse_record(text: &str) -> BTreeMap<String, u64> {
    let mut measurements = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(index) = line.rfind(" ops_per_sec=") else {
            continue;
        };
        let identity = line[..index].to_string();
        let Ok(value) = line[index + " ops_per_sec=".len()..].parse::<u64>() else {
            continue;
        };
        measurements.insert(identity, value);
    }
    measurements
}

pub fn new_record_names(before: &[String], after: &[String]) -> Vec<String> {
    after.iter().filter(|name| !before.contains(name)).cloned().collect()
}

pub fn bench_ab_command(extras: &[String]) {
    let mut rounds: Option<usize> = None;
    let mut accel: Option<String> = None;
    let mut expect_pct: Option<f64> = None;
    let mut icount_flag = false;
    let mut no_icount = false;
    let mut elfs: Vec<String> = Vec::new();

    let mut index = 0;
    while index < extras.len() {
        let arg = extras[index].as_str();
        if arg == "--rounds" || arg == "--accel" || arg == "--expect" {
            let value = extras.get(index + 1).cloned().unwrap_or_else(|| {
                eprintln!("{arg} expects a value");
                process::exit(2)
            });
            index += 1;
            match arg {
                "--rounds" => {
                    rounds = Some(value.parse::<usize>().unwrap_or_else(|_| {
                        eprintln!("--rounds expects a number, got {value:?}");
                        process::exit(2)
                    }));
                }
                "--accel" => accel = Some(value),
                _ => {
                    expect_pct = Some(value.parse::<f64>().unwrap_or_else(|_| {
                        eprintln!("--expect expects a percentage, got {value:?}");
                        process::exit(2)
                    }));
                }
            }
        } else if arg == "--icount" {
            icount_flag = true;
        } else if arg == "--no-icount" {
            no_icount = true;
        } else if arg.starts_with('-') {
            eprintln!("unknown flag: {arg}");
            process::exit(2);
        } else {
            elfs.push(arg.to_string());
        }
        index += 1;
    }

    if elfs.len() != 2 {
        eprintln!("bench-ab expects exactly two kernel ELFs: bench-ab <elf-a> <elf-b>");
        process::exit(2);
    }

    let root = crate::workspace_root();
    let elf_a = resolve_elf(&root, &elfs[0]);
    let elf_b = resolve_elf(&root, &elfs[1]);
    check_prerequisites(&root);

    let accel = resolve_accel(accel.as_deref());
    let icount = decide_icount(&accel, icount_flag, no_icount).unwrap_or_else(|message| {
        eprintln!("{message}");
        process::exit(2)
    });
    let rounds = resolve_rounds(rounds, icount).unwrap_or_else(|message| {
        eprintln!("{message}");
        process::exit(2)
    });

    println!("==> bench-ab: A = {}", elf_a.display());
    println!("==> bench-ab: B = {}", elf_b.display());
    println!(
        "==> bench-ab: accel={accel} icount={} rounds={rounds}",
        if icount { "yes" } else { "no" }
    );
    install_sigint_forwarder();

    let mut samples_a: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    let mut samples_b: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    let mut record_paths: Vec<PathBuf> = Vec::new();

    for round in 1..=rounds {
        if icount {
            println!(
                "==> bench-ab: round {round}/{rounds}: A and B concurrently (each boots once and records; ~2 min per round)"
            );
            let round_a = spawn_bench_round(&root, elf_a.as_path(), &accel, true, "A");
            let mut round_b = spawn_bench_round(&root, elf_b.as_path(), &accel, true, "B");
            let result_a = wait_bench_round(round_a, Some(&mut round_b.child));
            let result_b = wait_bench_round(round_b, None);
            record_paths.push(absorb(&mut samples_a, result_a));
            record_paths.push(absorb(&mut samples_b, result_b));
        } else {
            let order: [(&str, &Path, &mut BTreeMap<String, Vec<Sample>>); 2] =
                if round % 2 == 1 {
                    [
                        ("A", elf_a.as_path(), &mut samples_a),
                        ("B", elf_b.as_path(), &mut samples_b),
                    ]
                } else {
                    [
                        ("B", elf_b.as_path(), &mut samples_b),
                        ("A", elf_a.as_path(), &mut samples_a),
                    ]
                };
            println!(
                "==> bench-ab: round {round}/{rounds}: {} then {} (each boots once and records; ~5 min each)",
                order[0].0, order[1].0
            );
            for (label, elf, samples) in order {
                let result = wait_bench_round(spawn_bench_round(&root, elf, &accel, false, label), None);
                record_paths.push(absorb(samples, result));
            }
        }
    }

    println!("==> bench-ab: records written:");
    for path in &record_paths {
        println!("    {}", path.display());
    }

    let identities: Vec<String> = samples_a
        .keys()
        .filter(|identity| samples_b.contains_key(*identity))
        .cloned()
        .collect();
    let skipped: Vec<&String> = samples_a
        .keys()
        .filter(|identity| !samples_b.contains_key(*identity))
        .collect();
    if !skipped.is_empty() {
        let names: Vec<&str> = skipped.iter().map(|name| name.as_str()).collect();
        println!("==> bench-ab: rows missing on one side, not judged: {}", names.join(", "));
    }

    let grid_ms = record_grid_ms(icount);
    let mut control_drift = 0.0_f64;
    let mut control_rows = 0_usize;
    if icount {
        println!(
            "{:<46} {:>10} {:>10} {:>7} {:>7}  {:<12} icount",
            "row", "A median", "B median", "delta%", "floor%", "verdict"
        );
    } else {
        println!(
            "{:<46} {:>10} {:>10} {:>7} {:>7}  verdict",
            "row", "A median", "B median", "delta%", "floor%"
        );
    }
    for identity in &identities {
        let vals_a = &samples_a[identity];
        let vals_b = &samples_b[identity];
        let ops_a: Vec<u64> = vals_a.iter().map(|sample| sample.ops).collect();
        let ops_b: Vec<u64> = vals_b.iter().map(|sample| sample.ops).collect();
        let med_a = median(&ops_a);
        let med_b = median(&ops_b);
        let delta = delta_pct(med_a, med_b);
        let floor = floor_pct(vals_a, vals_b, grid_ms);
        let word = verdict(delta, floor, expect_pct);
        if is_control_row(identity) {
            control_rows += 1;
            control_drift = control_drift.max(delta.abs());
        }
        if icount {
            println!(
                "{identity:<46} {med_a:>10} {med_b:>10} {delta:>7.1} {floor:>7.1}  {word:<12} {}",
                exactness(med_a, med_b)
            );
        } else {
            println!(
                "{identity:<46} {med_a:>10} {med_b:>10} {delta:>7.1} {floor:>7.1}  {word}"
            );
        }
    }

    if control_rows == 0 {
        eprintln!("no control rows (alloc_cached <= {CONTROL_MAX_SIZE} B) in the records; the window cannot be validated");
        process::exit(1);
    }
    if control_drift > CONTROL_DRIFT_LIMIT_PCT {
        println!(
            "==> bench-ab: window INVALID: controls drift {control_drift:.1}% over the {CONTROL_DRIFT_LIMIT_PCT:.0}% limit across {control_rows} control rows; the verdicts above are not trustworthy"
        );
        process::exit(1);
    }
    println!(
        "==> bench-ab: window valid: controls drift {control_drift:.1}% within the {CONTROL_DRIFT_LIMIT_PCT:.0}% limit across {control_rows} control rows"
    );
}

fn resolve_elf(root: &Path, value: &str) -> PathBuf {
    let candidate = Path::new(value);
    let candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let path = fs::canonicalize(&candidate).unwrap_or_else(|_| {
        eprintln!("kernel ELF not found: {} (build it with `cargo xtask build x86_64`)", candidate.display());
        process::exit(2)
    });
    if !path.is_file() {
        eprintln!("kernel ELF is not a file: {}", path.display());
        process::exit(2);
    }
    path
}

fn check_prerequisites(root: &Path) {
    let mut missing: Vec<String> = Vec::new();
    for relative in [
        "target/boot64/stage1.bin",
        "target/boot64/stage2-64.bin",
        "target/rosx-user/release/bench",
    ] {
        if !root.join(relative).is_file() {
            missing.push(relative.to_string());
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "missing boot-chain or app artifacts: {}; run `cargo xtask build x86_64` first",
            missing.join(", ")
        );
        process::exit(2);
    }
}

fn resolve_accel(requested: Option<&str>) -> String {
    let value = match requested {
        Some(value) => value.to_string(),
        None => match env::var("ROSX_QEMU_ACCEL") {
            Ok(value) if !value.is_empty() => value,
            _ => "tcg".to_string(),
        },
    };
    if value != "kvm" && value != "tcg" {
        eprintln!("accel must be kvm or tcg, got {value:?}");
        process::exit(2);
    }
    if value == "kvm" && !kvm_usable() {
        eprintln!("accel kvm was requested but /dev/kvm is not usable; the run aborts instead of falling back");
        process::exit(2);
    }
    value
}

fn decide_icount(accel: &str, icount_flag: bool, no_icount: bool) -> Result<bool, String> {
    if icount_flag && no_icount {
        return Err("--icount and --no-icount contradict each other; the run refuses to guess".to_string());
    }
    if accel == "kvm" {
        if icount_flag {
            return Err("--icount is a TCG execution mode; it needs --accel tcg (the run refuses to guess)".to_string());
        }
        return Ok(false);
    }
    Ok(!no_icount)
}

fn kvm_usable() -> bool {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok()
}

fn record_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .ok()
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with("bench-x86_64-") && name.ends_with(".txt"))
                .collect()
        })
        .unwrap_or_default()
}

struct RoundResult {
    measurements: BTreeMap<String, u64>,
    elapsed_ms: BTreeMap<String, u64>,
    path: PathBuf,
}

pub fn records_dir_for(root: &Path, label: &str) -> PathBuf {
    root.join("target").join("bench-ab-records").join(label)
}

pub fn single_new_record(label: &str, new_names: &[String]) -> Result<String, String> {
    match new_names {
        [name] => Ok(name.clone()),
        _ => Err(format!(
            "kernel {label}: expected exactly one new record, found {}",
            new_names.len()
        )),
    }
}

fn absorb(samples: &mut BTreeMap<String, Vec<Sample>>, result: RoundResult) -> PathBuf {
    for (identity, value) in result.measurements {
        let elapsed = result.elapsed_ms.get(&identity).copied().unwrap_or(0);
        samples
            .entry(identity)
            .or_default()
            .push(Sample {
                ops: value,
                elapsed_ms: elapsed,
            });
    }
    result.path
}

struct BenchRound {
    label: String,
    child: Child,
    records_dir: PathBuf,
    before: Vec<String>,
}

static LIVE_ROUND_PIDS: [AtomicI32; 2] = [AtomicI32::new(0), AtomicI32::new(0)];

fn live_round_slot(label: &str) -> Option<usize> {
    match label {
        "A" => Some(0),
        "B" => Some(1),
        _ => None,
    }
}

fn spawn_bench_round(root: &Path, elf: &Path, accel: &str, icount: bool, label: &str) -> BenchRound {
    let records_dir = records_dir_for(root, label);
    let before = record_names(&records_dir);

    let mut cmd = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(root);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.process_group(0);
    cmd.arg("test")
        .arg("-p")
        .arg("tests-integration")
        .arg("--test")
        .arg("bench_baseline")
        .arg("--")
        .arg("--ignored")
        .arg("--test-threads=1")
        .arg("--nocapture")
        .env("ROSX_ARCH", "x86_64")
        .env("ROSX_KERNEL_ELF", elf)
        .env("ROSX_QEMU_ACCEL", accel)
        .env("BENCH_RECORD", "1")
        .env("BENCH_RAW", "1")
        .env("BENCH_RECORD_DIR", &records_dir);
    if icount {
        cmd.env("ROSX_QEMU_ICOUNT", "1");
    } else {
        cmd.env_remove("ROSX_QEMU_ICOUNT");
    }

    let child = cmd
        .spawn()
        .unwrap_or_else(|err| panic!("failed to spawn cargo test for kernel {label}: {err}"));
    if let Some(slot) = live_round_slot(label) {
        LIVE_ROUND_PIDS[slot].store(child.id() as i32, Ordering::Relaxed);
    }
    BenchRound {
        label: label.to_string(),
        child,
        records_dir,
        before,
    }
}

fn wait_bench_round(round: BenchRound, sibling: Option<&mut Child>) -> RoundResult {
    let output = round
        .child
        .wait_with_output()
        .unwrap_or_else(|err| panic!("failed to wait for the {} bench run: {err}", round.label));
    if let Some(slot) = live_round_slot(&round.label) {
        LIVE_ROUND_PIDS[slot].store(0, Ordering::Relaxed);
    }
    if !output.status.success() {
        if let Some(sibling) = sibling {
            kill_process_group(sibling.id());
            let _ = sibling.wait();
        }
        eprintln!(
            "kernel {} bench run failed ({}):\n{}\n{}",
            round.label,
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        process::exit(1);
    }

    let mut elapsed_ms: BTreeMap<String, u64> = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((identity, elapsed, _ops)) = parse_raw_best_row(line.trim()) {
            elapsed_ms.insert(identity, elapsed);
        }
    }

    let after = record_names(&round.records_dir);
    let new_names = new_record_names(&round.before, &after);
    let name = single_new_record(&round.label, &new_names).unwrap_or_else(|message| {
        eprintln!("{message} in {}", round.records_dir.display());
        process::exit(1)
    });
    let path = round.records_dir.join(&name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("failed to read record {}", path.display()));
    let measurements = parse_record(&text);
    if measurements.is_empty() {
        eprintln!("kernel {}: record {} holds no measurements", round.label, path.display());
        process::exit(1);
    }
    RoundResult {
        measurements,
        elapsed_ms,
        path,
    }
}

/// Ends a failed sibling's whole process tree — the `cargo` child, its test
/// binary and the QEMU under it — with one signal; `Child::kill` reaches only
/// the direct child and orphans the rest. Descendants inherit the group id
/// because `spawn_bench_round` spawns with `process_group(0)`; a failed
/// `killpg` means the group is already dead, which satisfies the goal.
/// See docs/rationale/bench-ab-sibling-kill.md.
fn kill_process_group(pid: u32) {
    unsafe {
        libc::killpg(pid as libc::pid_t, libc::SIGKILL);
    }
}

/// SIGINT reaches only bench-ab — `process_group(0)` took each round out of
/// the terminal's foreground group — so the handler forwards the interrupt to
/// every live round's group, then restores the default disposition and
/// re-raises to die of the signal. Only async-signal-safe calls appear here.
/// See docs/rationale/bench-ab-sibling-kill.md.
unsafe extern "C" fn forward_sigint_to_live_rounds(sig: i32) {
    for slot in &LIVE_ROUND_PIDS {
        let pid = slot.load(Ordering::Relaxed);
        if pid > 0 {
            kill_process_group(pid as u32);
        }
    }
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// Points SIGINT at the forwarder so an interrupted bench-ab does not leave
/// its detached QEMU children running until their round budgets expire; the
/// handler does the killing and this process then dies of the default action.
/// See docs/rationale/bench-ab-sibling-kill.md.
fn install_sigint_forwarder() {
    unsafe {
        let previous = libc::signal(
            libc::SIGINT,
            forward_sigint_to_live_rounds as unsafe extern "C" fn(i32) as usize,
        );
        if previous == libc::SIG_ERR {
            panic!("failed to install the SIGINT forwarder");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcg_judges_on_icount_unless_opted_out() {
        assert_eq!(decide_icount("tcg", false, false), Ok(true));
        assert_eq!(decide_icount("tcg", true, false), Ok(true));
        assert_eq!(decide_icount("tcg", false, true), Ok(false));
    }

    #[test]
    fn kvm_is_the_real_timing_mode_and_refuses_icount() {
        assert_eq!(decide_icount("kvm", false, false), Ok(false));
        assert_eq!(decide_icount("kvm", false, true), Ok(false));
        assert!(decide_icount("kvm", true, false).is_err());
    }

    #[test]
    fn contradicting_icount_flags_are_refused() {
        assert!(decide_icount("tcg", true, true).is_err());
        assert!(decide_icount("kvm", true, true).is_err());
    }

    #[test]
    fn icount_defaults_to_one_round_and_the_other_modes_keep_three() {
        assert_eq!(rounds_policy(true), (1, 1));
        assert_eq!(rounds_policy(false), (3, 2));
        assert_eq!(resolve_rounds(None, true), Ok(1));
        assert_eq!(resolve_rounds(None, false), Ok(3));
    }

    #[test]
    fn one_round_is_accepted_under_icount_only() {
        assert_eq!(resolve_rounds(Some(1), true), Ok(1));
        assert!(resolve_rounds(Some(1), false).unwrap_err().contains("needs icount"));
        assert_eq!(resolve_rounds(Some(2), false), Ok(2));
        assert!(resolve_rounds(Some(0), true).unwrap_err().contains("minimum 1"));
        assert_eq!(resolve_rounds(Some(5), true), Ok(5));
        assert_eq!(resolve_rounds(Some(4), false), Ok(4));
    }

    #[test]
    fn median_takes_the_middle_and_averages_even_lengths() {
        assert_eq!(median(&[]), 0);
        assert_eq!(median(&[7]), 7);
        assert_eq!(median(&[3, 1, 2]), 2);
        assert_eq!(median(&[4, 1, 3, 2]), 3);
        assert_eq!(median(&[10, 1]), 6);
    }

    #[test]
    fn spread_is_the_range_over_the_lowest_value() {
        assert_eq!(spread_pct(&[100, 110]), 10.0);
        assert_eq!(spread_pct(&[100]), 0.0);
        assert_eq!(spread_pct(&[100, 100, 100]), 0.0);
        assert!(spread_pct(&[0, 5]).is_infinite());
    }

    #[test]
    fn quantization_is_one_grid_step_of_the_window() {
        assert_eq!(quantization_pct(1000, TICK_GRID_MS), 1.0);
        assert_eq!(quantization_pct(500, TICK_GRID_MS), 2.0);
        assert!(quantization_pct(0, TICK_GRID_MS).is_infinite());
        assert_eq!(quantization_pct(40, TSC_GRID_MS), 2.5);
        assert_eq!(record_grid_ms(true), TSC_GRID_MS);
        assert_eq!(record_grid_ms(false), TICK_GRID_MS);
    }

    #[test]
    fn floor_adds_both_knife_quantization_terms_to_the_wider_spread() {
        let sample = |ops: u64, elapsed_ms: u64| Sample { ops, elapsed_ms };
        let a = vec![sample(100, 500), sample(102, 500)];
        let b = vec![sample(100, 500), sample(110, 500)];
        assert_eq!(floor_pct(&a, &b, TICK_GRID_MS), 14.0);
        assert!(floor_pct(&[], &[], TICK_GRID_MS).is_infinite());
        let tight = vec![sample(100, 1000)];
        assert_eq!(floor_pct(&tight, &tight, TICK_GRID_MS), 2.0);
        let short = vec![sample(100, 40), sample(100, 40)];
        assert_eq!(floor_pct(&short, &short, TSC_GRID_MS), 5.0);
    }

    #[test]
    fn raw_best_rows_yield_identity_elapsed_and_ops() {
        let line = "bench.alloc_cached.best size=128 align=8 iterations=20971520 elapsed_ms=430 ops_per_sec=48545185 ns_per_op=20 reps=3";
        let (identity, elapsed, ops) = parse_raw_best_row(line).unwrap();
        assert_eq!(identity, "alloc_cached size=128 align=8");
        assert_eq!(elapsed, 430);
        assert_eq!(ops, 48545185);
        assert!(parse_raw_best_row("bench.alloc_cached size=128 align=8 rep=1 iterations=1 elapsed_ms=1").is_none());
        assert!(parse_raw_best_row("rose> prompt noise").is_none());
    }

    #[test]
    fn delta_is_positive_when_the_other_kernel_is_slower() {
        assert_eq!(delta_pct(100, 80), 20.0);
        assert_eq!(delta_pct(100, 120), -20.0);
        assert!(delta_pct(0, 5).is_infinite());
    }

    #[test]
    fn verdict_names_only_the_three_words() {
        assert_eq!(verdict(5.0, 3.0, None), "above floor");
        assert_eq!(verdict(-5.0, 3.0, None), "above floor");
        assert_eq!(verdict(2.0, 3.0, None), "within floor");
        assert_eq!(verdict(5.0, 3.0, Some(1.0)), "above floor");
        assert_eq!(verdict(2.0, 4.0, Some(3.0)), "inconclusive");
        assert_eq!(verdict(2.0, 2.0, Some(3.0)), "within floor");
    }

    #[test]
    fn controls_are_the_small_pure_user_alloc_cached_rows() {
        assert!(is_control_row("alloc_cached size=16 align=8"));
        assert!(is_control_row("alloc_cached size=2048 align=8"));
        assert!(!is_control_row("alloc_cached size=4096 align=8"));
        assert!(!is_control_row("alloc size=16 align=8"));
        assert!(!is_control_row("alloc_cached shape=mixed"));
    }

    #[test]
    fn exactness_names_bit_identical_medians_exact_and_anything_else_changed() {
        assert_eq!(exactness(47_005_131, 47_005_131), "exact");
        assert_eq!(exactness(47_005_131, 46_951_164), "changed");
        assert_eq!(exactness(0, 0), "exact");
    }

    #[test]
    fn a_row_whose_delta_exceeds_its_floor_prints_above_floor() {
        let sample = |ops: u64, elapsed_ms: u64| Sample { ops, elapsed_ms };
        let a = vec![sample(1000, 1000); 3];
        let b = vec![sample(800, 1000); 3];
        let ops_a: Vec<u64> = a.iter().map(|s| s.ops).collect();
        let ops_b: Vec<u64> = b.iter().map(|s| s.ops).collect();
        let delta = delta_pct(median(&ops_a), median(&ops_b));
        let floor = floor_pct(&a, &b, TICK_GRID_MS);
        assert_eq!(delta, 20.0);
        assert_eq!(floor, 2.0);
        assert_eq!(verdict(delta, floor, None), "above floor");
        assert_eq!(verdict(delta, floor, Some(50.0)), "above floor");
    }

    #[test]
    fn a_side_without_a_positive_window_gets_an_infinite_floor() {
        let sample = |ops: u64, elapsed_ms: u64| Sample { ops, elapsed_ms };
        let a = vec![sample(100, 0), sample(100, 1000)];
        let b = vec![sample(100, 1000), sample(100, 1000)];
        assert_eq!(floor_pct(&a, &b, TICK_GRID_MS), 2.0);
        let zeros = vec![sample(100, 0)];
        assert!(floor_pct(&zeros, &zeros, TICK_GRID_MS).is_infinite());
        let zero_spread = vec![sample(100, 0), sample(110, 0)];
        assert!(floor_pct(&zero_spread, &zero_spread, TICK_GRID_MS).is_infinite());
        assert_eq!(verdict(20.0, f64::INFINITY, None), "inconclusive");
        assert_eq!(verdict(20.0, f64::INFINITY, Some(5.0)), "inconclusive");
    }

    #[test]
    fn record_parse_keeps_identities_with_spaces_and_drops_garbage() {
        let text = "# rosx-bench-record v4\n# accel=kvm\nalloc size=16 align=8 ops_per_sec=42\nbad row ops_per_sec=abc\nno value here\n";
        let measurements = parse_record(text);
        assert_eq!(measurements.len(), 1);
        assert_eq!(measurements["alloc size=16 align=8"], 42);
    }

    #[test]
    fn new_records_are_found_by_name_set_difference() {
        let before = vec!["bench-x86_64-1.txt".to_string(), "bench-x86_64-2.txt".to_string()];
        let after = vec![
            "bench-x86_64-1.txt".to_string(),
            "bench-x86_64-2.txt".to_string(),
            "bench-x86_64-3.txt".to_string(),
        ];
        assert_eq!(new_record_names(&before, &after), vec!["bench-x86_64-3.txt"]);
        assert!(new_record_names(&after, &before).is_empty());
    }

    #[test]
    fn each_kernel_gets_its_own_record_subdirectory() {
        let root = Path::new("/repo");
        assert_eq!(
            records_dir_for(root, "A"),
            PathBuf::from("/repo/target/bench-ab-records/A")
        );
        assert_eq!(
            records_dir_for(root, "B"),
            PathBuf::from("/repo/target/bench-ab-records/B")
        );
    }

    #[test]
    fn exactly_one_new_record_is_required_per_kernel() {
        let one = vec!["bench-x86_64-20261215-225016.txt".to_string()];
        assert_eq!(single_new_record("A", &one), Ok("bench-x86_64-20261215-225016.txt".to_string()));
        assert!(single_new_record("A", &[]).unwrap_err().contains("found 0"));
        let two = vec!["bench-x86_64-1.txt".to_string(), "bench-x86_64-2.txt".to_string()];
        assert!(single_new_record("B", &two).unwrap_err().contains("found 2"));
    }
}
