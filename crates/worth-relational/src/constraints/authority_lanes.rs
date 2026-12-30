//! Principal, membership and global grant rows of a root's home rows, by the
//! lane of authority it decides: a principal's or group's own rows (its
//! status, the groups it joined and its grants on entities and scopes), and
//! branch grants loaded on demand. Built from the home rows the first time a
//! posture is asked for, then carried across every commit by the rows it
//! changes in persistent trees (`PTree`) for O(1) clone and O(log N) update,
//! like the membership closure. It is a function of the home rows alone, so a
//! replay, a checkpoint and a reopen all reach the same lanes, and no second
//! record of authority is ever kept.

use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use worth_authz::GrantTarget;
use worth_id::{BranchId, EntityId, Stamp};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_value::Timestamp;

use super::grant_rows::{grant_key, granted_branch, ENTITY_TARGET};
use crate::rows::{
    ClusterSpec, DisclosureInput, GrantRow, RowChange, RowKey, RowSpace, Scope, StoredCell,
    SystemCluster,
};
use crate::Error;

/// One lane of authority.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Lane {
    /// A subject's status, memberships and grants on entities or scopes.
    Subject(EntityId),
    /// A subject's grants on one branch.
    SubjectOn(EntityId, BranchId),
}

impl Lane {
    fn subject(self) -> EntityId {
        match self {
            Self::Subject(subject) | Self::SubjectOn(subject, _) => subject,
        }
    }
}

/// What an authorization row adds to a subject's reach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrantReach {
    Nothing,
    /// A membership: its subject belongs to this group.
    Group(EntityId),
    /// A delegated grant: it stands only while this parent grant does.
    Parent(EntityId),
}

/// One authorization row as a posture reads it: the stamp naming its
/// content, the window boundaries of a grant, and what it reaches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct LaneRow {
    pub(crate) stamp: Stamp,
    /// A grant's `valid_from` and `expires_at`.
    pub(crate) window: [Option<Timestamp>; 2],
    pub reach: GrantReach,
    /// Whether it is an allow on a branch itself, which opens the branch
    /// and decides nothing of its rows.
    pub(crate) opens_branch: bool,
    /// The branch an emergency elevation applies on, if it is one.
    pub(crate) elevated_on: Option<u64>,
}

/// The rows of every lane, where each row lies, and who holds each grant,
/// stored in persistent trees so cloning is O(1) and each update is O(log N).
#[derive(Clone, Debug)]
pub struct Lanes {
    rows: PTree<(Lane, RowKey), LaneRow, Count>,
    placed: PTree<RowKey, Lane, Count>,
    entity_grants: usize,
    timed: usize,
    /// Grant id to the rows installing it, each with its subject.
    holders: PTree<(EntityId, RowKey), EntityId, Count>,
}

impl Default for Lanes {
    fn default() -> Self {
        Self {
            rows: PTree::new(HeapNodeStore::new()),
            placed: PTree::new(HeapNodeStore::new()),
            entity_grants: 0,
            timed: 0,
            holders: PTree::new(HeapNodeStore::new()),
        }
    }
}

fn is_entity_grant(key: &RowKey) -> bool {
    key.cluster() == SystemCluster::HomeGrants.id() && key.aspect() == ENTITY_TARGET
}

impl Lanes {
    pub(crate) fn has_entity_grants(&self) -> bool {
        self.entity_grants != 0
    }

    pub(crate) fn has_windows(&self) -> bool {
        self.timed != 0
    }

    pub fn placement(&self, home: &RowSpace, key: &RowKey) -> Result<Option<Lane>, Error> {
        if granted_branch(key).is_some() && key.cluster() == SystemCluster::HomeGrants.id() {
            return home
                .get(key)?
                .map(|a| classify(key, a.cell(), a.stamp()).map(|(lane, _)| lane))
                .transpose();
        }
        let Ok(found) = self.placed.get(key);
        Ok(found.map(|lane| *lane))
    }

    /// Only the reached subjects of the inspected partition. A sibling
    /// never contributes a holder of a branch-local delegation.
    pub(crate) fn load_subject(
        &mut self,
        home: &RowSpace,
        branch: BranchId,
        subject: EntityId,
    ) -> Result<(), Error> {
        let mut result = Ok(());
        home.branch_grants(branch, Some(&BTreeSet::from([subject])), |id, row| {
            let key = grant_key(GrantTarget::Branch(branch), id);
            if result.is_ok() {
                result = self.place(key, Some((row.cell(), row.stamp())));
            }
        })?;
        result
    }

    pub fn for_lane<'a>(&'a self, local: &'a Self, lane: Lane) -> &'a Self {
        match lane {
            Lane::Subject(_) => self,
            Lane::SubjectOn(..) => local,
        }
    }

    /// The rows of `lane`, in key order.
    pub fn lane(&self, lane: Lane) -> impl Iterator<Item = (RowKey, LaneRow)> {
        let mut found = Vec::new();
        let Ok(_) = self.rows.visit(
            (lane, RowKey::MIN)..=(lane, RowKey::MAX),
            |_| true,
            |(_, key), row| found.push((*key, *row)),
        );
        found.into_iter()
    }

    /// Visit the installed grant rows for exactly these subjects, including
    /// inherited branch grants after applying local shadows and rights cuts.
    pub(crate) fn visit_grants(
        &self,
        home: &RowSpace,
        subjects: &BTreeSet<EntityId>,
        mut visit: impl FnMut(RowKey, crate::rows::Atom),
    ) -> Result<(), Error> {
        for &subject in subjects {
            for (key, _) in self.lane(Lane::Subject(subject)) {
                if key.cluster() == SystemCluster::HomeGrants.id() {
                    let row = home.get(&key)?.ok_or(Error::Corrupt("laned grant row"))?;
                    visit(key, row);
                }
            }
        }
        for branch in home.grant_branches() {
            home.branch_grants(branch, Some(subjects), |id, row| {
                visit(grant_key(GrantTarget::Branch(branch), id), row);
            })?;
        }
        Ok(())
    }

    /// The subjects holding grant `grant` on any target.
    pub fn holders_of(&self, grant: EntityId) -> impl Iterator<Item = EntityId> {
        let mut found = Vec::new();
        let Ok(_) = self.holders.visit(
            (grant, RowKey::MIN)..=(grant, RowKey::MAX),
            |_| true,
            |_, subject| found.push(*subject),
        );
        found.into_iter()
    }

    /// Places the row at `key`, as `after` holds it stamped `stamp`, or
    /// removes it when `after` is `None`.
    fn place(&mut self, key: RowKey, after: Option<(&StoredCell, Stamp)>) -> Result<(), Error> {
        let entity_grant = is_entity_grant(&key);
        let prior = {
            let Ok(found) = self.placed.get(&key);
            found.map(|lane| *lane)
        };
        if let Some(lane) = prior {
            let Ok(placed) = self.placed.remove(&key);
            self.placed = placed;
            let old = {
                let Ok(found) = self.rows.get(&(lane, key));
                found.map(|row| *row)
            };
            if let Some(old) = old {
                self.entity_grants -= usize::from(entity_grant);
                self.timed -= usize::from(old.window != [None, None]);
                let Ok(rows) = self.rows.remove(&(lane, key));
                self.rows = rows;
            }
        }
        if key.cluster() == SystemCluster::HomeGrants.id() {
            let Ok(holders) = self.holders.remove(&(key.item(), key));
            self.holders = holders;
        }
        let Some((cell, stamp)) = after else {
            return Ok(());
        };
        let (lane, row) = classify(&key, cell, stamp)?;
        if key.cluster() == SystemCluster::HomeGrants.id() {
            let Ok(holders) = self.holders.insert((key.item(), key), lane.subject());
            self.holders = holders;
        }
        self.entity_grants += usize::from(entity_grant);
        self.timed += usize::from(row.window != [None, None]);
        let Ok(rows) = self.rows.insert((lane, key), row);
        self.rows = rows;
        let Ok(placed) = self.placed.insert(key, lane);
        self.placed = placed;
        Ok(())
    }
}

/// The lane the row at `key` holding `cell` decides, and the row as a
/// posture reads it.
fn classify(key: &RowKey, cell: &StoredCell, stamp: Stamp) -> Result<(Lane, LaneRow), Error> {
    let row = |reach, window| LaneRow {
        stamp,
        window,
        reach,
        opens_branch: false,
        elevated_on: None,
    };
    if key.cluster() == SystemCluster::HomeGrants.id() {
        let grant = GrantRow::decode(cell)?;
        let on = granted_branch(key);
        let lane = match on {
            Some(branch) => Lane::SubjectOn(grant.subject, branch),
            None => Lane::Subject(grant.subject),
        };
        let reach = grant.parent.map_or(GrantReach::Nothing, GrantReach::Parent);
        let decided = LaneRow {
            opens_branch: on.is_some() && grant.allow,
            elevated_on: grant.emergency,
            ..row(reach, [grant.valid_from, grant.expires_at])
        };
        return Ok((lane, decided));
    }
    let reach = match key.cluster() == SystemCluster::Memberships.id() {
        true => GrantReach::Group(key.item()),
        false => GrantReach::Nothing,
    };
    Ok((Lane::Subject(key.entity()), row(reach, [None, None])))
}

/// Whether the row at `key` lies in a lane: a home row authorization reads
/// that names a subject. Branch protection is read whole by the posture.
fn in_a_lane(key: &RowKey) -> bool {
    key.scope() == Scope::Home
        && !(key.cluster() == SystemCluster::HomeGrants.id() && granted_branch(key).is_some())
        && ClusterSpec::of(key).is_ok_and(|spec| spec.disclosure == DisclosureInput::Decides)
        && key.cluster() != SystemCluster::BranchProtections.id()
        // Scope declarations are global and fenced only for completeness.
        && key.cluster() != SystemCluster::DisclosureScopes.id()
}

/// The clusters whose rows lie in lanes, in id order.
fn laned_clusters() -> impl Iterator<Item = SystemCluster> {
    SystemCluster::ALL.iter().copied().filter(|cluster| {
        let range = RowKey::cluster_range(cluster.spec().tier.scope(), cluster.id());
        in_a_lane(range.start())
    })
}

/// A root's lanes: built from its home rows on first use.
#[derive(Clone, Default)]
pub struct AuthorityLanes(Arc<OnceLock<Lanes>>);

impl AuthorityLanes {
    /// The lanes of `home`'s rows, which these lanes were carried to.
    pub fn of(&self, home: &RowSpace) -> Result<&Lanes, Error> {
        if let Some(built) = self.0.get() {
            return Ok(built);
        }
        let (mut rows, mut placed, mut holders) = (Vec::new(), Vec::new(), Vec::new());
        let (mut entity_grants, mut timed) = (0usize, 0usize);
        let mut failed = None;
        for cluster in laned_clusters() {
            let range = RowKey::cluster_range(Scope::Home, cluster.id());
            home.scan(&range, |key, row| {
                if failed.is_some() {
                    return;
                }
                match classify(key, row.cell(), row.stamp()) {
                    Ok((lane, lane_row)) => {
                        entity_grants += usize::from(is_entity_grant(key));
                        timed += usize::from(lane_row.window != [None, None]);
                        rows.push(Edit::Put((lane, *key), lane_row));
                        placed.push(Edit::Put(*key, lane));
                        if key.cluster() == SystemCluster::HomeGrants.id() {
                            holders.push(Edit::Put((key.item(), *key), lane.subject()));
                        }
                    }
                    Err(error) => failed = Some(error),
                }
            })?;
        }
        if let Some(error) = failed {
            return Err(error);
        }
        let Ok(rows) = PTree::new(HeapNodeStore::new()).edit_batch(rows);
        let Ok(placed) = PTree::new(HeapNodeStore::new()).edit_batch(placed);
        let Ok(holders) = PTree::new(HeapNodeStore::new()).edit_batch(holders);
        let lanes = Lanes {
            rows,
            placed,
            entity_grants,
            timed,
            holders,
        };
        Ok(self.0.get_or_init(|| lanes))
    }

    /// The lanes after home row `changes`, written at `stamp`: each laned
    /// row they write or remove placed again if the lanes were built, else
    /// still unbuilt.
    pub(crate) fn advanced(&self, changes: &[RowChange], stamp: Stamp) -> Result<Self, Error> {
        let mut laned = changes.iter().filter(|change| in_a_lane(&change.key));
        let Some(first) = laned.next() else {
            return Ok(self.clone());
        };
        let Some(built) = self.0.get() else {
            return Ok(Self::default());
        };
        let mut next = built.clone();
        for change in std::iter::once(first).chain(laned) {
            let after = change.after.as_ref().map(|cell| (cell, stamp));
            next.place(change.key, after)?;
        }
        Ok(Self(Arc::new(OnceLock::from(next))))
    }
}
