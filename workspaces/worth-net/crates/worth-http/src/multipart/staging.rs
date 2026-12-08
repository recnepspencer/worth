use bytes::Bytes;
use worth_query_host::{
    facade::{
        blobs::{BlobAccessDenial, BlobPutOptions, BlobRef, StagedBlobWriter},
        WorthQueryUserFacingRefusal,
    },
    InstallableProgram, Session,
};

use super::{
    headers::{part_headers, Part},
    scanner::{Delimiter, Scanner},
    MultipartFile, MultipartPartLimits,
};
use crate::protocol::{HttpDisclosurePosture, ProblemDetails};

pub(super) struct MultipartStagingGuard<'request, 'home, P: InstallableProgram> {
    session: &'request Session<'home, P>,
    limits: MultipartPartLimits,
    disclosure: HttpDisclosurePosture,
    files: Vec<MultipartFile>,
    first: Option<StagedBlobWriter<'home>>,
    remaining: u64,
}

impl<'request, 'home, P: InstallableProgram> MultipartStagingGuard<'request, 'home, P> {
    pub(super) fn open(
        session: &'request Session<'home, P>,
        limits: MultipartPartLimits,
        disclosure: HttpDisclosurePosture,
    ) -> Result<Self, ProblemDetails> {
        let first = begin(session).map_err(|denial| problem(denial, disclosure))?;
        Ok(Self {
            session,
            limits,
            disclosure,
            files: Vec::new(),
            first: Some(first),
            remaining: limits.max_total_file_bytes,
        })
    }

    pub(super) fn files(&self) -> &[MultipartFile] {
        &self.files
    }

    pub(super) fn committed(&mut self, references: &[BlobRef]) {
        self.files.retain(|file| {
            !references
                .iter()
                .any(|reference| reference.was_staged_as(file.staging))
        });
    }

    pub(super) fn read(
        &mut self,
        boundary: &[u8],
        next: impl FnMut() -> Result<Option<Bytes>, ProblemDetails>,
        max_json_bytes: usize,
    ) -> Result<Vec<u8>, ProblemDetails> {
        let parts = (self.limits.max_files as u64).saturating_add(1);
        let overhead = parts.saturating_add(1).saturating_mul(
            (self.limits.max_part_header_bytes as u64).saturating_add(boundary.len() as u64 + 8),
        );
        let wire_bytes = overhead
            .saturating_add(max_json_bytes as u64)
            .saturating_add(self.limits.max_total_file_bytes);
        let mut scanner = Scanner::new(next, boundary, wire_bytes);
        let mut delimiter = scanner.first()?;
        let mut command = None;
        while delimiter == Delimiter::Part {
            let part = part_headers(&mut scanner, self.limits.max_part_header_bytes)?;
            if part.name == "command" && part.filename.is_none() {
                if command.is_some() {
                    return Err(ProblemDetails::bad_request());
                }
                let mut bytes = Vec::new();
                delimiter = scanner.part(|chunk| {
                    if chunk.len() > max_json_bytes - bytes.len() {
                        return Err(ProblemDetails::too_large());
                    }
                    bytes.extend_from_slice(chunk);
                    Ok(())
                })?;
                command = Some(bytes);
            } else {
                delimiter = self.stage_file(part, &mut scanner)?;
            }
        }
        scanner.end()?;
        command
            .filter(|_| !self.files.is_empty())
            .ok_or_else(ProblemDetails::bad_request)
    }

    fn stage_file(
        &mut self,
        part: Part,
        scanner: &mut Scanner<impl FnMut() -> Result<Option<Bytes>, ProblemDetails>>,
    ) -> Result<Delimiter, ProblemDetails> {
        if self.files.len() == self.limits.max_files {
            return Err(ProblemDetails::too_large());
        }
        let mut writer = match self.first.take() {
            Some(writer) => writer,
            None => begin(self.session).map_err(|denial| problem(denial, self.disclosure))?,
        };
        let mut file_remaining = self.limits.max_file_bytes;
        let delimiter = scanner.part(|chunk| {
            let size = chunk.len() as u64;
            file_remaining = file_remaining
                .checked_sub(size)
                .ok_or_else(ProblemDetails::too_large)?;
            self.remaining = self
                .remaining
                .checked_sub(size)
                .ok_or_else(ProblemDetails::too_large)?;
            writer
                .write_chunk(chunk)
                .map_err(|denial| problem(denial, self.disclosure))
        })?;
        let staging = writer
            .finish()
            .map_err(|denial| problem(denial, self.disclosure))?;
        self.files.push(MultipartFile {
            name: part.name,
            filename: part.filename,
            staging: staging.id(),
        });
        Ok(delimiter)
    }
}

impl<P: InstallableProgram> Drop for MultipartStagingGuard<'_, '_, P> {
    fn drop(&mut self) {
        for file in &self.files {
            // Store or unresolved publication denials retain custody for
            // governed reclamation. A proven commit cannot be aborted here.
            let _ = self.session.blobs().abort_staged(file.staging);
        }
    }
}

fn begin<'home, P: InstallableProgram>(
    session: &Session<'home, P>,
) -> Result<StagedBlobWriter<'home>, BlobAccessDenial> {
    session.blobs().begin_stage(BlobPutOptions::default())
}

fn problem(denial: BlobAccessDenial, disclosure: HttpDisclosurePosture) -> ProblemDetails {
    if matches!(denial, BlobAccessDenial::StagingQuotaExceeded) {
        ProblemDetails::too_large()
    } else {
        ProblemDetails::from_summary(denial.user_summary(), disclosure)
    }
}
