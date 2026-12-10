//! Who made a commit, when, and why: the front door's account of a commit,
//! recorded in the commit itself (its WAL record, its id and its page), so
//! it lands, syncs, replays and rewinds with the commit and never
//! collides with another commit's account. It is optional: a commit the
//! spine makes on its own (a reconcile, a schedule firing, a gesture's
//! inner commits) need carry none.

use worth_id::EntityId;
use worth_value::{
    ColumnReader, ColumnWriter, Error, Timestamp, TypeFingerprint, WorthBinaryValue,
};

/// The longest summary a commit carries, in bytes.
pub const MAX_COMMIT_SUMMARY: usize = 4096;

/// The front door's account of one commit.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitMeta {
    /// The principal the commit was made for.
    pub actor: EntityId,
    /// The home's clock when the commit was made.
    pub at: Timestamp,
    pub summary: String,
}

impl WorthBinaryValue for CommitMeta {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.commit_meta", 1)
        .field("actor", EntityId::FINGERPRINT)
        .field("at", Timestamp::FINGERPRINT)
        .field("summary", String::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.actor)?;
        out.write(&self.at)?;
        out.write(&self.summary)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let meta = Self {
            actor: input.read()?,
            at: input.read()?,
            summary: input.read()?,
        };
        match meta.summary.len() <= MAX_COMMIT_SUMMARY {
            true => Ok(meta),
            false => Err(Error::OutOfRange {
                what: "commit summary",
            }),
        }
    }
}
