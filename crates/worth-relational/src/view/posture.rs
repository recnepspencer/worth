//! One principal's authority posture on one branch: a digest of exactly
//! what decides which rows and fields it may see (S8), and nothing else.
//!
//! It names the content of every authorization row in the lanes that reach
//! the principal (its own, its groups' transitively, and those of the
//! holders of every grant one of them holds a grant delegated from), which
//! of their grant window boundaries the instant has reached, the branch's
//! protection, and, under a policy that inherits or withholds through
//! relations, the branch head's relation epoch. A home row's stamp is its
//! log position, unique and never rewound, so a lane's rows and stamps name
//! its content exactly; a relation epoch is the commit that last moved an
//! edge. Data commits never move a posture, nor does authority about other
//! principals; everything that can change what the principal sees does.
//! Every input is the root's own, so a view's posture is the posture it was
//! disclosed under, and a replay or reopen reaches the same one.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_authz::{Audience, RebacPolicy};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::ReadView;
use crate::commit::DbRoot;
use crate::constraints::{Lane, Lanes, Reach};
use crate::git::CommitNode;
use crate::rows::{BranchSharingRow, RowKey};
use crate::Error;

/// The 32-byte digest of one principal's authority posture on one branch.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AuthorityPosture([u8; 32]);

impl AuthorityPosture {
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }
}

/// Whether `policy` discloses through relation edges, so a branch's edges
/// decide disclosure as well as its home's authority rows.
pub(crate) fn relation_bound(policy: &RebacPolicy) -> bool {
    !policy.inheriting().is_empty() || !policy.conflict_rules().is_empty()
}

/// `audience`'s posture in `root`, whose branch head is `head`.
pub(crate) fn posture_of(
    root: &DbRoot,
    policy: &RebacPolicy,
    audience: Audience,
    head: &CommitNode,
) -> Result<AuthorityPosture, Error> {
    let (principal, branch) = (audience.principal(), audience.branch());
    let lanes = root.authority.of(&root.home_rows)?;
    let protection = BranchSharingRow::of(root.protection(branch)?).bits();
    let mut hash = Sha256::new()
        .chain_update(b"worth.relational.posture\0")
        .chain_update(root.home.to_bytes())
        .chain_update(principal.to_le_bytes())
        .chain_update(branch.get().to_le_bytes())
        .chain_update([protection]);
    match relation_bound(policy) {
        true => hash.update(head.relation_epoch.to_bytes()),
        false => hash.update([0; 32]),
    }
    for lane in reach(lanes, principal, branch) {
        fold_lane(&mut hash, lanes, lane, audience.at());
    }
    Ok(AuthorityPosture(hash.finalize().into()))
}

/// Every lane that can decide what `principal` sees on `branch`, in order.
fn reach(lanes: &Lanes, principal: EntityId, branch: BranchId) -> BTreeSet<Lane> {
    let mut subjects = BTreeSet::new();
    let mut queue = vec![principal];
    while let Some(subject) = queue.pop() {
        if !subjects.insert(subject) {
            continue;
        }
        for lane in [Lane::Subject(subject), Lane::SubjectOn(subject, branch)] {
            for (_, row) in lanes.lane(lane) {
                match row.reach {
                    Reach::Nothing => {}
                    Reach::Group(group) => queue.push(group),
                    Reach::Parent(grant) => queue.extend(lanes.holders_of(grant)),
                }
            }
        }
    }
    (subjects.into_iter())
        .flat_map(|subject| [Lane::Subject(subject), Lane::SubjectOn(subject, branch)])
        .collect()
}

/// Folds `lane`'s name and every row of it into `hash`: its key, its
/// stamp, and which of its window boundaries `at` has reached.
fn fold_lane(hash: &mut Sha256, lanes: &Lanes, lane: Lane, at: Timestamp) {
    let (tag, subject, branch) = match lane {
        Lane::Subject(subject) => (1u8, subject, 0),
        Lane::SubjectOn(subject, branch) => (2u8, subject, branch.get()),
    };
    hash.update([tag]);
    hash.update(subject.to_le_bytes());
    hash.update(branch.to_le_bytes());
    let reached = |bound: Option<_>| u8::from(bound.is_some_and(|bound| at >= bound));
    for (key, row) in lanes.lane(lane) {
        hash.update([1]);
        fold_key(hash, key);
        hash.update(row.stamp.epoch().get().to_le_bytes());
        hash.update(row.stamp.seq().get().to_le_bytes());
        hash.update([reached(row.window[0]), reached(row.window[1])]);
    }
    hash.update([0]);
}

fn fold_key(hash: &mut Sha256, key: &RowKey) {
    hash.update(key.cluster().to_le_bytes());
    hash.update(key.entity().to_le_bytes());
    hash.update(key.aspect().get().to_le_bytes());
    hash.update(key.item().to_le_bytes());
}

impl ReadView {
    /// The posture this view discloses under: its audience's on its branch,
    /// from the very root and instant the view reads, fenced by its head.
    pub fn posture(&self) -> Result<AuthorityPosture, Error> {
        posture_of(&self.root, self.schema.policy(), self.audience, &self.head)
    }
}
