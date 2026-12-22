#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::println;
use usrlib::syscall::Syscall;

mod alloc_cached;
mod alloc_churn;
mod alloc_pairs;
mod pipe_path;
mod windows;
mod yield_floor;

struct Benchmark {
    name: &'static str,
    run: fn(),
    in_default_sweep: bool,
}

const BENCHMARKS: &[Benchmark] = &[
    Benchmark {
        name: "alloc",
        run: alloc_pairs::run,
        in_default_sweep: true,
    },
    Benchmark {
        name: "alloc_cached",
        run: alloc_cached::run,
        in_default_sweep: true,
    },
    Benchmark {
        name: "alloc_churn",
        run: alloc_churn::run,
        in_default_sweep: true,
    },
    Benchmark {
        name: "yield",
        run: yield_floor::run,
        in_default_sweep: true,
    },
    Benchmark {
        name: "pipe_path",
        run: pipe_path::run,
        in_default_sweep: false,
    },
];

const SPEC: Spec = Spec {
    name: "bench",
    summary: "run the benchmark scenarios and report their rates",
    usage: &[
        "bench",
        "bench list",
        "bench [--clock tick|tsc] [scenario...]",
    ],
    commands: &[],
    examples: &["bench", "bench alloc", "bench list"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render_with(&SPEC, topic, &scenario_commands()));
        return;
    }
    let words: &[&str] = if arguments.is_empty() {
        &[]
    } else {
        &arguments[1..]
    };

    if words.first().copied() == Some("list") {
        println!("Available benchmarks: {}", available_names());
        return;
    }

    let (clock, requested_words) = split_clock_flag(words);
    let tsc = match clock {
        None => false,
        Some("tsc") => {
            if !windows::tsc_supported() {
                println!("bench: --clock tsc is not available on this architecture");
                return;
            }
            true
        }
        Some(other) => {
            println!("Unknown clock: {other} (available: tick, tsc)");
            return;
        }
    };
    windows::set_clock_tsc(tsc);
    let requested: &[&str] = &requested_words;

    let selected = match select(requested) {
        Ok(benchmarks) => benchmarks,
        Err(unknown) => {
            println!(
                "Unknown benchmark: {} (available: {})",
                unknown,
                available_names()
            );
            return;
        }
    };

    println!("Running: {}", names_of(&selected));
    for benchmark in selected {
        run_benchmark(benchmark);
    }

    println!("=== Bench Finished ===");
}

fn split_clock_flag<'a>(words: &'a [&'a str]) -> (Option<&'a str>, Vec<&'a str>) {
    let mut clock = None;
    let mut rest = Vec::new();
    let mut index = 0;
    while index < words.len() {
        if words[index] == "--clock" {
            clock = Some(words.get(index + 1).copied().unwrap_or("<missing>"));
            index += 2;
        } else {
            rest.push(words[index]);
            index += 1;
        }
    }
    (clock, rest)
}

fn select<'a>(requested: &[&'a str]) -> Result<Vec<&'static Benchmark>, &'a str> {
    if requested.is_empty() {
        return Ok(BENCHMARKS.iter().filter(|b| b.in_default_sweep).collect());
    }
    let mut selected = Vec::new();
    for name in requested {
        let benchmark = BENCHMARKS
            .iter()
            .find(|benchmark| benchmark.name == *name)
            .ok_or(*name)?;
        selected.push(benchmark);
    }
    Ok(selected)
}

fn run_benchmark(benchmark: &'static Benchmark) {
    if let Some(fh) = Syscall::spawn(benchmark.run as *const () as usize) {
        Syscall::wait_future(fh);
    } else {
        println!("Cannot spawn benchmark: {}", benchmark.name);
    }
}

fn available_names() -> String {
    BENCHMARKS
        .iter()
        .map(|benchmark| benchmark.name)
        .collect::<Vec<&str>>()
        .join(", ")
}

fn scenario_commands() -> Vec<Command> {
    BENCHMARKS
        .iter()
        .map(|benchmark| Command {
            name: benchmark.name,
            usage: "",
            summary: "",
        })
        .collect()
}

fn names_of(selected: &[&'static Benchmark]) -> String {
    selected
        .iter()
        .map(|benchmark| benchmark.name)
        .collect::<Vec<&str>>()
        .join(", ")
}
