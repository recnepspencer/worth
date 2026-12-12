//! `worth-devtools store <command> <path> [options]`: offline, read-only
//! reports on one home's store directory.
//!
//! Exit status: `0` when the report is clean, `1` when `verify` fails a
//! check or `scrub` finds bit rot, `2` when the command cannot run.
#![forbid(unsafe_code)]

use std::io::{Read, Write as _};
use std::process::ExitCode;
use worth_devtools::{AuditVerifier, ExpectedInterval, TrustedAuditPolicy};
use worth_query_host::{AuditSigner, RecoveryLimits};

use worth_devtools::{Error, StoreDirectory};
use worth_query_host::HomeId;

const USAGE: &str = "usage: worth-devtools store <inspect|verify|blobs|recover|scrub> <path> \
[--json] [--dry-run] [--max-bytes-per-step N] [--home HEX32]
       worth-devtools audit verify PACKAGE PINS EXPECTED
Read-only original WAL inclusion. No principal projection, issuer authentication of CI rows,
or semantic replay. Independently retain pins (key id[32], epoch u64 LE, Ed25519 public key[32]
per accepted binding) and expected (enrollment id[32], terminal id[32], base and last LSN u64 LE).";
/// The default scrub step: sixteen 64 KiB chunks.
const DEFAULT_STEP_BYTES: u64 = 1 << 20;

/// One parsed command line.
struct Command {
    verb: String,
    directory: StoreDirectory,
    json: bool,
    dry_run: bool,
    step_bytes: u64,
}

fn parse(args: &[String]) -> Result<Command, Error> {
    let usage = || Error::Usage(USAGE.to_owned());
    let [group, verb, path, options @ ..] = args else {
        return Err(usage());
    };
    if group != "store" {
        return Err(usage());
    }
    let mut command = Command {
        verb: verb.clone(),
        directory: StoreDirectory::new(path),
        json: false,
        dry_run: false,
        step_bytes: DEFAULT_STEP_BYTES,
    };
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match option.as_str() {
            "--json" => command.json = true,
            "--dry-run" => command.dry_run = true,
            "--max-bytes-per-step" => {
                let value = options.next().and_then(|value| value.parse().ok());
                command.step_bytes = value.filter(|bytes| *bytes > 0).ok_or_else(usage)?;
            }
            "--home" => {
                let home = options
                    .next()
                    .and_then(|value| parse_home(value))
                    .ok_or_else(usage)?;
                command.directory = command.directory.with_home(home);
            }
            other => return Err(Error::Usage(format!("unknown option `{other}`\n{USAGE}"))),
        }
    }
    Ok(command)
}

fn parse_home(hex: &str) -> Option<HomeId> {
    let mut bytes = [0u8; 16];
    if hex.len() != 32 {
        return None;
    }
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(HomeId::from_bytes(bytes))
}

/// The report's rendering and whether it is clean.
fn run(command: &Command) -> Result<(String, bool), Error> {
    let directory = &command.directory;
    let render = |json: String, text: String| if command.json { json } else { text };
    Ok(match command.verb.as_str() {
        "inspect" => {
            let report = directory.inspect()?;
            (render(report.to_json(), report.to_text()), true)
        }
        "verify" => {
            let report = directory.verify()?;
            (render(report.to_json(), report.to_text()), report.passed())
        }
        "blobs" => {
            let report = directory.blobs()?;
            (render(report.to_json(), report.to_text()), true)
        }
        "recover" if command.dry_run => {
            let report = directory.recover_dry_run()?;
            (
                render(report.to_json(), report.to_text()),
                report.directory_untouched,
            )
        }
        "recover" => {
            return Err(Error::Usage(
                "recover runs only as --dry-run; reopen the home to recover it".to_owned(),
            ))
        }
        "scrub" => {
            let report = directory.scrub(command.step_bytes)?;
            (render(report.to_json(), report.to_text()), report.clean())
        }
        other => return Err(Error::Usage(format!("unknown command `{other}`\n{USAGE}"))),
    })
}

fn audit(package: &str, pins: &str, expected: &str) -> Result<(String, bool), Error> {
    let bad = || Error::Usage("missing or invalid external audit inputs".to_owned());
    let open = |path: &str| std::fs::File::open(path).map_err(|_| bad());
    let mut policy = TrustedAuditPolicy::default();
    let mut bindings = std::io::BufReader::new(open(pins)?);
    let mut count = 0;
    loop {
        let mut key_id = [0; 32];
        let (first, rest) = key_id.split_at_mut(1);
        if bindings.read(first).map_err(|_| bad())? == 0 {
            break;
        }
        let mut epoch = [0; 8];
        let mut key = [0; 32];
        bindings.read_exact(rest).map_err(|_| bad())?;
        bindings.read_exact(&mut epoch).map_err(|_| bad())?;
        bindings.read_exact(&mut key).map_err(|_| bad())?;
        policy.pin(
            AuditSigner {
                key_id,
                policy_epoch: u64::from_le_bytes(epoch),
            },
            key,
        )?;
        count += 1u64;
    }
    if count == 0 {
        return Err(bad());
    }
    let mut bounds = open(expected)?;
    let (mut enrollment, mut terminal, mut base, mut end) = ([0; 32], [0; 32], [0; 8], [0; 8]);
    for dst in [
        enrollment.as_mut_slice(),
        &mut terminal,
        &mut base,
        &mut end,
    ] {
        bounds.read_exact(dst).map_err(|_| bad())?;
    }
    if bounds.read(&mut [0]).map_err(|_| bad())? != 0 {
        return Err(bad());
    }
    let expected = ExpectedInterval {
        enrollment,
        terminal,
        base_lsn: u64::from_le_bytes(base),
        last_lsn: u64::from_le_bytes(end),
    };
    let verified = AuditVerifier::new(policy, RecoveryLimits::default())
        .verify(&mut std::io::BufReader::new(open(package)?), expected)?;
    let s = verified.summary();
    let report = format!(
        "verified ({}, {}] publications={} unattributed={} signer_transitions={} included_writes={} semantic_replay=not_run",
        s.base_lsn(), s.last_lsn(), s.publications(), s.unattributed_publications(),
        s.signer_transitions().len(), s.included_writes(),
    );
    Ok((report, true))
}

fn main() -> ExitCode {
    let args: Result<Vec<String>, Error> = (std::env::args_os().skip(1))
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| Error::Usage(format!("argument {arg:?} is not UTF-8\n{USAGE}")))
        })
        .collect();
    let outcome = args.and_then(|args| match args.as_slice() {
        [group, verb, package, pins, expected] if group == "audit" && verb == "verify" => {
            audit(package, pins, expected)
        }
        [flag] if flag == "--help" => Ok((USAGE.to_owned(), true)),
        [group, verb, flag] if group == "audit" && verb == "verify" && flag == "--help" => {
            Ok((USAGE.to_owned(), true))
        }
        _ => parse(&args).and_then(|command| run(&command)),
    });
    let (text, status) = match outcome {
        Ok((report, true)) => (report, ExitCode::SUCCESS),
        Ok((report, false)) => (report, ExitCode::from(1)),
        Err(error) => {
            let mut stderr = std::io::stderr();
            // Exit 2 whether or not the message reached standard error.
            return match writeln!(stderr, "worth-devtools: {error}") {
                Ok(()) | Err(_) => ExitCode::from(2),
            };
        }
    };
    let mut stdout = std::io::stdout();
    let line = if text.ends_with('\n') {
        text
    } else {
        format!("{text}\n")
    };
    match stdout.write_all(line.as_bytes()) {
        Ok(()) => status,
        Err(_) => ExitCode::from(2),
    }
}
