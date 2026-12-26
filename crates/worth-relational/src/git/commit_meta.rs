//! Who made a commit, when, and why: the front door's account of a commit, recorded in the
//! commit itself (its WAL record, its id and its page), so it lands, syncs, replays and rewinds
//! with the commit and never collides with another commit's account. A commit bound to a
//! principal always carries one — the spine writes it when the caller did not — and only a
//! trusted commit the spine makes on its own may carry none.
//!
//! What governance decided is the spine's to record, never the caller's: the commit a pick or
//! revert replayed, the approvers who counted for a merge and every gate a principal bypassed
//! are written as the commit seals, replacing whatever the caller put there.

use super::counter::Contribution;
use worth_authz::GateId;
use worth_id::{CommitId, EntityId, SchemaAspectId};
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
    pub signed: Option<worth_authz::SignedAction>,
}

impl CommitMeta {
    /// `actor`'s account of a commit at `at`; the governance fields are the spine's to fill.
    pub fn new(actor: EntityId, at: Timestamp, summary: impl Into<String>) -> Self {
        Self {
            actor,
            at,
            summary: summary.into(),
            replayed_from: None,
            approvers: Vec::new(),
            bypassed: Vec::new(),
            signed: None,
        }
    }
}

impl WorthBinaryValue for CommitMeta {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.commit_meta", 3)
            .__derived_field("signed", Option::<worth_authz::SignedAction>::FINGERPRINT)
            .__derived_field("actor", EntityId::FINGERPRINT)
            .__derived_field("at", Timestamp::FINGERPRINT)
            .__derived_field("summary", String::FINGERPRINT)
            .__derived_field("replayed_from", Option::<[u8; 32]>::FINGERPRINT)
            .__derived_field("approvers", Vec::<EntityId>::FINGERPRINT)
            .__derived_field("bypassed", Vec::<u32>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.signed)?;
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
            signed: input.read()?,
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

/// Counter contributions persist independently of the optional principal
/// account, including on trusted picks and reverts.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Attribution {
    account: Option<CommitMeta>,
    pub(super) counters: Vec<Contribution>,
}

impl Attribution {
    pub fn account(&self) -> Option<&CommitMeta> {
        self.account.as_ref()
    }
    pub(crate) fn new(account: Option<CommitMeta>, counters: Vec<Contribution>) -> Self {
        Self { account, counters }
    }
}

impl WorthBinaryValue for Attribution {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.attribution", 2)
            .__derived_field("account", Option::<CommitMeta>::FINGERPRINT)
            .__derived_field("counters", Vec::<Contribution>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 5;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.account)?;
        out.write(&self.counters)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            account: input.read()?,
            counters: input.read()?,
        })
    }
}

impl WorthBinaryValue for Contribution {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.counter_contribution", 1)
            .__derived_field("entity", EntityId::FINGERPRINT)
            .__derived_field("aspect", u32::FINGERPRINT)
            .__derived_field("origin", Option::<[u8; 32]>::FINGERPRINT)
            .__derived_field("weight", <[u8; 16]>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = EntityId::WIRE_BYTES + 4 + 1 + 16;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.field.0)?;
        out.write(&self.field.1.get())?;
        out.write(&self.origin.map(CommitId::to_bytes))?;
        out.write(&self.weight.to_le_bytes())
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            field: (input.read()?, SchemaAspectId::new(input.read()?)),
            origin: input.read::<Option<[u8; 32]>>()?.map(CommitId::from_bytes),
            weight: i128::from_le_bytes(input.read()?),
        })
    }
}
