//! The clock envelope shared by every log record.
use super::record::{CommitRecord, RootDelta};
use worth_value::{
    encode_column, ColumnBytes, ColumnReader, ColumnWriter, Error, TypeFingerprint,
    WorthBinaryValue,
};

/// Pre-encoded canonical bytes of a [`CommitRecord`], shared between
/// `commit_id` hashing and `LoggedDelta` framing to avoid double encoding.
pub struct PreparedCommitBytes(ColumnBytes<CommitRecord>);

impl PreparedCommitBytes {
    pub(crate) fn encode(commit: &CommitRecord) -> Result<Self, Error> {
        encode_column(commit).map(Self)
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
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

struct EncodedRootDelta<'a> {
    delta: &'a RootDelta,
    commit: Option<&'a ColumnBytes<CommitRecord>>,
}

impl WorthBinaryValue for EncodedRootDelta<'_> {
    const FINGERPRINT: TypeFingerprint = RootDelta::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = RootDelta::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        self.delta.encode_with_commit(out, self.commit)
    }

    fn decode(_: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Err(Error::UnsupportedVersion { version: 0 })
    }
}

struct EncodedLoggedDelta<'a> {
    clock: i64,
    delta: EncodedRootDelta<'a>,
}

impl WorthBinaryValue for EncodedLoggedDelta<'_> {
    const FINGERPRINT: TypeFingerprint = LoggedDelta::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = LoggedDelta::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.clock)?;
        out.write(&self.delta)
    }

    fn decode(_: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Err(Error::UnsupportedVersion { version: 0 })
    }
}

impl LoggedDelta {
    pub fn prepare(delta: RootDelta) -> Result<PreparedLog, Error> {
        Self::prepare_with_commit(delta, None)
    }

    /// Encodes `delta` into a WAL record, splicing `commit` directly into its
    /// leading `PublishCommit` op when already encoded during staging.
    pub fn prepare_with_commit(
        delta: RootDelta,
        commit: Option<&PreparedCommitBytes>,
    ) -> Result<PreparedLog, Error> {
        let bytes = encode_column(&EncodedLoggedDelta {
            clock: 0,
            delta: EncodedRootDelta {
                delta: &delta,
                commit: commit.map(|pre| &pre.0),
            },
        })?;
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

pub(super) type CommitIdentity = (
    worth_id::CommitId,
    Vec<worth_id::CommitId>,
    u64,
    PreparedCommitBytes,
);

impl CommitRecord {
    pub(super) fn identity(
        &self,
        base: &super::root::DbRoot,
    ) -> Result<CommitIdentity, crate::Error> {
        let reference = base.reference(self.branch)?;
        let clock = base.next_clock(reference, self.merge_source())?;
        let mut parents = vec![reference.head];
        parents.extend(self.merge_source());
        let encoded = PreparedCommitBytes::encode(self)?;
        let id = crate::git::commit_id(&parents, clock, encoded.as_bytes());
        Ok((id, parents, clock, encoded))
    }

    /// The id a publication row may reference without entering the hash.
    pub fn landed_id(
        &self,
        base: &super::root::DbRoot,
    ) -> Result<worth_id::CommitId, crate::Error> {
        Ok(self.identity(base)?.0)
    }
}
