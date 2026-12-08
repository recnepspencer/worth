use crate::application_home::storage::{BlobError, BlobWriteSession};
use std::io::{self, Read};
use worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock;
use worth_runtime_world::facade::{BlobStageUpload, StagedBlob};

use super::BlobAccessDenial;

/// A quota-accounted upload into the Home's reserved staging namespace.
#[must_use = "finishing makes the staging available to an action"]
pub struct StagedBlobWriter<'home> {
    upload: BlobWriteSession<'home>,
    staging: BlobStageUpload<'home>,
    clock: &'home WorthQueryAdmissionClock,
    failed: bool,
}

impl<'home> StagedBlobWriter<'home> {
    pub(super) fn new(
        upload: BlobWriteSession<'home>,
        staging: BlobStageUpload<'home>,
        clock: &'home WorthQueryAdmissionClock,
    ) -> Self {
        Self {
            upload,
            staging,
            clock,
            failed: false,
        }
    }

    pub fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), BlobAccessDenial> {
        self.require_open()?;
        let result = self
            .staging
            .reserve_bytes(bytes.len() as u64)
            .map_err(BlobAccessDenial::from)
            .and_then(|()| {
                self.upload
                    .write_chunk(bytes)
                    .map_err(BlobAccessDenial::from)
            });
        self.failed = result.is_err();
        result
    }

    pub fn copy_from_reader(&mut self, reader: &mut impl Read) -> Result<u64, BlobAccessDenial> {
        self.require_open()?;
        let mut window = vec![0; 256 * 1024];
        let mut copied = 0;
        loop {
            let count = match reader.read(&mut window) {
                Ok(0) => return Ok(copied),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    self.failed = true;
                    return Err(BlobError::SourceRead(error).into());
                }
            };
            self.write_chunk(&window[..count])?;
            copied += count as u64;
        }
    }

    pub fn finish(self) -> Result<StagedBlob, BlobAccessDenial> {
        self.require_open()?;
        let head = self.upload.commit()?;
        Ok(self.staging.finish(
            head.etag.bytes(),
            head.byte_len,
            self.clock.sampler().monotonic(),
        )?)
    }

    fn require_open(&self) -> Result<(), BlobAccessDenial> {
        if self.failed {
            Err(BlobError::UploadFailed.into())
        } else {
            Ok(())
        }
    }
}
