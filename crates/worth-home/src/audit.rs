//! Structural interpretation only. Application semantics belong to inspect_prefix.
use super::blob_gc::Reachability;
use crate::{BreakGlassAudit, ProbeResumption};
use worth_id::{BranchId, CommitId, EntityId, Stamp};
use worth_relational::{Advance, Move, RefOp, RootDelta};
use worth_relational::{CommitMeta, EffectIntent, EffectPayload, Error, AUDIT_DESTINATION};
use worth_store::VerifiedChain;
use worth_value::{InlineBytes, Value};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditEvent {
    Commit,
    Merge,
    Adopt,
    FastForward,
    Undo,
    Redo,
    Share,
    GestureLink(Option<BranchId>),
    Fork,
    Delete,
    Home,
    Incarnation(u64),
}

/// Who answers for a publication, as it was recorded.
pub enum RecordedAccount {
    /// Nothing recorded names a principal.
    Unattributed,
    /// The commit's own account.
    Recorded(CommitMeta),
    /// This principal broke glass. The elevation belongs to no session, so
    /// its commit has no account of its own; what was granted, for how long
    /// and why is the publication's [`AuditEffect::Elevated`].
    Elevated(EntityId),
}

/// Complete canonical row key, phase and cell. A field stored outside its
/// row is the reference to its bytes. A missing cell records a deletion.
// v2-guard: plain-data
pub struct AuditWrite {
    pub key: Vec<u8>,
    pub home: bool,
    pub phase: u16,
    pub after: Option<Vec<Value>>,
}

/// The fields of `cell` as an auditor reads them, without its blobs.
fn audited(cell: &worth_relational::StoredCell) -> Vec<Value> {
    let stored = |at| match cell.field(at) {
        Some(value) => Some(value.clone()),
        None => Some(Value::blob(*cell.slot(at)?.held_blob()?)),
    };
    (0..cell.len()).filter_map(stored).collect()
}

/// One effect intent as an auditor reads it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuditEffect {
    /// A principal broke glass.
    Elevated(BreakGlassAudit),
    /// An operator resumed an exhausted probe.
    ProbeResumed(ProbeResumption),
    /// An action asked the home to send this to a provider.
    Outbound(EffectIntent),
}

/// The operation each operator audit is logged under. Disjoint, so one
/// decoder reads every audit and none can be taken for another.
const ELEVATED: u64 = 1;
const PROBE_RESUMED: u64 = 2;

impl AuditEffect {
    /// Reads `intent`. An operator audit this build cannot read is
    /// corruption, never an ordinary or absent effect.
    pub fn of(intent: &EffectIntent) -> Result<Self, Error> {
        if intent.destination != AUDIT_DESTINATION {
            return Ok(Self::Outbound(intent.clone()));
        }
        let EffectPayload::Inline(bytes) = &intent.payload else {
            return Err(Error::Corrupt("operator audit payload"));
        };
        match intent.operation {
            ELEVATED => Ok(Self::Elevated(BreakGlassAudit::decode(bytes.as_bytes())?)),
            PROBE_RESUMED => Ok(Self::ProbeResumed(ProbeResumption::decode(
                bytes.as_bytes(),
            )?)),
            _ => Err(Error::Corrupt("unknown operator audit")),
        }
    }

    /// The intent the ledger logs for this effect: an operator audit framed
    /// under its own operation, an outbound effect as it was asked. The
    /// inverse of [`Self::of`].
    pub fn intent(self) -> Result<EffectIntent, Error> {
        let (operation, bytes) = match self {
            Self::Elevated(audit) => (ELEVATED, audit.encode()?),
            Self::ProbeResumed(resumption) => (PROBE_RESUMED, resumption.encode()?),
            Self::Outbound(intent) => return Ok(intent),
        };
        Ok(EffectIntent {
            destination: AUDIT_DESTINATION,
            operation,
            payload: EffectPayload::Inline(InlineBytes::try_new(bytes)?),
            max_sends: None,
        })
    }
}

impl BreakGlassAudit {
    /// This elevation as the ledger logs it.
    pub(crate) fn intent(self) -> Result<EffectIntent, Error> {
        AuditEffect::Elevated(self).intent()
    }
}

// v2-guard: plain-data
pub struct AuditPublication {
    pub stamp: Stamp,
    pub clock: i64,
    /// The leading event, or Home for a publication with only rows.
    pub event: AuditEvent,
    /// Every ref edit in WAL order, including the leading event.
    pub refs: Vec<(BranchId, AuditEvent)>,
    pub target: Option<BranchId>,
    pub source_head: Option<CommitId>,
    pub account: RecordedAccount,
    pub writes: Vec<AuditWrite>,
    /// What the publication asked to send and the operator audits it
    /// recorded, in logged order.
    pub effects: Vec<AuditEffect>,
}

pub fn audit_publications(chain: &VerifiedChain) -> Result<Vec<AuditPublication>, Error> {
    let mut result = Vec::new();
    for (records, inventory) in chain.ranges() {
        for record in records {
            let logged = Reachability::logged(record.payload())?;
            let refs = Reachability::direct(&logged.delta)?
                .retained
                .unwrap_or_default();
            if refs.iter().any(|(id, n)| inventory.get(id) != Some(n)) {
                return Err(Error::Corrupt("missing audit blob"));
            }
            let mut publication = AuditPublication {
                stamp: record.stamp(),
                clock: logged.clock,
                event: AuditEvent::Home,
                refs: Vec::new(),
                target: None,
                source_head: None,
                account: RecordedAccount::Unattributed,
                writes: Vec::new(),
                effects: Vec::new(),
            };
            if let RootDelta::Incarnation { number, .. } = &logged.delta {
                publication.event = AuditEvent::Incarnation(*number);
            }
            for op in logged.delta.ops() {
                let edit = match op {
                    RefOp::PublishCommit(commit) => {
                        publication.source_head = commit.merge_source();
                        if let Some(meta) = commit.meta.account() {
                            publication.account = RecordedAccount::Recorded(meta.clone());
                        }
                        (
                            commit.branch,
                            match commit.advance {
                                Advance::UserCommit => AuditEvent::Commit,
                                Advance::Merge => AuditEvent::Merge,
                                Advance::GestureAdopt => AuditEvent::Adopt,
                            },
                        )
                    }
                    RefOp::MoveRef { branch, movement } => (
                        *branch,
                        match movement {
                            Move::FastForward { to, .. } => {
                                publication.source_head = Some(*to);
                                AuditEvent::FastForward
                            }
                            Move::Undo { .. } => AuditEvent::Undo,
                            Move::Redo { .. } => AuditEvent::Redo,
                        },
                    ),
                    RefOp::OpenRef { branch, .. } => (*branch, AuditEvent::Fork),
                    RefOp::CloseRef { branch } => (*branch, AuditEvent::Delete),
                    RefOp::UpdateGestureLink { branch, gesture } => {
                        (*branch, AuditEvent::GestureLink(*gesture))
                    }
                    RefOp::SetSharing { branch, .. } => (*branch, AuditEvent::Share),
                };
                publication.refs.push(edit);
            }
            if let Some((branch, event)) = publication.refs.first() {
                publication.target = Some(*branch);
                publication.event = *event;
            }
            for row in logged.delta.writes() {
                publication.writes.push(AuditWrite {
                    key: worth_value::encode_column(&row.key)?.into_vec(),
                    home: row.key.scope() == worth_relational::Scope::Home,
                    phase: row.phase,
                    after: row.after.as_ref().map(audited),
                });
            }
            for intent in logged.delta.effects() {
                let effect = AuditEffect::of(intent)?;
                if let (RecordedAccount::Unattributed, AuditEffect::Elevated(audit)) =
                    (&publication.account, &effect)
                {
                    publication.account = RecordedAccount::Elevated(audit.principal);
                }
                publication.effects.push(effect);
            }
            result.push(publication);
        }
    }
    Ok(result)
}
