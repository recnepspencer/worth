use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
};

use serde::Deserialize;

use super::{REPORT_PROTOCOL, REPORT_VERSION};
use crate::{
    media::Media, InspectionDenial as Denial, InspectionDenialKind as Kind, VerificationCursor,
};

const MAX_CURSOR_BYTES: usize = 4096;
const SUBJECT: &str = "verification_cursor";

pub(super) fn read(path: &Path) -> Result<VerificationCursor, Denial> {
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(invalid)?;
    let source = Media::open(parent)?;
    let mut artifact = source.artifact(Path::new(name), SUBJECT)?;
    if artifact.len() <= MAX_CURSOR_BYTES as u64 {
        let raw = artifact.read_at(0, artifact.len() as usize, MAX_CURSOR_BYTES)?;
        if let Ok(cursor) = serde_json::from_slice::<VerificationCursor>(&raw) {
            artifact.finish()?;
            return Ok(cursor);
        }
        artifact.read_at(0, 0, 0)?;
    }
    let cursor = read_report(BufReader::new(&mut artifact))?;
    artifact.finish()?;
    Ok(cursor)
}

fn read_report(mut reader: impl BufRead) -> Result<VerificationCursor, Denial> {
    let mut line = Vec::with_capacity(MAX_CURSOR_BYTES + 1);
    let mut latest = None;
    loop {
        line.clear();
        let read = (&mut reader)
            .take((MAX_CURSOR_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|error| Denial::io(SUBJECT, error))?;
        if read == 0 {
            return latest.ok_or_else(invalid);
        }
        if read > MAX_CURSOR_BYTES {
            return Err(invalid());
        }
        let envelope: CursorEnvelope = match serde_json::from_slice(&line) {
            Ok(envelope) => envelope,
            Err(error) if error.is_eof() && !line.ends_with(b"\n") => {
                return latest.ok_or_else(invalid)
            }
            Err(_) => return Err(invalid()),
        };
        if envelope.protocol != REPORT_PROTOCOL || envelope.version != REPORT_VERSION {
            return Err(invalid());
        }
        match envelope.event.as_str() {
            "progress" | "verified" => latest = Some(envelope.data.cursor.ok_or_else(invalid)?),
            "refused" => return latest.ok_or_else(invalid),
            _ => return Err(invalid()),
        }
    }
}

fn invalid() -> Denial {
    Denial::new(Kind::InvalidCursor, SUBJECT)
}

#[derive(Deserialize)]
struct CursorEnvelope {
    protocol: String,
    version: u16,
    event: String,
    data: CursorData,
}

#[derive(Deserialize)]
struct CursorData {
    cursor: Option<VerificationCursor>,
}
