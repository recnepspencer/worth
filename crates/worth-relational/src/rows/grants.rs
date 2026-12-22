//! Branch partitions of HomeGrants. The original index is immutable after
//! fork. Every descendant shares it and path-copies the same flat overlay.
//! Both trees index a grant by id and by (subject, id). An empty id cell
//! shadows a revoked basis grant, including after a change of subject.

use std::collections::BTreeSet;
use worth_authz::{Ability, Rights};
use worth_id::{BranchId, EntityId, SchemaAspectId, Stamp, SystemTable};

use super::{
    cell, Atom, BranchCatalog, GrantRow, RowChange, RowKey, RowSpace, SystemCluster, AUTHORED,
    NO_ITEM,
};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, Pages, TreeWire};
use crate::Error;

mod votes;
/// From this stamp on, inherited allows keep at most these rights.
type Cut = (Stamp, Rights);
/// A cut as a checkpoint stores it: its stamp, built-in mask and the
/// ascending digests of the domain abilities it keeps.
type CutWire = (Stamp, (u64, Vec<u64>));
type Wire = TreeWire<(u64, Option<Stamp>)>;
pub type GrantWire = (((u64, u64), (Stamp, Vec<CutWire>)), (Wire, Wire));
/// The longest chain of cuts: each keeps strictly more than the one
/// before, so a chain holds at most one cut per ability and one keeping
/// nothing.
const MAX_CUTS: usize = Ability::ALL.len() + Rights::DOMAIN_CAPACITY + 1;
pub(super) type Partitions = BranchCatalog<Grants>;

#[derive(Clone)]
pub(super) struct Grants {
    source: BranchId,
    fork: Stamp,
    cuts: Vec<Cut>,
    basis: RowSpace,
    local: RowSpace,
}

pub(super) fn partition(key: &RowKey) -> Option<BranchId> {
    (key.cluster() == SystemCluster::HomeGrants.id()
        && key.aspect().get() == 2
        && key.entity().table() == SystemTable::BranchTargets.table())
    .then(|| BranchId::new(key.entity().slot()))
}

fn by_id(id: EntityId) -> RowKey {
    RowKey::system(SystemCluster::HomeGrants, NO_ITEM, SchemaAspectId::new(0)).with_item(id)
}
fn by_subject(subject: EntityId) -> RowKey {
    RowKey::system(SystemCluster::HomeGrants, subject, SchemaAspectId::new(1))
}

impl Grants {
    // An inherited allow keeps what every later cut keeps, so each older
    // cut is narrowed to the newest and dropped once it keeps no less than
    // the cut after it. The cuts thus keep strictly more as they get
    // newer: at most MAX_CUTS of them, independent of the fork depth.
    fn narrow(&mut self, kept: Option<&Rights>, at: Stamp) {
        self.fork = at;
        let Some(&kept) = kept else {
            return;
        };
        let mut chain: Vec<Cut> = Vec::with_capacity(self.cuts.len() + 1);
        chain.push((at, kept));
        for &(older, rights) in self.cuts.iter().rev() {
            let rights = rights.intersect(kept);
            if chain.last().is_none_or(|(_, newer)| *newer != rights) {
                chain.push((older, rights));
            }
        }
        chain.reverse();
        self.cuts = chain;
    }

    /// The oldest cut after `stamp`: the least an allow from then keeps.
    fn ceiling_after(&self, stamp: Stamp) -> Option<&Rights> {
        self.cuts
            .iter()
            .find(|(at, _)| stamp < *at)
            .map(|(_, kept)| kept)
    }

    fn effective(&self, row: Atom) -> Result<Option<Atom>, Error> {
        if row.cell().is_empty() {
            return Ok(None);
        }
        if row.stamp() >= self.fork {
            return Ok(Some(row));
        }
        let mut grant = GrantRow::decode(row.cell())?;
        if grant.emergency.is_some() {
            return Ok(None);
        }
        if grant.allow
            && let Some(kept) = self.ceiling_after(row.stamp())
        {
            grant.rights = grant.rights.intersect(*kept);
        }
        if grant.rights.is_empty() {
            return Ok(None);
        }
        Ok(Some(Atom::new(row.stamp(), grant.cell())))
    }

    pub(super) fn get(&self, id: EntityId) -> Result<Option<Atom>, Error> {
        let key = by_id(id);
        let row = match self.local.get(&key)? {
            Some(row) => row,
            None => match self.basis.get(&key)? {
                Some(row) => row,
                None => return Ok(None),
            },
        };
        self.effective(row)
    }

    fn scan(
        &self,
        subject: Option<EntityId>,
        each: &mut dyn FnMut(EntityId, Atom),
    ) -> Result<(), Error> {
        let range = subject
            .map_or_else(|| by_id(NO_ITEM), by_subject)
            .items_range();
        self.basis.scan_while(&range, |key, row| {
            if self.local.get(&by_id(key.item()))?.is_none()
                && let Some(row) = self.effective(row.clone())?
            {
                each(key.item(), row);
            }
            Ok(true)
        })?;
        self.local.scan_while(&range, |key, row| {
            if let Some(row) = self.effective(row.clone())? {
                each(key.item(), row);
            }
            Ok(true)
        })
    }

    pub(super) fn version(&self) -> super::RangeStamp {
        let tree = if self.fork == Stamp::ZERO {
            &self.basis
        } else {
            &self.local
        };
        let mut version = super::RangeStamp::from(tree.tree().summary());
        version.newest = version.newest.max(Some(self.fork));
        version
    }

    fn write(&mut self, change: &RowChange, at: Stamp) -> Result<(), Error> {
        let id = change.key.item();
        self.index_votes(change, at)?;
        let index = if self.fork == Stamp::ZERO {
            &mut self.basis
        } else {
            &mut self.local
        };
        let key = by_id(id);
        let mut edits = Vec::new();
        let mut edit = |key, after| {
            edits.push(RowChange {
                key,
                before: None,
                after,
                phase: AUTHORED,
            })
        };
        let next = change.after.as_ref().map(GrantRow::decode).transpose()?;
        if let Some(old) = index.get(&key)?
            && !old.cell().is_empty()
        {
            let old = GrantRow::decode(old.cell())?;
            if next.is_none_or(|new| new.subject != old.subject) {
                edit(by_subject(old.subject).with_item(id), None);
            }
        }
        if let Some(next) = next {
            edit(by_subject(next.subject).with_item(id), change.after.clone());
        }
        let value = change
            .after
            .clone()
            .or_else(|| (self.fork != Stamp::ZERO).then(|| cell(Vec::new())));
        edit(key, value);
        index.write(&edits, |_| at)
    }
}

impl RowSpace {
    pub(crate) fn home(pages: &Pages, main: BranchId) -> Self {
        let mut home = Self::new(pages);
        home.2.insert(
            main,
            Grants {
                source: main,
                fork: Stamp::ZERO,
                cuts: Vec::new(),
                basis: Self::new(pages),
                local: Self::new(pages),
            },
        );
        home
    }

    pub(crate) fn fork_grants(
        &mut self,
        from: BranchId,
        to: BranchId,
        ceiling: Option<&Rights>,
        at: Stamp,
    ) -> Result<(), Error> {
        let mut grants = self.2.get(&from).ok_or(Error::UnknownBranch(from))?.clone();
        grants.narrow(ceiling, at);
        self.2.insert(to, grants);
        Ok(())
    }

    pub(crate) fn drop_grants(&mut self, branch: BranchId) {
        self.2.remove(&branch);
    }

    pub(super) fn write_grant(
        &mut self,
        branch: BranchId,
        change: &RowChange,
        stamp: Stamp,
    ) -> Result<(), Error> {
        let mut grants = self
            .2
            .get(&branch)
            .cloned()
            .ok_or(Error::UnknownBranch(branch))?;
        grants.write(change, stamp)?;
        self.2.insert(branch, grants);
        Ok(())
    }

    pub fn branch_grants(
        &self,
        branch: BranchId,
        subjects: Option<&BTreeSet<EntityId>>,
        mut each: impl FnMut(EntityId, Atom),
    ) -> Result<(), Error> {
        if let Some(grants) = self.2.get(&branch) {
            if let Some(subjects) = subjects {
                for &subject in subjects {
                    grants.scan(Some(subject), &mut each)?;
                }
            } else {
                grants.scan(None, &mut each)?;
            }
        }
        Ok(())
    }

    /// The immutable source and its capture position distinguish inherited
    /// grants from the local edits tracked by their own row stamps.
    pub(crate) fn grant_origin(&self, branch: BranchId) -> Result<(BranchId, Stamp), Error> {
        let basis = self.2.get(&branch).ok_or(Error::UnknownBranch(branch))?;
        Ok((basis.source, basis.fork))
    }

    /// Whether `branch` holds the same grants in both spaces: one capture
    /// of one source, and no local edit since.
    pub(crate) fn same_grants(&self, later: &Self, branch: BranchId) -> bool {
        match (self.2.get(&branch), later.2.get(&branch)) {
            (Some(ours), Some(theirs)) => {
                ours.source == theirs.source
                    && ours.fork == theirs.fork
                    && ours.version() == theirs.version()
            }
            (None, _) | (_, None) => false,
        }
    }

    pub fn grant_branches(&self) -> impl Iterator<Item = BranchId> + '_ {
        self.2.keys().copied()
    }

    /// Offline inspection must also decode shadowed grants. The ordinary
    /// Home row walk cannot see the two private trees of each partition.
    pub fn inspect_grants(
        &self,
        mut check: impl FnMut(&GrantRow) -> Result<(), Error>,
    ) -> Result<(), Error> {
        for grants in self.2.values() {
            for (space, local) in [(&grants.basis, false), (&grants.local, true)] {
                let mut result = Ok(());
                space.tree().visit(
                    ..,
                    |_| true,
                    |key, row| {
                        if result.is_ok() {
                            result = inspect_entry(key, row, local, &mut check);
                        }
                    },
                )?;
                result?;
            }
        }
        Ok(())
    }

    pub fn put_grants(&self, out: &mut Outgoing<'_>) -> Result<Vec<GrantWire>, Error> {
        self.2
            .iter()
            .map(|(id, g)| {
                Ok((
                    ((id.get(), g.source.get()), (g.fork, cut_wires(&g.cuts))),
                    (
                        put_tree(g.basis.tree(), out)?,
                        put_tree(g.local.tree(), out)?,
                    ),
                ))
            })
            .collect()
    }

    pub fn take_grants(
        &mut self,
        wires: Vec<GrantWire>,
        input: &mut Incoming<'_>,
    ) -> Result<(), Error> {
        for (((id, source), (fork, cuts)), (basis, local)) in wires {
            if source != 0 || (id == source) != (fork == Stamp::ZERO) || cuts.len() > MAX_CUTS {
                return Err(Error::Corrupt("grant basis"));
            }
            let cuts = take_cuts(cuts, fork)?;
            let grants = Grants {
                source: BranchId::new(source),
                fork,
                cuts,
                basis: Self::from_tree(take_tree(basis, input)?),
                local: Self::from_tree(take_tree(local, input)?),
            };
            if self.2.contains_key(&BranchId::new(id)) {
                return Err(Error::Corrupt("duplicate grant basis"));
            }
            self.2.insert(BranchId::new(id), grants);
        }
        Ok(())
    }
}

fn cut_wires(cuts: &[Cut]) -> Vec<CutWire> {
    cuts.iter().map(|(at, kept)| (*at, kept.stored())).collect()
}

/// The cuts a checkpoint stores, refused unless their stamps ascend to at
/// most the fork and each keeps strictly more than the one before.
fn take_cuts(wires: Vec<CutWire>, fork: Stamp) -> Result<Vec<Cut>, Error> {
    let mut cuts: Vec<Cut> = Vec::with_capacity(wires.len());
    for (at, (builtin, domain)) in wires {
        let kept =
            Rights::from_stored(builtin, domain).ok_or(Error::Corrupt("invalid grant ceiling"))?;
        let follows = cuts
            .last()
            .is_none_or(|(before, older)| *before < at && kept.covers(*older) && kept != *older);
        if !follows || at > fork || at == Stamp::ZERO {
            return Err(Error::Corrupt("invalid grant ceiling"));
        }
        cuts.push((at, kept));
    }
    Ok(cuts)
}

fn inspect_entry(
    key: &RowKey,
    row: &super::RowVersion,
    local: bool,
    check: &mut impl FnMut(&GrantRow) -> Result<(), Error>,
) -> Result<(), Error> {
    let super::RowVersion::Cell { cell, .. } = row else {
        return Err(Error::Corrupt("bundled grant"));
    };
    if cell.is_empty() && local {
        // Vote index marker or a local tombstone.
        return Ok(());
    }
    let grant = GrantRow::decode(cell)?;
    if *key != by_id(grant.id) && *key != by_subject(grant.subject).with_item(grant.id) {
        return Err(Error::Corrupt("grant index key"));
    }
    check(&grant)
}
