//! Principal, membership and global grant rows of a root's home rows, by the
//! lane of authority it decides: a principal's or group's own rows (its
//! status, the groups it joined and its grants on entities and scopes), and
//! branch grants loaded on demand. Built from the home rows the first time a
//! posture is asked for, then carried across every commit by the rows it
//! changes, like the membership closure. It is a function of the home rows
//! alone, so a replay, a checkpoint and a reopen all reach the same lanes,
//! and no second record of authority is ever kept.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use worth_authz::{Grant, GrantTarget};
use worth_id::{BranchId, EntityId, Stamp};
use worth_value::Timestamp;

use super::grant_rows::{decode_grant, grant_at, granted_branch, ENTITY_TARGET};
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

/// What an authorization row adds to a subject's reach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reach {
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
    pub reach: Reach,
    /// Whether it is an allow on a branch itself, which opens the branch
    /// and decides nothing of its rows.
    pub(crate) opens_branch: bool,
    /// The branch an emergency elevation applies on, if it is one.
    pub(crate) elevated_on: Option<u64>,
}

/// The rows of every lane, where each row lies, and who holds each grant.
#[derive(Clone, Debug, Default)]
pub struct Lanes {
    rows: BTreeMap<Lane, BTreeMap<RowKey, LaneRow>>,
    placed: BTreeMap<RowKey, Lane>,
    entity_grants: usize,
    timed: usize,
    /// Grant id to the rows installing it, each with its subject.
    holders: BTreeMap<EntityId, BTreeMap<RowKey, EntityId>>,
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
        Ok(self.placed.get(key).copied())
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
            let key = super::grant_rows::grant_key(GrantTarget::Branch(branch), id);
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
    pub fn lane(&self, lane: Lane) -> impl Iterator<Item = (&RowKey, &LaneRow)> {
        self.rows.get(&lane).into_iter().flatten()
    }

    /// Every grant installed in `home` for one of `subjects`, live or not,
    /// in `(target, id)` order: the entity and scope grants of their lanes,
    /// and each branch's grants as its partition holds them, without the
    /// ones it shadows.
    pub(crate) fn grants_held_by(
        &self,
        home: &RowSpace,
        subjects: &BTreeSet<EntityId>,
    ) -> Result<Vec<Grant>, Error> {
        let mut grants = Vec::new();
        for &subject in subjects {
            for (key, _) in self.lane(Lane::Subject(subject)) {
                if key.cluster() == SystemCluster::HomeGrants.id() {
                    let row = home.get(key)?.ok_or(Error::Corrupt("laned grant row"))?;
                    grants.push(grant_at(*key, row.cell())?);
                }
            }
        }
        for branch in home.grant_branches() {
            let mut rows = Vec::new();
            home.branch_grants(branch, Some(subjects), |_, row| rows.push(row))?;
            for row in rows {
                grants.push(decode_grant(GrantTarget::Branch(branch), row.cell())?);
            }
        }
        grants.sort_by_key(|grant| (grant.target(), grant.id()));
        Ok(grants)
    }

    /// The subjects holding grant `grant` on any target.
    pub fn holders_of(&self, grant: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        self.holders
            .get(&grant)
            .into_iter()
            .flatten()
            .map(|(_, s)| *s)
    }

    /// Places the row at `key`, as `after` holds it stamped `stamp`, or
    /// removes it when `after` is `None`.
    fn place(&mut self, key: RowKey, after: Option<(&StoredCell, Stamp)>) -> Result<(), Error> {
        let entity_grant =
            key.cluster() == SystemCluster::HomeGrants.id() && key.aspect() == ENTITY_TARGET;
        if let Some(lane) = self.placed.remove(&key)
            && let Some(rows) = self.rows.get_mut(&lane)
        {
            if let Some(old) = rows.remove(&key) {
                self.entity_grants -= usize::from(entity_grant);
                self.timed -= usize::from(old.window != [None, None]);
            }
            if rows.is_empty() {
                self.rows.remove(&lane);
            }
        }
        let grant = key.item();
        if key.cluster() == SystemCluster::HomeGrants.id()
            && let Some(rows) = self.holders.get_mut(&grant)
        {
            rows.remove(&key);
            if rows.is_empty() {
                self.holders.remove(&grant);
            }
        }
        let Some((cell, stamp)) = after else {
            return Ok(());
        };
        let (lane, row) = classify(&key, cell, stamp)?;
        if let (Lane::Subject(subject) | Lane::SubjectOn(subject, _), true) =
            (lane, key.cluster() == SystemCluster::HomeGrants.id())
        {
            self.holders
                .entry(key.item())
                .or_default()
                .insert(key, subject);
        }
        self.entity_grants += usize::from(entity_grant);
        self.timed += usize::from(row.window != [None, None]);
        self.rows.entry(lane).or_default().insert(key, row);
        self.placed.insert(key, lane);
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
        let reach = grant.parent.map_or(Reach::Nothing, Reach::Parent);
        let decided = LaneRow {
            opens_branch: on.is_some() && grant.allow,
            elevated_on: grant.emergency,
            ..row(reach, [grant.valid_from, grant.expires_at])
        };
        return Ok((lane, decided));
    }
    let reach = match key.cluster() == SystemCluster::Memberships.id() {
        true => Reach::Group(key.item()),
        false => Reach::Nothing,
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
        let mut lanes = Lanes::default();
        let mut failed = None;
        for cluster in laned_clusters() {
            let range = RowKey::cluster_range(Scope::Home, cluster.id());
            home.scan(&range, |key, row| {
                if failed.is_none() {
                    failed = lanes.place(*key, Some((row.cell(), row.stamp()))).err();
                }
            })?;
        }
        if let Some(error) = failed {
            return Err(error);
        }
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
