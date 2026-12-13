//! Structural interpretation only. Application semantics belong to inspect_prefix.
use super::blob_gc::Reachability;
use crate::{BreakGlassAudit, ProbeResumption};
use worth_id::{BranchId, CommitId, EntityId, Stamp};
use worth_relational::{Advance, Move, RootDelta};
use worth_relational::{CommitMeta, EffectIntent, Error, AUDIT_DESTINATION};
use worth_store::VerifiedChain;
use worth_value::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditEvent {
    Commit,
    Merge,
    Adopt,
    FastForward,
    Undo,
    Redo,
    Share,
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

/// Complete canonical row key, phase and cell. A missing cell records a deletion.
// v2-guard: plain-data
pub struct AuditWrite {
    pub key: Vec<u8>,
    pub home: bool,
    pub phase: u16,
    pub after: Option<Vec<Value>>,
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

impl AuditEffect {
    /// Reads `intent`. An operator audit this build cannot read is
    /// corruption, never an ordinary or absent effect.
    fn of(intent: EffectIntent) -> Result<Self, Error> {
        if intent.destination != AUDIT_DESTINATION {
            return Ok(Self::Outbound(intent));
        }
        if let Some(resumption) = ProbeResumption::read(&intent)? {
            return Ok(Self::ProbeResumed(resumption));
        }
        BreakGlassAudit::read(&intent)?
            .map(Self::Elevated)
            .ok_or(Error::Corrupt("unknown operator audit"))
    }
}

// v2-guard: plain-data
pub struct AuditPublication {
    pub stamp: Stamp,
    pub clock: i64,
    pub event: AuditEvent,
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
                target: None,
                source_head: None,
                account: RecordedAccount::Unattributed,
                writes: Vec::new(),
                effects: Vec::new(),
            };
            let (mut rows, effects) = match logged.delta {
                RootDelta::Commit(commit, _) => {
                    publication.target = Some(commit.branch);
                    publication.source_head = commit.merge_source();
                    publication.event = match commit.advance {
                        Advance::UserCommit => AuditEvent::Commit,
                        Advance::Merge => AuditEvent::Merge,
                        Advance::GestureAdopt => AuditEvent::Adopt,
                    };
                    if let Some(meta) = commit.meta.account() {
                        publication.account = RecordedAccount::Recorded(meta.clone());
                    }
                    let mut rows = commit.writes;
                    rows.extend(commit.home);
                    (rows, commit.effects)
                }
                RootDelta::Move {
                    branch,
                    movement,
                    home,
                    effects,
                    ..
                } => {
                    publication.target = Some(branch);
                    publication.event = match movement {
                        Move::FastForward { to, .. } => {
                            publication.source_head = Some(to);
                            AuditEvent::FastForward
                        }
                        Move::Share(_) => AuditEvent::Share,
                        Move::Undo { .. } => AuditEvent::Undo,
                        Move::Redo { .. } => AuditEvent::Redo,
                    };
                    (home, effects)
                }
                RootDelta::Fork { branch, home, .. } => {
                    publication.event = AuditEvent::Fork;
                    publication.target = Some(branch);
                    (home, Vec::new())
                }
                RootDelta::Delete { branch, home } => {
                    publication.event = AuditEvent::Delete;
                    publication.target = Some(branch);
                    (home, Vec::new())
                }
                RootDelta::Home {
                    writes, effects, ..
                } => (writes, effects),
                RootDelta::Incarnation { number, .. } => {
                    publication.event = AuditEvent::Incarnation(number);
                    (Vec::new(), Vec::new())
                }
            };
            for row in rows.drain(..) {
                publication.writes.push(AuditWrite {
                    key: worth_value::encode_column(&row.key)?.into_vec(),
                    home: row.key.scope() == worth_relational::Scope::Home,
                    phase: row.phase,
                    after: row.after.map(|v| v.to_vec()),
                });
            }
            for intent in effects {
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
