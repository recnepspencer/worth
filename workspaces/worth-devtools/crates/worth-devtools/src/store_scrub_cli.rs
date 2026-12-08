use std::{
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use worth_store::physical_runtime::{DirectoryScrub, ScrubBudget};

pub(super) const USAGE: &str =
    "Usage: worth-devtools store scrub <DIR> [--json] [--max-bytes-per-step BYTES]";
const DEFAULT_BYTES_PER_STEP: u64 = 4 * 1024 * 1024;
const STEP_DURATION: Duration = Duration::from_millis(250);

pub(super) fn run(
    args: impl Iterator<Item = OsString>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> ExitCode {
    let result = Options::parse(args).and_then(|options| match options {
        Some(options) => scrub(options, out),
        None => writeln!(out, "{USAGE}")
            .map(|()| ExitCode::SUCCESS)
            .map_err(|error| error.to_string()),
    });
    match result {
        Ok(status) => status,
        Err(error) => {
            let _ = writeln!(err, "store scrub: {error}");
            ExitCode::from(2)
        }
    }
}

struct Options {
    directory: PathBuf,
    json: bool,
    budget: ScrubBudget,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Self>, String> {
        let directory = args.next().ok_or(USAGE)?;
        if directory == "--help" && args.next().is_none() {
            return Ok(None);
        }
        if directory.is_empty() || directory.to_string_lossy().starts_with('-') {
            return Err(USAGE.into());
        }
        let mut json = false;
        let mut max_bytes_read = None;
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("--json") if !json => json = true,
                Some("--max-bytes-per-step") if max_bytes_read.is_none() => {
                    max_bytes_read = Some(
                        args.next()
                            .and_then(|arg| arg.to_str()?.parse::<u64>().ok())
                            .filter(|&bytes| bytes != 0)
                            .ok_or("--max-bytes-per-step requires a positive byte count")?,
                    );
                }
                _ => return Err(USAGE.into()),
            }
        }
        Ok(Some(Self {
            directory: directory.into(),
            json,
            budget: ScrubBudget {
                max_bytes_read: max_bytes_read.unwrap_or(DEFAULT_BYTES_PER_STEP),
                max_duration: STEP_DURATION,
            },
        }))
    }
}

fn scrub(options: Options, out: &mut impl Write) -> Result<ExitCode, String> {
    let store = DirectoryScrub::open(&options.directory).map_err(|error| error.to_string())?;
    let mut cursor = None;
    let mut findings = false;
    loop {
        let mut step = store
            .scrub_step(cursor, options.budget)
            .map_err(|error| error.to_string())?;
        findings |= !step.findings.is_empty();
        if options.json {
            step.write_ndjson_line(out)
        } else {
            write_summary(out, &step)
        }
        .map_err(|error| error.to_string())?;
        cursor = step.cursor.take();
        if cursor.is_none() {
            out.flush().map_err(|error| error.to_string())?;
            return Ok(if findings {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            });
        }
    }
}

fn write_summary(
    out: &mut impl Write,
    step: &worth_store::physical_runtime::ScrubStepReport,
) -> io::Result<()> {
    writeln!(
        out,
        "Verified {} pages, {} extents, {} blob chunks, {} WAL frames ({} bytes)",
        step.pages_verified,
        step.extents_verified,
        step.blob_chunks_verified,
        step.wal_frames_verified,
        step.bytes_verified
    )?;
    for finding in &step.findings {
        writeln!(
            out,
            "{:?} at {}: {:?}",
            finding.artifact(),
            finding.scope().byte_range().offset(),
            finding.rejection()
        )?;
    }
    Ok(())
}
