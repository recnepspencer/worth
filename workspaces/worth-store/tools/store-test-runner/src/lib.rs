mod arguments;
mod execution;
mod plan;
mod product;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use arguments::Arguments;

pub fn run_from_environment() -> ExitCode {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    run_cli(arguments, &mut io::stdout(), &mut io::stderr())
}

fn run_cli(arguments: Vec<String>, stdout: &mut dyn Write, stderr: &mut dyn Write) -> ExitCode {
    match run(arguments, &workspace_root(), stdout) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(stderr, "store-test-runner: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    arguments: Vec<String>,
    workspace_root: &Path,
    stdout: &mut dyn Write,
) -> Result<(), String> {
    if arguments::help_requested(&arguments) {
        return writeln!(stdout, "{}", arguments::usage()).map_err(|error| error.to_string());
    }
    let arguments = Arguments::parse(arguments)?;
    run_planned_product(arguments, workspace_root, stdout)
}

fn run_planned_product(
    arguments: Arguments,
    workspace_root: &Path,
    stdout: &mut dyn Write,
) -> Result<(), String> {
    let plan = plan::TestPlan::build(&arguments.product, workspace_root)?;

    if arguments.list {
        for unit in plan.units() {
            writeln!(stdout, "{}\t{}", unit.identity(), unit.display_command())
                .map_err(|error| error.to_string())?;
        }
        return Ok(());
    }

    writeln!(
        stdout,
        "{}: {} unit(s)",
        plan.product_name(),
        plan.units().len()
    )
    .map_err(|error| error.to_string())?;
    let clock = worth_execution::MonotonicClock::system();
    let started = clock.now();
    execution::execute(plan.units(), arguments.target_root.as_deref())?;
    writeln!(
        stdout,
        "{}: passed in {:.2}s",
        plan.product_name(),
        clock.now().duration_since(started).as_secs_f64()
    )
    .map_err(|error| error.to_string())
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("runner must live under tools/<crate>")
        .to_path_buf()
}

#[cfg(test)]
mod cli_tests;
