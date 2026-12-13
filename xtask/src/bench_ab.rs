use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use crate::arch::ArchSpec;

pub const CONTROL_PREFIX: &str = "alloc_cached size=";
pub const CONTROL_MAX_SIZE: u64 = 2048;
pub const CONTROL_DRIFT_LIMIT_PCT: f64 = 3.0;
pub const DEFAULT_ROUNDS: usize = 3;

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

pub fn quantization_pct(elapsed_ms: u64) -> f64 {
    1000.0 / elapsed_ms as f64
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

pub fn floor_pct(samples_a: &[Sample], samples_b: &[Sample]) -> f64 {
    let ops_a: Vec<u64> = samples_a.iter().map(|sample| sample.ops).collect();
    let ops_b: Vec<u64> = samples_b.iter().map(|sample| sample.ops).collect();
    let spread = spread_pct(&ops_a).max(spread_pct(&ops_b));
    let grid_a = grid_step_pct(samples_a);
    let grid_b = grid_step_pct(samples_b);
    spread + grid_a + grid_b
}

fn grid_step_pct(samples: &[Sample]) -> f64 {
    samples
        .iter()
        .filter(|sample| sample.elapsed_ms > 0)
        .map(|sample| sample.elapsed_ms)
        .min()
        .map(quantization_pct)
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
    let mut rounds = DEFAULT_ROUNDS;
    let mut accel: Option<String> = None;
    let mut arch: Option<String> = None;
    let mut expect_pct: Option<f64> = None;
    let mut icount = false;
    let mut elfs: Vec<String> = Vec::new();

    let mut index = 0;
    while index < extras.len() {
        let arg = extras[index].as_str();
        if arg == "--rounds" || arg == "--accel" || arg == "--arch" || arg == "--expect" {
            let value = extras.get(index + 1).cloned().unwrap_or_else(|| {
                eprintln!("{arg} expects a value");
                process::exit(2)
            });
            index += 1;
            match arg {
                "--rounds" => {
                    rounds = value.parse::<usize>().unwrap_or_else(|_| {
                        eprintln!("--rounds expects a number, got {value:?}");
                        process::exit(2)
                    });
                    if rounds < 2 {
                        eprintln!("--rounds must be at least 2; the judge alternates kernel order");
                        process::exit(2);
                    }
                }
                "--accel" => accel = Some(value),
                "--arch" => arch = Some(value),
                _ => {
                    expect_pct = Some(value.parse::<f64>().unwrap_or_else(|_| {
                        eprintln!("--expect expects a percentage, got {value:?}");
                        process::exit(2)
                    }));
                }
            }
        } else if arg == "--icount" {
            icount = true;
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

    let spec = arch_spec(arch.as_deref()).unwrap_or_else(|message| {
        eprintln!("{message}");
        process::exit(2)
    });
    let accel = resolve_accel(spec, accel.as_deref());
    if icount && accel != "tcg" {
        eprintln!("--icount is a TCG execution mode; it needs --accel tcg (the run refuses to guess)");
        process::exit(2);
    }

    let root = crate::workspace_root();
    let elf_a = resolve_elf(&root, &elfs[0], spec.name);
    let elf_b = resolve_elf(&root, &elfs[1], spec.name);
    check_prerequisites(&root, spec);

    println!("==> bench-ab: A = {}", elf_a.display());
    println!("==> bench-ab: B = {}", elf_b.display());
    println!(
        "==> bench-ab: arch={} accel={accel} icount={} rounds={rounds}",
        spec.name,
        if icount { "yes" } else { "no" }
    );

    let mut samples_a: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    let mut samples_b: BTreeMap<String, Vec<Sample>> = BTreeMap::new();
    let mut record_paths: Vec<PathBuf> = Vec::new();

    for round in 1..=rounds {
        let order: [(&str, &Path, &mut BTreeMap<String, Vec<Sample>>); 2] = if round % 2 == 1 {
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
            "==> bench-ab: round {round}/{rounds}: {} then {} (each boots once and records)",
            order[0].0, order[1].0
        );
        for (label, elf, samples) in order {
            let round_result = run_bench_round(&root, elf, &accel, icount, label, spec.name);
            for (identity, value) in round_result.measurements {
                let elapsed = round_result.elapsed_ms.get(&identity).copied().unwrap_or(0);
                samples
                    .entry(identity)
                    .or_default()
                    .push(Sample {
                        ops: value,
                        elapsed_ms: elapsed,
                    });
            }
            record_paths.push(round_result.path);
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
        let floor = floor_pct(vals_a, vals_b);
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

fn arch_spec(requested: Option<&str>) -> Result<&'static ArchSpec, String> {
    match requested {
        None => Ok(&crate::arch::X86_64),
        Some(value) => crate::arch::find(value)
            .ok_or_else(|| format!("--arch expects x86_64 or x86_32, got {value:?}")),
    }
}

fn resolve_elf(root: &Path, value: &str, arch_name: &str) -> PathBuf {
    let candidate = Path::new(value);
    let candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let path = fs::canonicalize(&candidate).unwrap_or_else(|_| {
        eprintln!(
            "kernel ELF not found: {} (build it with `cargo xtask build {arch_name}`)",
            candidate.display()
        );
        process::exit(2)
    });
    if !path.is_file() {
        eprintln!("kernel ELF is not a file: {}", path.display());
        process::exit(2);
    }
    path
}

fn prerequisite_paths(root: &Path, spec: &ArchSpec) -> Vec<PathBuf> {
    let flavor = crate::boot_image::Stage2Flavor::for_arch(spec.boot);
    let chain = root.join("target").join(crate::boot_image::chain_dir_name(flavor));
    vec![
        chain.join("stage1.bin"),
        chain.join(flavor.blob_name()),
        root.join("target")
            .join(spec.user_dir_name)
            .join("release")
            .join("bench"),
    ]
}

fn check_prerequisites(root: &Path, spec: &ArchSpec) {
    let missing: Vec<String> = prerequisite_paths(root, spec)
        .into_iter()
        .filter(|path| !path.is_file())
        .map(|path| path.display().to_string())
        .collect();
    if !missing.is_empty() {
        eprintln!(
            "missing boot-chain or app artifacts: {}; run `cargo xtask build {}` first",
            missing.join(", "),
            spec.name
        );
        process::exit(2);
    }
}

fn arch_allows_accel(spec: &ArchSpec, accel: &str) -> bool {
    spec.boot != x86_runner::Arch::X86_32 || accel == "tcg"
}

fn default_accel(spec: &ArchSpec) -> String {
    if !arch_allows_accel(spec, "kvm") {
        "tcg".to_string()
    } else if kvm_usable() {
        "kvm".to_string()
    } else {
        "tcg".to_string()
    }
}

fn resolve_accel(spec: &ArchSpec, requested: Option<&str>) -> String {
    let value = match requested {
        Some(value) => value.to_string(),
        None => match env::var("ROSX_QEMU_ACCEL") {
            Ok(value) if !value.is_empty() => value,
            _ => default_accel(spec),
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
    if !arch_allows_accel(spec, &value) {
        eprintln!(
            "--arch x86_32 runs on tcg only: the KVM guest clock is non-uniform (docs/todo/x86-32-kvm-bench-clock-nonuniform.md); the run refuses to guess"
        );
        process::exit(2);
    }
    value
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

fn run_bench_round(
    root: &Path,
    elf: &Path,
    accel: &str,
    icount: bool,
    label: &str,
    arch: &str,
) -> RoundResult {
    let records_dir = root.join("target").join("bench-ab-records");
    let before = record_names(&records_dir);

    let mut cmd = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(root);
    cmd.arg("test")
        .arg("-p")
        .arg("tests-integration")
        .arg("--test")
        .arg("bench_baseline")
        .arg("--")
        .arg("--ignored")
        .arg("--test-threads=1")
        .arg("--nocapture")
        .env("ROSX_ARCH", arch)
        .env("ROSX_KERNEL_ELF", elf)
        .env("ROSX_QEMU_ACCEL", accel)
        .env("BENCH_RECORD", "1")
        .env("BENCH_RAW", "1")
        .env("BENCH_RECORD_DIR", &records_dir);
    if icount {
        cmd.env("ROSX_QEMU_ICOUNT", "1");
    }

    let minutes = if icount { "~9 min" } else { "~5 min" };
    println!("==> bench-ab: kernel {label}: booting and benching ({minutes})");
    let output = cmd.output().expect("failed to spawn cargo test");
    if !output.status.success() {
        eprintln!(
            "kernel {label} bench run failed ({}):\n{}\n{}",
            label,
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

    let after = record_names(&records_dir);
    let new_names = new_record_names(&before, &after);
    if new_names.len() != 1 {
        eprintln!(
            "kernel {label}: expected exactly one new record in {}, found {}",
            records_dir.display(),
            new_names.len()
        );
        process::exit(1);
    }
    let path = records_dir.join(&new_names[0]);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("failed to read record {}", path.display()));
    let measurements = parse_record(&text);
    if measurements.is_empty() {
        eprintln!("kernel {label}: record {} holds no measurements", path.display());
        process::exit(1);
    }
    RoundResult {
        measurements,
        elapsed_ms,
        path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_arch_stays_x86_64() {
        assert!(matches!(arch_spec(None), Ok(spec) if spec.name == "x86_64"));
    }

    #[test]
    fn an_unknown_arch_is_refused() {
        assert!(arch_spec(Some("mips")).is_err());
        assert!(arch_spec(Some("")).is_err());
    }

    #[test]
    fn x86_32_refuses_every_accelerator_but_tcg() {
        assert!(arch_allows_accel(&crate::arch::X86_32, "tcg"));
        assert!(!arch_allows_accel(&crate::arch::X86_32, "kvm"));
        assert!(arch_allows_accel(&crate::arch::X86_64, "kvm"));
        assert!(arch_allows_accel(&crate::arch::X86_64, "tcg"));
    }

    #[test]
    fn prerequisite_paths_follow_the_arch() {
        let root = Path::new("/work");
        assert_eq!(
            prerequisite_paths(root, &crate::arch::X86_64),
            vec![
                Path::new("/work/target/boot64/stage1.bin"),
                Path::new("/work/target/boot64/stage2-64.bin"),
                Path::new("/work/target/rosx-user/release/bench"),
            ]
        );
        assert_eq!(
            prerequisite_paths(root, &crate::arch::X86_32),
            vec![
                Path::new("/work/target/boot32/stage1.bin"),
                Path::new("/work/target/boot32/stage2-32.bin"),
                Path::new("/work/target/rosx-i486-user/release/bench"),
            ]
        );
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
    fn quantization_is_one_tick_step_of_the_window() {
        assert_eq!(quantization_pct(1000), 1.0);
        assert_eq!(quantization_pct(500), 2.0);
        assert!(quantization_pct(0).is_infinite());
    }

    #[test]
    fn floor_adds_both_knife_quantization_terms_to_the_wider_spread() {
        let sample = |ops: u64, elapsed_ms: u64| Sample { ops, elapsed_ms };
        let a = vec![sample(100, 500), sample(102, 500)];
        let b = vec![sample(100, 500), sample(110, 500)];
        assert_eq!(floor_pct(&a, &b), 14.0);
        assert!(floor_pct(&[], &[]).is_infinite());
        let tight = vec![sample(100, 1000)];
        assert_eq!(floor_pct(&tight, &tight), 2.0);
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
        let floor = floor_pct(&a, &b);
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
        assert_eq!(floor_pct(&a, &b), 2.0);
        let zeros = vec![sample(100, 0)];
        assert!(floor_pct(&zeros, &zeros).is_infinite());
        let zero_spread = vec![sample(100, 0), sample(110, 0)];
        assert!(floor_pct(&zero_spread, &zero_spread).is_infinite());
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
}