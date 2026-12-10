//! One principal's authority posture on one branch: a digest of exactly
//! what decides which rows and fields it may see (S8), and nothing else.
//!
//! It names the purpose the principal reads for, the content of every
//! authorization row in the lanes that reach the principal (its own, its
//! groups' transitively, and those of the holders of every grant one of them
//! holds a grant delegated from), which
//! of their grant window boundaries the instant has reached, the branch's
//! protection, and, under a policy that inherits or withholds through
//! relations, the branch head's relation epoch. A home row's stamp is its
//! log position, unique and never rewound, so a lane's rows and stamps name
//! its content exactly; a relation epoch is the commit that last added,
//! removed or changed an edge, or moved an existing entity's placement.
//! Authority about other principals never moves a posture, nor does a
//! commit that only creates, rewrites or deletes entities without touching
//! an edge; everything that can change what the principal sees does.
//! Every input is the root's own, so a view's posture is the posture it was
//! disclosed under, and a replay or reopen reaches the same one.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};
use worth_authz::{Audience, RebacPolicy};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::ReadView;
use crate::commit::DbRoot;
use crate::constraints::{Lane, Lanes, Reach};
use crate::git::CommitNode;
use crate::kernel::{reach_step, window, Window};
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

/// Whether `policy` discloses through relation edges (inheritance,
/// conflict-of-interest or path rules), so a branch's edges, and the fields
/// path rules compare, decide disclosure as well as its home's authority
/// rows.
pub(crate) fn relation_bound(policy: &RebacPolicy) -> bool {
    !policy.deciding_relations().is_empty()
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
        .chain_update(protection.to_le_bytes());
    match audience.purpose() {
        Some(purpose) => hash.update([&[1u8][..], &purpose.get().to_le_bytes()].concat()),
        None => hash.update([0u8]),
    }
    match relation_bound(policy) {
        true => hash.update(head.relation_epoch.to_bytes()),
        false => hash.update([0; 32]),
    }
    for lane in reach(lanes, principal, branch) {
        fold_lane(&mut hash, lanes, lane, audience.at());
    }
    Ok(AuthorityPosture(hash.finalize().into()))
}

/// The first instant after `audience`'s that one of the grant windows
/// deciding its posture on its branch opens or lapses: when, with no commit
/// at all, [`posture_of`] next answers differently. `None` when no window
/// that decides it has a boundary still ahead.
pub(crate) fn next_boundary(root: &DbRoot, audience: Audience) -> Result<Option<Timestamp>, Error> {
    let lanes = root.authority.of(&root.home_rows)?;
    let at = audience.at();
    Ok(reach(lanes, audience.principal(), audience.branch())
        .into_iter()
        .flat_map(|lane| lanes.lane(lane))
        .flat_map(|(_, row)| row.window)
        .flatten()
        .filter(|bound| *bound > at)
        .min())
}

/// Every lane that can decide what `principal` sees on `branch`, in order:
/// those of every subject the principal reaches, by the verified fixed
/// point of [`reach_step`] over the edges out of each subject's rows (a
/// membership to its group, a delegated grant to its parent's holders).
fn reach(lanes: &Lanes, principal: EntityId, branch: BranchId) -> BTreeSet<Lane> {
    let mut subjects = vec![principal];
    let mut index = BTreeMap::from([(principal, 0)]);
    let (mut reached, mut edges, mut expanded) = (vec![true], Vec::new(), 0);
    loop {
        while let Some(&subject) = subjects.get(expanded) {
            for lane in [Lane::Subject(subject), Lane::SubjectOn(subject, branch)] {
                for (_, row) in lanes.lane(lane) {
                    let targets: Vec<EntityId> = match row.reach {
                        Reach::Nothing => Vec::new(),
                        Reach::Group(group) => vec![group],
                        Reach::Parent(grant) => lanes.holders_of(grant).collect(),
                    };
                    for target in targets {
                        let to = *index.entry(target).or_insert_with(|| {
                            subjects.push(target);
                            reached.push(false);
                            subjects.len() - 1
                        });
                        edges.push((expanded, to));
                    }
                }
            }
            expanded += 1;
        }
        let (next, grew) = reach_step(&reached, &edges);
        reached = next;
        if !grew {
            break;
        }
    }
    (subjects.into_iter().zip(reached))
        .filter_map(|(subject, reached)| reached.then_some(subject))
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
    let micros = |bound: Option<Timestamp>| bound.map(Timestamp::unix_micros);
    for (key, row) in lanes.lane(lane) {
        hash.update([1]);
        fold_key(hash, key);
        hash.update(row.stamp.epoch().get().to_le_bytes());
        hash.update(row.stamp.seq().get().to_le_bytes());
        let [valid_from, expires_at] = row.window;
        let Window { started, lapsed } =
            window(at.unix_micros(), micros(valid_from), micros(expires_at));
        hash.update([u8::from(started), u8::from(lapsed)]);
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
