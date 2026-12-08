use super::{BlobSelection, OsString, PathBuf, DEFAULT_MEMORY_MB};

pub(super) struct CliRequest {
    pub(super) directory: PathBuf,
    pub(super) command: Command,
    pub(super) json: bool,
}

pub(super) enum Command {
    Inspect,
    Verify {
        resume: Option<PathBuf>,
        max_memory_mb: usize,
    },
    Blobs {
        selection: BlobSelection,
        verify_chunks: bool,
    },
    Recover,
}

pub(super) fn parse(
    args: impl IntoIterator<Item = OsString>,
) -> Result<Option<CliRequest>, &'static str> {
    let mut args = args.into_iter();
    let command = args.next().ok_or("a Store command is required")?;
    let command = command.to_str().ok_or("invalid Store command")?;
    if matches!(command, "--help" | "-h" | "help") {
        return Ok(None);
    }
    if !matches!(command, "inspect" | "verify" | "blobs" | "recover") {
        return Err("unknown Store command");
    }
    let directory = args.next().ok_or("a Store directory is required")?;
    if directory == "--help" || directory == "-h" {
        return Ok(None);
    }
    if directory
        .to_str()
        .is_some_and(|value| value.starts_with("--"))
    {
        return Err("pass the Store directory before command options");
    }

    let mut json = false;
    let mut resume = None;
    let mut max_memory_mb = None;
    let mut namespace = None;
    let mut prefix = None;
    let mut verify_chunks = false;
    let mut dry_run = false;
    while let Some(flag) = args.next() {
        match (command, flag.to_str()) {
            (_, Some("--json")) if !json => json = true,
            ("verify", Some("--resume")) if resume.is_none() => {
                resume = Some(args.next().ok_or("--resume requires a cursor file")?.into());
            }
            ("verify", Some("--max-memory-mb")) if max_memory_mb.is_none() => {
                max_memory_mb = Some(
                    args.next()
                        .and_then(|n| n.to_str()?.parse::<usize>().ok())
                        .filter(|&n| n != 0)
                        .ok_or("--max-memory-mb requires a positive integer")?,
                );
            }
            ("blobs", Some("--namespace")) if namespace.is_none() => {
                namespace = Some(
                    args.next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or("--namespace requires a hexadecimal scope digest")?,
                );
            }
            ("blobs", Some("--prefix")) if prefix.is_none() => {
                prefix = Some(
                    args.next()
                        .and_then(|value| value.into_string().ok())
                        .ok_or("--prefix requires a hexadecimal object prefix")?,
                );
            }
            ("blobs", Some("--verify-chunks")) if !verify_chunks => verify_chunks = true,
            ("recover", Some("--dry-run")) if !dry_run => dry_run = true,
            _ => return Err("unknown or duplicate option for this Store command"),
        }
    }
    let command = match command {
        "inspect" => Command::Inspect,
        "verify" => Command::Verify {
            resume,
            max_memory_mb: max_memory_mb.unwrap_or(DEFAULT_MEMORY_MB),
        },
        "blobs" => Command::Blobs {
            selection: BlobSelection::new(namespace.as_deref(), prefix.as_deref())
                .map_err(|_| "invalid blob namespace digest or object prefix")?,
            verify_chunks,
        },
        "recover" if dry_run => Command::Recover,
        "recover" => return Err("recover requires --dry-run"),
        _ => unreachable!("validated Store command"),
    };
    Ok(Some(CliRequest {
        directory: directory.into(),
        command,
        json,
    }))
}
