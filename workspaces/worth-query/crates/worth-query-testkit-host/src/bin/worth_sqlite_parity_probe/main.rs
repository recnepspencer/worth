//! Opt-in WORTH side of the `--release` SQLite WAL parity benchmark
//! (`scripts/bench_sqlite_parity.py`). A `test = false` testkit binary: default
//! test and edit runs skip it (`--all-targets` clippy/check still lints it).
//! Each invocation runs one workload on a fresh Directory Home at `--location`
//! and prints one JSON report line. Debug-profile runs are refused unless
//! `--allow-debug`, and the run refuses to report allocations unless this
//! binary's counting allocator is installed.
#![allow(clippy::disallowed_methods)]

/// Attributes every allocation to the open measurement window of its thread.
#[global_allocator]
static ALLOCATOR: tracking_allocator::Allocator<std::alloc::System> =
    tracking_allocator::Allocator::system();

mod latency_report;
mod parity_home;
mod workloads;

use std::process::ExitCode;
use workloads::{ParityDurability, Scenario, WORKLOADS};
use worth_query_testkit_host::facade::host::commit_cost::{
    admit_profile, allocation_probe_is_installed, BuildProfile,
};

const USAGE: &str = "usage: worth_sqlite_parity_probe --workload <name> --location <new dir> \
[--rows N] [--checkpoints N] [--durability full|barrier|normal] [--warmup N] [--measured N] \
[--batch N] [--normal-interval N] [--maintenance background|sync] [--checkpoint-entries N] \
[--allow-debug]";

fn parse(args: &[String], profile: &'static str) -> Result<Scenario, String> {
    let mut scenario = Scenario {
        workload: "",
        rows: 1_000,
        prior_checkpoints: 0,
        durability: ParityDurability::Full,
        normal_interval: std::num::NonZeroU64::new(1_000).unwrap(),
        warmup: 20,
        measured: 100,
        batch: 1_000,
        location: std::path::PathBuf::new(),
        profile,
        checkpoint_limits: Default::default(),
    };
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        if flag == "--allow-debug" {
            continue;
        }
        let value = rest.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = || {
            value
                .parse::<u64>()
                .map_err(|e| format!("{flag} {value}: {e}"))
        };
        match flag.as_str() {
            "--workload" => {
                scenario.workload = WORKLOADS
                    .into_iter()
                    .find(|known| known == value)
                    .ok_or_else(|| format!("unknown workload {value}; known: {WORKLOADS:?}"))?;
            }
            "--location" => scenario.location = value.into(),
            "--maintenance" => {
                use worth_query_host::facade::WorthQueryMaintenanceExecutionMode as Mode;
                let mode = match value.as_str() {
                    "background" => Mode::BackgroundBounded,
                    "sync" => Mode::SynchronousOnCommit,
                    other => return Err(format!("unknown --maintenance {other}")),
                };
                scenario.checkpoint_limits = scenario.checkpoint_limits.with_maintenance_mode(mode);
            }
            "--checkpoint-entries" => {
                // A count trigger due every N journal entries, other limits default.
                let entries = std::num::NonZeroU64::new(number()?)
                    .ok_or("--checkpoint-entries must be nonzero")?;
                let defaults =
                    worth_query_host::facade::WorthQueryApplicationHomeCheckpointLimits::default();
                scenario.checkpoint_limits =
                    worth_query_host::facade::WorthQueryApplicationHomeCheckpointLimits::new(
                        entries,
                        defaults.payload_bytes(),
                    )
                    .with_maintenance_mode(scenario.checkpoint_limits.maintenance_mode());
            }
            "--rows" => scenario.rows = number()?,
            "--checkpoints" => scenario.prior_checkpoints = number()?,
            "--durability" => {
                scenario.durability = ParityDurability::parse(value)
                    .ok_or_else(|| format!("unknown durability {value}"))?;
            }
            "--warmup" => scenario.warmup = number()?,
            "--measured" => scenario.measured = number()?,
            "--batch" => scenario.batch = number()?,
            "--normal-interval" => {
                scenario.normal_interval = std::num::NonZeroU64::new(number()?)
                    .ok_or("--normal-interval must be nonzero")?;
            }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    if scenario.workload.is_empty() || scenario.location.as_os_str().is_empty() {
        return Err("--workload and --location are required".to_owned());
    }
    if scenario.location.exists() {
        return Err(format!(
            "{} must not exist yet",
            scenario.location.display()
        ));
    }
    if scenario.rows == 0 || scenario.measured == 0 {
        return Err("--rows and --measured must be nonzero".to_owned());
    }
    Ok(scenario)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let allow_debug = args.iter().any(|arg| arg == "--allow-debug");
    let profile = match admit_profile(cfg!(debug_assertions), allow_debug) {
        Ok(BuildProfile::Release) => "release",
        Ok(BuildProfile::DebugAllowed) => "debug",
        Err(refused) => {
            eprintln!("{refused}");
            return ExitCode::from(3);
        }
    };
    if !allocation_probe_is_installed() {
        eprintln!("the counting global allocator does not report allocation windows");
        return ExitCode::from(4);
    }
    let scenario = match parse(&args, profile) {
        Ok(scenario) => scenario,
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    println!("{}", workloads::run(&scenario));
    ExitCode::SUCCESS
}
