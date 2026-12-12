//! Structural interpretation only. Application semantics belong to inspect_prefix.
use super::blob_gc::Reachability;
use crate::commit::{Advance, Move, RootDelta};
use crate::{CommitMeta, Error};
use worth_id::{BranchId, CommitId, Stamp};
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

pub enum RecordedAccount {
    Unattributed,
    Recorded(CommitMeta),
}

/// Complete canonical row key, phase and cell. A missing cell records a deletion.
// v2-guard: plain-data
pub struct AuditWrite {
    pub key: Vec<u8>,
    pub home: bool,
    pub phase: u16,
    pub after: Option<Vec<Value>>,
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
}

pub fn audit_publications(chain: &VerifiedChain) -> Result<Vec<AuditPublication>, Error> {
    let mut result = Vec::new();
    let mut records = chain.records();
    let mut covered = chain.base().blobs().clone();
    let mut lsn = chain.base().receipt().cut.through;
    for range in chain.ranges() {
        let (through, inventory) = range?;
        covered.extend(inventory);
        while lsn < through {
            let record = records
                .next()
                .ok_or(Error::Corrupt("missing audit frame"))??;
            lsn = record.lsn().get();
            let logged = Reachability::logged(record.payload())?;
            let refs = Reachability::direct(&logged.delta)?
                .retained
                .unwrap_or_default();
            if refs.iter().any(|(id, n)| covered.get(id) != Some(n)) {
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
            };
            let mut rows = match logged.delta {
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
                    rows
                }
                RootDelta::Move {
                    branch,
                    movement,
                    home,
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
                    home
                }
                RootDelta::Fork { branch, home, .. } => {
                    publication.event = AuditEvent::Fork;
                    publication.target = Some(branch);
                    home
                }
                RootDelta::Delete { branch, home } => {
                    publication.event = AuditEvent::Delete;
                    publication.target = Some(branch);
                    home
                }
                RootDelta::Home { writes, .. } => writes,
                RootDelta::Incarnation { number, .. } => {
                    publication.event = AuditEvent::Incarnation(number);
                    Vec::new()
                }
            };
            for row in rows.drain(..) {
                publication.writes.push(AuditWrite {
                    key: worth_value::encode_column(&row.key)?.into_vec(),
                    home: row.key.scope() == crate::rows::Scope::Home,
                    phase: row.phase,
                    after: row.after.map(|v| v.to_vec()),
                });
            }
            result.push(publication);
        }
    }
    Ok(result)
}
