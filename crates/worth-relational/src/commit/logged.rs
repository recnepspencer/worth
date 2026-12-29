//! The clock envelope shared by every log record.
mod packing;

use super::record::{CommitRecord, RootDelta};
use worth_value::{
    encode_column, ColumnBytes, ColumnReader, ColumnWriter, Error, TypeFingerprint,
    WorthBinaryValue,
};

use std::sync::{Arc, OnceLock};

/// Clones admitted from one seal share only the canonical payload. Parents
/// and clock are read anew at staging. A rebase or any other edit detaches
/// before handing out the mutable record.
#[derive(Clone)]
pub struct CommitPayload {
    record: Arc<CommitRecord>,
    bytes: Arc<OnceLock<Result<ColumnBytes<CommitRecord>, Error>>>,
}

impl From<CommitRecord> for CommitPayload {
    fn from(record: CommitRecord) -> Self {
        Self {
            record: Arc::new(record),
            bytes: Arc::default(),
        }
    }
}

impl std::ops::Deref for CommitPayload {
    type Target = CommitRecord;
    fn deref(&self) -> &CommitRecord {
        &self.record
    }
}

impl std::ops::DerefMut for CommitPayload {
    fn deref_mut(&mut self) -> &mut CommitRecord {
        self.bytes = Arc::default();
        Arc::make_mut(&mut self.record)
    }
}

impl std::fmt::Debug for CommitPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.record.fmt(f)
    }
}
impl PartialEq for CommitPayload {
    fn eq(&self, other: &Self) -> bool {
        self.record == other.record
    }
}
impl Eq for CommitPayload {}

impl CommitPayload {
    pub fn column(&self) -> Result<&ColumnBytes<CommitRecord>, Error> {
        self.bytes
            .get_or_init(|| encode_column(&*self.record))
            .as_ref()
            .map_err(Clone::clone)
    }
}

/// One root delta with its authority clock reading in Unix micros.
// v2-guard: plain-data
pub struct LoggedDelta {
    pub clock: i64,
    pub delta: RootDelta,
}

/// Size admission includes both the column tag and the reserved i64.
pub struct PreparedLog(Vec<u8>);

impl LoggedDelta {
    pub fn prepare(delta: RootDelta) -> Result<PreparedLog, Error> {
        let bytes = encode_column(&Self { clock: 0, delta })?;
        Ok(PreparedLog(bytes.into_vec()))
    }
}

impl PreparedLog {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn finish(mut self, clock: i64) -> Result<Vec<u8>, Error> {
        let tag = LoggedDelta::FINGERPRINT.wire_tag().to_le_bytes();
        let field = self
            .0
            .get_mut(tag.len()..tag.len() + size_of::<i64>())
            .ok_or(Error::OutOfRange {
                what: "logged clock",
            })?;
        field.copy_from_slice(&clock.to_le_bytes());
        Ok(self.0)
    }
}

impl WorthBinaryValue for LoggedDelta {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.logged_delta", 1)
            .__derived_field("clock", i64::FINGERPRINT)
            .__derived_field("delta", RootDelta::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 8 + RootDelta::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.clock)?;
        out.write(&self.delta)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            clock: input.read()?,
            delta: input.read()?,
        })
    }
}

pub(super) type CommitIdentity = (worth_id::CommitId, Vec<worth_id::CommitId>, u64);

impl CommitPayload {
    pub(super) fn identity(
        &self,
        base: &super::root::DbRoot,
    ) -> Result<CommitIdentity, crate::Error> {
        let reference = base.reference(self.branch)?;
        let clock = base.next_clock(reference, self.merge_source())?;
        let mut parents = vec![reference.head];
        parents.extend(self.merge_source());
        let encoded = self.column()?;
        let id = crate::git::commit_id(&parents, clock, encoded.as_bytes());
        Ok((id, parents, clock))
    }
    /// The id a publication row may reference without entering the hash.
    pub fn landed_id(
        &self,
        base: &super::root::DbRoot,
    ) -> Result<worth_id::CommitId, crate::Error> {
        Ok(self.identity(base)?.0)
    }
}
