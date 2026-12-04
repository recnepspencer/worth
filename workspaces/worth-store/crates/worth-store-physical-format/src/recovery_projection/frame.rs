use super::*;

impl PersistedPhysicalRecoveryFrame {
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
        if length != Some(coordinate.length() as usize) || !subject_matches(subject, coordinate) {
            return Err(PhysicalRecoveryProjectionDenial::InvalidFrame.into());
        }
        Ok(Self {
            subject,
            coordinate,
            bytes: decode_storage::copy_box_joined(parts, zeros, storage)?,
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
