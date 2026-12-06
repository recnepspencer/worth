use std::sync::Arc;

use super::*;

impl PersistedPhysicalRecoveryFrame {
    /// Heap wrapper size of `Arc<Vec<u8>>`: strong/weak counts plus the
    /// `Vec<u8>` header (`ArcInner<Vec<u8>>`), excluding the byte buffer.
    pub(super) const SHARED_BACKING_BYTES: usize =
        2 * std::mem::size_of::<usize>() + std::mem::size_of::<Vec<u8>>();

    pub fn new(
        subject: PersistedPhysicalDataFrameSubject,
        coordinate: RecordFrameCoordinate,
        bytes: &[u8],
    ) -> Option<Self> {
        Self::new_with_storage(
            subject,
            coordinate,
            bytes,
            &mut decode_storage::UnrestrictedDecodeStorage,
        )
        .ok()
    }
    /// The frame `new` admits for these bytes, sharing their allocation
    /// instead of copying it: same subject, coordinate and length checks.
    pub fn shared(
        subject: PersistedPhysicalDataFrameSubject,
        coordinate: RecordFrameCoordinate,
        bytes: Arc<Vec<u8>>,
    ) -> Option<Self> {
        frame_matches(subject, coordinate, Some(bytes.len())).then_some(Self {
            subject,
            coordinate,
            bytes,
        })
    }
    pub(super) fn new_with_storage<S: PhysicalRecoveryDecodeStorage>(
        subject: PersistedPhysicalDataFrameSubject,
        coordinate: RecordFrameCoordinate,
        bytes: &[u8],
        storage: &mut S,
    ) -> Result<Self, PhysicalRecoveryDecodeFailure<S::Denial>> {
        Self::joined_with_storage(subject, coordinate, [bytes, &[]], 0, storage)
    }
    /// The frame whose bytes are `parts[0]`, `zeros` zero bytes, then
    /// `parts[1]`.
    pub(super) fn joined_with_storage<S: PhysicalRecoveryDecodeStorage>(
        subject: PersistedPhysicalDataFrameSubject,
        coordinate: RecordFrameCoordinate,
        parts: [&[u8]; 2],
        zeros: usize,
        storage: &mut S,
    ) -> Result<Self, PhysicalRecoveryDecodeFailure<S::Denial>> {
        let length = parts[0]
            .len()
            .checked_add(zeros)
            .and_then(|length| length.checked_add(parts[1].len()));
        if !frame_matches(subject, coordinate, length) {
            return Err(PhysicalRecoveryProjectionDenial::InvalidFrame.into());
        }
        decode_storage::admit_reservation::<u8, S>(Self::SHARED_BACKING_BYTES, storage)?;
        let bytes = decode_storage::copy_box_joined(parts, zeros, storage)?;
        Ok(Self {
            subject,
            coordinate,
            bytes: Arc::new(bytes.into_vec()),
        })
    }
    pub const fn subject(&self) -> PersistedPhysicalDataFrameSubject {
        self.subject
    }
    pub const fn coordinate(&self) -> RecordFrameCoordinate {
        self.coordinate
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl PersistedPhysicalRecoveryManifest {
    pub fn new(coordinate: RecordFrameCoordinate, bytes: &[u8]) -> Option<Self> {
        Self::new_with_storage(
            coordinate,
            bytes,
            &mut decode_storage::UnrestrictedDecodeStorage,
        )
        .ok()
    }
    pub(super) fn new_with_storage<S: PhysicalRecoveryDecodeStorage>(
        coordinate: RecordFrameCoordinate,
        bytes: &[u8],
        storage: &mut S,
    ) -> Result<Self, PhysicalRecoveryDecodeFailure<S::Denial>> {
        if !matches!(
            coordinate.artifact(),
            RecordArtifactFile::ExtentArena { .. }
        ) || coordinate.length() as usize != bytes.len()
        {
            return Err(PhysicalRecoveryProjectionDenial::InvalidManifest.into());
        }
        Ok(Self {
            coordinate,
            bytes: decode_storage::copy_box(bytes, storage)?,
        })
    }
    pub const fn artifact(&self) -> RecordArtifactFile {
        self.coordinate.artifact()
    }
    pub const fn coordinate(&self) -> RecordFrameCoordinate {
        self.coordinate
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// A frame of `length` bytes may name `subject` at `coordinate`.
fn frame_matches(
    subject: PersistedPhysicalDataFrameSubject,
    coordinate: RecordFrameCoordinate,
    length: Option<usize>,
) -> bool {
    length == Some(coordinate.length() as usize) && subject_matches(subject, coordinate)
}

fn subject_matches(
    subject: PersistedPhysicalDataFrameSubject,
    coordinate: RecordFrameCoordinate,
) -> bool {
    match (subject, coordinate.artifact()) {
        (
            PersistedPhysicalDataFrameSubject::InlinePage(page),
            RecordArtifactFile::Segment {
                segment,
                generation: _,
            },
        ) => page.segment_id().get() == segment,
        (
            PersistedPhysicalDataFrameSubject::ExtentChunk(_),
            RecordArtifactFile::ExtentArena { arena },
        ) => arena != 0,
        _ => false,
    }
}
