use worth_store_physical_format::{
    integrity::*, store_namespace::StableStoreIdentity, BlobRecordKind, DurableExtentManifest,
    DurableExtentRecordPlacement, ExtentChunkFrame, PhysicalArtifactReadTarget as Target,
    PhysicalRecordFormatDeclaration as Format, RecordArtifactFile, SelectedRecordContentClass,
    BLOB_CHUNK_FRAME_MAX_BYTES, EXTENT_ARENA_MANIFEST_FRAME_BYTES,
};

use super::{
    media::{ScrubMedia, Window},
    records::range,
    Advance, IntegrityFinding, ScrubStepDenial as Denial, ScrubStepReport, StepLimit,
};

pub(super) struct ExtentWalk {
    placement: DurableExtentRecordPlacement,
    manifest: DurableExtentManifest,
    membership: IntegrityValidatedExtentMembership,
    format: Format,
    next: u32,
    intact: bool,
    blob_chunk: Option<Vec<u8>>,
}

impl ExtentWalk {
    pub(super) fn new(
        placement: DurableExtentRecordPlacement,
        validated: &IntegrityValidatedExtentManifest<'_>,
        bytes: &[u8],
    ) -> Result<Self, Denial> {
        let (manifest, format) =
            DurableExtentManifest::decode(bytes).map_err(|_| Denial::InvalidCatalog)?;
        let blob_chunk = if placement.content_class()
            == SelectedRecordContentClass::Blob(BlobRecordKind::Chunk)
        {
            let bytes = placement.payload_bytes();
            if bytes > BLOB_CHUNK_FRAME_MAX_BYTES as u64 {
                return Err(Denial::InvalidArtifactLength { bytes });
            }
            Some(Vec::with_capacity(bytes as usize))
        } else {
            None
        };
        Ok(Self {
            placement,
            manifest,
            membership: validated.membership(),
            format,
            next: 1,
            intact: true,
            blob_chunk,
        })
    }

    pub(super) fn manifest_scope(
        store: StableStoreIdentity,
        format: Format,
        placement: DurableExtentRecordPlacement,
    ) -> (Target, PhysicalArtifactScope) {
        let arena = placement.arena_range();
        let scope = PhysicalArtifactScope::extent_manifest(
            store,
            format,
            placement,
            range(arena.offset(), EXTENT_ARENA_MANIFEST_FRAME_BYTES as u64),
        );
        (arena_target(placement), scope)
    }

    pub(super) fn advance(
        &mut self,
        store: StableStoreIdentity,
        media: &ScrubMedia<'_>,
        limit: &mut StepLimit,
        report: &mut ScrubStepReport,
    ) -> Result<Advance, Denial> {
        let Some(frame) =
            ExtentChunkFrame::of(self.manifest, self.membership.frame_layout(), self.next)
        else {
            self.finish(store, report);
            return Ok(Advance::Done);
        };
        let arena = self.placement.arena_range();
        let range = range(arena.offset() + frame.offset(), u64::from(frame.length()));
        let scope = PhysicalArtifactScope::extent_chunk(
            store,
            self.format,
            frame.coordinate(),
            range,
            arena,
        );
        let target = arena_target(self.placement);
        match media.read(target, scope, range, limit, report)? {
            Window::StepFull => return Ok(Advance::StepFull),
            Window::Rejected => self.intact = false,
            Window::Bytes(bytes, _) => self.inspect_chunk(frame, target, scope, &bytes, report),
        }
        self.next += 1;
        Ok(Advance::Advanced)
    }

    fn inspect_chunk(
        &mut self,
        frame: ExtentChunkFrame,
        target: Target,
        scope: PhysicalArtifactScope,
        bytes: &[u8],
        report: &mut ScrubStepReport,
    ) {
        let input = UntrustedPhysicalArtifact::from_bounded_bytes(bytes);
        match validate_extent_chunk_membership(input, scope, self.membership).0 {
            ExtentChunkIntegrityValidation::Intact(validated) => {
                report.bytes_verified += scope.byte_range().length();
                if self.intact
                    && let Some(payload) = &mut self.blob_chunk
                {
                    let projection = validated
                        .project_chunk(input, frame.coordinate())
                        .expect("validated chunk has the selected coordinate");
                    payload.extend_from_slice(&bytes[projection.payload_range()]);
                }
            }
            ExtentChunkIntegrityValidation::Rejected(rejection) => {
                self.intact = false;
                report.findings.push(IntegrityFinding {
                    artifact: target,
                    rejection,
                });
            }
        }
    }

    fn finish(&self, store: StableStoreIdentity, report: &mut ScrubStepReport) {
        if !self.intact {
            return;
        }
        report.extents_verified += 1;
        if let Some(payload) = &self.blob_chunk {
            let scope = PhysicalArtifactScope::blob_chunk_frame(
                store,
                self.placement.record(),
                range(0, self.placement.payload_bytes()),
            );
            let artifact = arena_target(self.placement);
            let input = UntrustedPhysicalArtifact::from_bounded_bytes(payload);
            match validate_blob_record(input, scope).0 {
                BlobRecordIntegrityValidation::Intact(_) => report.blob_chunks_verified += 1,
                BlobRecordIntegrityValidation::Rejected(rejection) => {
                    report.findings.push(IntegrityFinding {
                        artifact,
                        rejection,
                    });
                }
            }
        }
    }
}

fn arena_target(placement: DurableExtentRecordPlacement) -> Target {
    Target::Record(RecordArtifactFile::ExtentArena {
        arena: placement.arena_range().arena().get(),
    })
}
