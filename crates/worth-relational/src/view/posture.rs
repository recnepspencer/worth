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
//! its content exactly. A relation epoch names the last commit to change
//! a policy edge, a path predicate's aspect or an existing placement.
//! An edge the policy never reads leaves the posture unchanged.
//! Every input is the root's own, so a view's posture is the posture it was
//! disclosed under, and a replay or reopen reaches the same one.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Audience, RebacPolicy};
use worth_id::{BranchId, Derivation, Domain, EntityId};
use worth_value::Timestamp;

use super::ReadView;
use crate::commit::DbRoot;
use crate::constraints::{grant_key, GrantReach, Lane, Lanes};
use crate::git::CommitNode;
use crate::kernel::{reach_step, window, Window};
use crate::rows::{BranchSharingRow, GrantRow, RowKey, RowSpace};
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
pub fn relation_bound(policy: &RebacPolicy) -> bool {
    !policy.deciding_relations().is_empty()
}

/// What decides how one principal sees a row two branches hold alike,
/// with the branches themselves left unnamed: its home, purpose, the
/// branch's protection and every authorization row reaching it there
/// (a grant on the branch itself included), as of the instant. Two views
/// with one basis disclose every row they hold alike, placed alike, the
/// same way, so a diff between them tells everything that differs; a
/// policy that also discloses through relation edges has no such basis.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DisclosureBasis([u8; 32]);

/// `audience`'s posture in `root`, whose branch head is `head`.
pub fn posture_of(
    root: &DbRoot,
    policy: &RebacPolicy,
    audience: Audience,
    head: &CommitNode,
) -> Result<AuthorityPosture, Error> {
    posture_lanes(root, policy, audience, head).map(|(posture, _)| posture)
}

/// The digest and exactly the lanes it folded, including empty lanes where
/// inserting the first row would change this posture.
pub fn posture_lanes(
    root: &DbRoot,
    policy: &RebacPolicy,
    audience: Audience,
    head: &CommitNode,
) -> Result<(AuthorityPosture, Reached), Error> {
    let epoch = relation_bound(policy).then(|| head.relation_epoch.to_bytes());
    let hash = Derivation::new(Domain::Posture);
    authority(hash, root, audience, (true, epoch))
        .map(|(digest, lanes)| (AuthorityPosture(digest), lanes))
}

/// `audience`'s disclosure basis in `root`; `None` under `policy` when it
/// discloses through relation edges.
fn basis_of(
    root: &DbRoot,
    policy: &RebacPolicy,
    audience: Audience,
) -> Result<Option<DisclosureBasis>, Error> {
    if relation_bound(policy) {
        return Ok(None);
    }
    let hash = Derivation::new(Domain::Disclosure);
    authority(hash, root, audience, (false, None)).map(|(basis, _)| Some(DisclosureBasis(basis)))
}

/// The audience's home-tier authority digest (excluding the branch relation
/// epoch): equal between two views when every home-tier grant, membership,
/// delegation, window state and branch protection deciding rows is identical.
pub(super) fn home_authority_digest(
    root: &DbRoot,
    audience: Audience,
    same_branch: bool,
) -> Result<[u8; 32], Error> {
    let hash = Derivation::new(if same_branch {
        Domain::Posture
    } else {
        Domain::Disclosure
    });
    authority(hash, root, audience, (same_branch, None)).map(|(digest, _)| digest)
}

/// Folds into `hash` the authority `audience` reads under, naming its
/// branch when `named` and the relation `epoch` when there is one.
fn authority(
    hash: Derivation,
    root: &DbRoot,
    audience: Audience,
    (named, epoch): (bool, Option<[u8; 32]>),
) -> Result<([u8; 32], Reached), Error> {
    let (principal, branch) = (audience.principal(), audience.branch());
    let lanes = root.authority.of(&root.home_rows)?;
    let protection = BranchSharingRow::of(root.protection(branch)?).bits();
    let mut hash = hash
        .fixed(&root.home.to_bytes())
        .fixed(&principal.to_le_bytes());
    if named {
        let (source, captured) = root.home_rows.grant_origin(branch)?;
        hash = hash
            .fixed(&branch.get().to_le_bytes())
            .fixed(&source.get().to_le_bytes())
            .fixed(&captured.epoch().get().to_le_bytes())
            .fixed(&captured.seq().get().to_le_bytes());
    }
    hash = hash.fixed(&protection.to_le_bytes());
    hash = match audience.purpose() {
        Some(purpose) => hash.fixed(&[1]).fixed(&purpose.get().to_le_bytes()),
        None => hash.fixed(&[0]),
    };
    hash = hash.fixed(&epoch.unwrap_or([0; 32]));
    let fold = if named {
        Fold::Posture
    } else {
        Fold::Basis(branch)
    };
    let reached = reach(lanes, &root.home_rows, principal, branch)?;
    for &lane in &reached.lanes {
        hash = fold_lane(
            hash,
            lanes.for_lane(&reached.local, lane),
            (lane, fold),
            audience.at(),
        );
    }
    Ok((hash.finish(), reached))
}

/// The first instant after `audience`'s that one of the grant windows
/// deciding its posture on its branch opens or lapses: when, with no commit
/// at all, [`posture_of`] next answers differently. `None` when no window
/// that decides it has a boundary still ahead.
pub fn next_boundary(root: &DbRoot, audience: Audience) -> Result<Option<Timestamp>, Error> {
    let lanes = root.authority.of(&root.home_rows)?;
    let reached = reach(
        lanes,
        &root.home_rows,
        audience.principal(),
        audience.branch(),
    )?;
    Ok(upcoming(lanes, &reached, audience.at()))
}

/// The first future boundary in the same lanes that decided a posture.
pub fn upcoming(lanes: &Lanes, reached: &Reached, at: Timestamp) -> Option<Timestamp> {
    reached.boundaries(lanes, at).min()
}

// v2-guard: plain-data
pub struct Reached {
    pub lanes: BTreeSet<Lane>,
    pub local: Lanes,
}

impl Reached {
    /// Both shared facts and the effective branch overlay can end entry.
    pub fn boundaries<'a>(
        &'a self,
        lanes: &'a Lanes,
        at: Timestamp,
    ) -> impl Iterator<Item = Timestamp> + 'a {
        (lanes.has_windows() || self.local.has_windows())
            .then_some(&self.lanes)
            .into_iter()
            .flatten()
            .flat_map(|&lane| lanes.for_lane(&self.local, lane).lane(lane))
            .flat_map(|(_, row)| row.window)
            .flatten()
            .filter(move |bound| *bound > at)
    }
}

/// Every lane that can decide what `principal` sees on `branch`, in order:
/// those of every subject the principal reaches, by the verified fixed
/// point of [`reach_step`] over the edges out of each subject's rows (a
/// membership to its group, a delegated grant to its parent's holders).
fn reach(
    lanes: &Lanes,
    home: &RowSpace,
    principal: EntityId,
    branch: BranchId,
) -> Result<Reached, Error> {
    let mut local = Lanes::default();
    let mut subjects = vec![principal];
    let mut index = BTreeMap::from([(principal, 0)]);
    let (mut reached, mut edges, mut expanded) = (vec![true], Vec::new(), 0);
    loop {
        while let Some(&subject) = subjects.get(expanded) {
            local.load_subject(home, branch, subject)?;
            for lane in [Lane::Subject(subject), Lane::SubjectOn(subject, branch)] {
                for (_, row) in lanes.for_lane(&local, lane).lane(lane) {
                    let targets: Vec<EntityId> = match row.reach {
                        GrantReach::Nothing => Vec::new(),
                        GrantReach::Group(group) => vec![group],
                        GrantReach::Parent(grant) => match lane {
                            Lane::Subject(_) => lanes.holders_of(grant).collect(),
                            Lane::SubjectOn(_, on) => {
                                let key = grant_key(worth_authz::GrantTarget::Branch(on), grant);
                                let mut parent = home.get(&key)?;
                                // Retain the source holder as a dependency while the
                                // local link is missing. Only the target grants rights.
                                if parent.is_none() {
                                    let (origin, _) = home.grant_origin(on)?;
                                    parent = home.get(&grant_key(
                                        worth_authz::GrantTarget::Branch(origin),
                                        grant,
                                    ))?;
                                }
                                parent
                                    .map(|a| GrantRow::decode(a.cell()).map(|g| g.subject))
                                    .transpose()?
                                    .into_iter()
                                    .collect()
                            }
                        },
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
    let lanes = (subjects.into_iter().zip(reached))
        .filter_map(|(subject, reached)| reached.then_some(subject))
        .flat_map(|subject| [Lane::Subject(subject), Lane::SubjectOn(subject, branch)])
        .collect();
    Ok(Reached { lanes, local })
}

/// How a lane is folded: for a posture, naming the branch it is read on;
/// for a disclosure basis on `.0`, leaving it unnamed.
#[derive(Clone, Copy)]
enum Fold {
    Posture,
    Basis(BranchId),
}

/// Folds `lane`'s name and every row of it into `hash`: its key, its
/// stamp, and which of its window boundaries `at` has reached. For a
/// basis the lane's branch goes unnamed, an allow on the branch itself is
/// left out (it opens the branch and decides none of its rows), and each
/// row tells whether it applies on the branch read, so an elevation on
/// one branch never reads as one on another.
fn fold_lane(
    hash: Derivation,
    lanes: &Lanes,
    (lane, fold): (Lane, Fold),
    at: Timestamp,
) -> Derivation {
    let (tag, subject, branch) = match (lane, fold) {
        (Lane::Subject(subject), _) => (1u8, subject, 0),
        (Lane::SubjectOn(subject, branch), Fold::Posture) => (2u8, subject, branch.get()),
        (Lane::SubjectOn(subject, _), Fold::Basis(_)) => (2u8, subject, 0),
    };
    let mut hash = hash
        .fixed(&[tag])
        .fixed(&subject.to_le_bytes())
        .fixed(&branch.to_le_bytes());
    let micros = |bound: Option<Timestamp>| bound.map(Timestamp::unix_micros);
    for (key, row) in lanes.lane(lane) {
        if matches!(fold, Fold::Basis(_)) && row.opens_branch {
            continue;
        }
        hash = fold_key(hash.fixed(&[1]), &key)
            .fixed(&row.stamp.epoch().get().to_le_bytes())
            .fixed(&row.stamp.seq().get().to_le_bytes());
        let [valid_from, expires_at] = row.window;
        let Window { started, lapsed } =
            window(at.unix_micros(), micros(valid_from), micros(expires_at));
        hash = hash.fixed(&[u8::from(started), u8::from(lapsed)]);
        if let Fold::Basis(read) = fold {
            let applies = row.elevated_on.is_none_or(|on| on == read.get());
            hash = hash.fixed(&[u8::from(applies)]);
        }
    }
    hash.fixed(&[0])
}

fn fold_key(hash: Derivation, key: &RowKey) -> Derivation {
    hash.fixed(&key.cluster().to_le_bytes())
        .fixed(&key.entity().to_le_bytes())
        .fixed(&key.aspect().get().to_le_bytes())
        .fixed(&key.item().to_le_bytes())
}

impl ReadView {
    /// The posture this view discloses under: its audience's on its branch,
    /// from the very root and instant the view reads, fenced by its head.
    pub fn posture(&self) -> Result<AuthorityPosture, Error> {
        match &self.access {
            Some(cache) => Ok(cache
                .posture_window(&self.root, self.schema.policy(), self.audience, &self.head)?
                .0),
            None => posture_of(&self.root, self.schema.policy(), self.audience, &self.head),
        }
    }

    /// Can a reading from this gesture head be compared with its landed
    /// parent? Equal certified epochs include every relation and placement
    /// deciding visibility. The unnamed home digest still distinguishes
    /// branch-local elevation, protection, grant windows, reader and purpose.
    /// The caller must compare the recorded observations and release witnesses.
    pub fn shares_gesture_authority(&self, gesture: &Self) -> Result<bool, Error> {
        if !self.at_head()
            || !gesture.at_head()
            || !self.epoch_certified()
            || !gesture.epoch_certified()
            || self.relation_epoch() != gesture.relation_epoch()
            || gesture.root.reference(gesture.branch)?.gesture_of != Some(self.branch)
        {
            return Ok(false);
        }
        Ok(home_authority_digest(&self.root, self.audience, false)?
            == home_authority_digest(&gesture.root, gesture.audience, false)?)
    }

    /// The basis this view discloses on, its branch unnamed: equal for a
    /// view of another branch exactly when the same authority decides
    /// both for this principal, so a diff between them is told as each
    /// side's audience sees it with nothing left untold. `None` when the
    /// home's policy also discloses through relation edges, which differ
    /// between branches with no row of theirs differing.
    pub fn disclosure_basis(&self) -> Result<Option<DisclosureBasis>, Error> {
        basis_of(&self.root, self.schema.policy(), self.audience)
    }
}

impl crate::ReadView {
    /// The next time-only posture transition for this exact root and audience.
    pub fn access_boundary(&self) -> Result<Option<Timestamp>, Error> {
        next_boundary(&self.root, self.audience)
    }
}
