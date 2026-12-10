//! Who made a commit, when, and why: the front door's account of a commit,
//! recorded in the commit itself (its WAL record, its id and its page), so
//! it lands, syncs, replays and rewinds with the commit and never
//! collides with another commit's account. A commit bound to a principal
//! always carries one — the spine writes it when the caller did not — and
//! only a trusted commit the spine makes on its own may carry none.
//!
//! What governance decided is the spine's to record, never the caller's:
//! the commit a pick or revert replayed, the approvers who counted for a
//! merge and every gate a principal bypassed are written as the commit
//! seals, replacing whatever the caller put there.

use worth_authz::GateId;
use worth_id::{CommitId, EntityId};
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
    /// The commit this one replays (a cherry-pick or a revert), whose own
    /// authors count among this commit's authors.
    pub replayed_from: Option<CommitId>,
    /// Every recorded approver whose approval counted for the merge.
    pub approvers: Vec<EntityId>,
    /// Every gate the actor's bypass ability let this commit past.
    pub bypassed: Vec<GateId>,
}

impl CommitMeta {
    /// `actor`'s account of a commit at `at`; the governance fields are
    /// the spine's to fill.
    pub fn new(actor: EntityId, at: Timestamp, summary: impl Into<String>) -> Self {
        Self {
            actor,
            at,
            summary: summary.into(),
            replayed_from: None,
            approvers: Vec::new(),
            bypassed: Vec::new(),
        }
    }
}

impl WorthBinaryValue for CommitMeta {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.commit_meta", 2)
        .field("actor", EntityId::FINGERPRINT)
        .field("at", Timestamp::FINGERPRINT)
        .field("summary", String::FINGERPRINT)
        .field("replayed_from", Option::<[u8; 32]>::FINGERPRINT)
        .field("approvers", Vec::<EntityId>::FINGERPRINT)
        .field("bypassed", Vec::<u32>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.actor)?;
        out.write(&self.at)?;
        out.write(&self.summary)?;
        out.write(&self.replayed_from.map(CommitId::to_bytes))?;
        out.write(&self.approvers)?;
        out.write(
            &self
                .bypassed
                .iter()
                .map(|gate| gate.get())
                .collect::<Vec<u32>>(),
        )
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let meta = Self {
            actor: input.read()?,
            at: input.read()?,
            summary: input.read()?,
            replayed_from: input.read::<Option<[u8; 32]>>()?.map(CommitId::from_bytes),
            approvers: input.read()?,
            bypassed: (input.read::<Vec<u32>>()?.into_iter())
                .map(GateId::new)
                .collect(),
        };
        match meta.summary.len() <= MAX_COMMIT_SUMMARY {
            true => Ok(meta),
            false => Err(Error::OutOfRange {
                what: "commit summary",
            }),
        }
    }
}
