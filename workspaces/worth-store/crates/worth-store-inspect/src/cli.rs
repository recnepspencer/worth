use std::{
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    BlobSelection, InspectionDenial, InspectionDenialKind, StoreInspection, VerificationCursor,
    DEFAULT_MEMORY_MB,
};

mod arguments;
mod cursor_file;

use arguments::{CliRequest, Command};

const REPORT_PROTOCOL: &str = "store.physical.integrity-observation";
const REPORT_VERSION: u16 = 1;

pub const STORE_USAGE: &str = "Usage:
  store inspect <DIR> [--json]
  store verify <DIR> [--resume <CURSOR_FILE>] [--max-memory-mb <MB>] [--json]
  store blobs <DIR> [--namespace <SCOPE_DIGEST>] [--prefix <OBJECT_HEX>] [--verify-chunks] [--json]
  store recover <DIR> --dry-run [--json]";

pub fn run_cli(
    args: impl IntoIterator<Item = OsString>,
    output: &mut dyn Write,
    diagnostics: &mut dyn Write,
) -> i32 {
    let request = match arguments::parse(args) {
        Ok(Some(request)) => request,
        Ok(None) => {
            return if writeln!(output, "{STORE_USAGE}").is_ok() {
                0
            } else {
                1
            };
        }
        Err(error) => {
            let _ = writeln!(diagnostics, "{error}\n{STORE_USAGE}");
            return 2;
        }
    };
    match execute(&request, output) {
        Ok(()) => 0,
        Err(error) => {
            if request.json {
                let _ = write_json(
                    output,
                    "refused",
                    ErrorReport {
                        code: error.kind(),
                        subject: error.subject(),
                    },
                );
            } else {
                let _ = writeln!(diagnostics, "{error}");
            }
            1
        }
    }
}

fn execute(request: &CliRequest, output: &mut dyn Write) -> Result<(), InspectionDenial> {
    let budget = match request.command {
        Command::Verify { max_memory_mb, .. } => max_memory_mb,
        _ => DEFAULT_MEMORY_MB,
    };
    let store = StoreInspection::open(&request.directory, budget)?;
    match &request.command {
        Command::Inspect => {
            let inventory = store.inspect()?;
            if request.json {
                write_json(output, "inventory", &inventory)
            } else {
                write_text(output, format_args!(
                    "Store format {} · root {} · {} selected records · {} WAL frames · {} blob generations",
                    inventory.format_version, inventory.root_generation, inventory.selected_records,
                    inventory.wal.frames, inventory.blobs.matched_generations,
                ))
            }
        }
        Command::Verify { resume, .. } => verify(&store, resume.as_deref(), request.json, output),
        Command::Blobs {
            selection,
            verify_chunks,
        } => {
            let summary = store.blobs(selection, *verify_chunks, |entry| {
                if request.json {
                    write_json(output, "blob", &entry)
                } else {
                    write_text(
                        output,
                        format_args!(
                            "{} generation {} · {} bytes",
                            entry.object, entry.generation, entry.logical_bytes
                        ),
                    )
                }
            })?;
            if request.json {
                write_json(output, "blob_summary", &summary)
            } else {
                write_text(
                    output,
                    format_args!(
                        "{} generations matched · {} bytes",
                        summary.matched_generations, summary.logical_bytes
                    ),
                )
            }
        }
        Command::Recover => {
            let report = store.recover_dry_run()?;
            if request.json {
                write_json(output, "recovery_dry_run", &report)
            } else {
                write_text(output, format_args!(
                    "Dry run · root {} · {} sealed WAL frames · {} incomplete tail bytes · 0 bytes written",
                    report.root_generation, report.sealed_wal.frames, report.would_discard_tail_bytes,
                ))
            }
        }
    }
}

fn verify(
    store: &StoreInspection,
    resume: Option<&Path>,
    json: bool,
    output: &mut dyn Write,
) -> Result<(), InspectionDenial> {
    let resume = resume.map(cursor_file::read).transpose()?;
    let summary = store.verify(resume, |cursor| {
        if json {
            write_json(output, "progress", CursorReport { cursor })
        } else {
            write_text(
                output,
                format_args!("Verified {} selected records", cursor.records_complete()),
            )
        }
    })?;
    if json {
        write_json(output, "verified", &summary)
    } else {
        write_text(
            output,
            format_args!(
                "Verified root {} · {} records · {} WAL frames · {} blob generations",
                summary.root_generation,
                summary.records_verified,
                summary.wal_frames,
                summary.blob_generations,
            ),
        )
    }
}

fn write_json(
    output: &mut dyn Write,
    event: &'static str,
    data: impl Serialize,
) -> Result<(), InspectionDenial> {
    serde_json::to_writer(
        &mut *output,
        &Report {
            protocol: REPORT_PROTOCOL,
            version: REPORT_VERSION,
            event,
            data,
        },
    )
    .map_err(|error| InspectionDenial::io("output", error.into()))?;
    output
        .write_all(b"\n")
        .and_then(|()| output.flush())
        .map_err(|error| InspectionDenial::io("output", error))
}

fn write_text(
    output: &mut dyn Write,
    value: std::fmt::Arguments<'_>,
) -> Result<(), InspectionDenial> {
    writeln!(output, "{value}").map_err(|error| InspectionDenial::io("output", error))
}

#[derive(Serialize)]
struct Report<T> {
    protocol: &'static str,
    version: u16,
    event: &'static str,
    data: T,
}

#[derive(Serialize)]
struct CursorReport {
    cursor: VerificationCursor,
}

#[derive(Serialize)]
struct ErrorReport {
    code: InspectionDenialKind,
    subject: &'static str,
}
