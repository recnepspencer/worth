//! Check effective authored changes against both images of the receiving
//! class. A thaw cannot hide an edit, even if the edited child vanishes.
//! Work follows changed keys and their owner paths, never all class rows.

use std::collections::{BTreeMap, BTreeSet};
use worth_authz::Audience;
use worth_id::EntityId;

use super::{identified, FieldReader, Tx};
use crate::constraints::class_root;
use crate::rows::{
    aspect_key, directory_key, locate, sources, Draft, Edge, LoggedWrite, RowKey, RowSpace,
    SystemCluster,
};
use crate::{Error, Schema};

impl Tx {
    pub(super) fn check_frozen(&mut self, writes: &[LoggedWrite]) -> Result<(), Error> {
        if !self.schema.has_freezes() {
            return Ok(());
        }
        let mut parent = Draft::new(self.rows.base().clone());
        let keys = writes.iter().filter(|w| !w.restamped).map(|w| w.key);
        let deleted_dirs: BTreeSet<RowKey> = writes
            .iter()
            .filter(|w| !w.restamped && w.after.is_none() && w.key == directory_key(w.key.entity()))
            .map(|w| w.key)
            .collect();
        self.schema.check_classes_frozen(
            &mut parent,
            &mut self.rows,
            keys,
            &deleted_dirs,
            self.authority
                .account_principal()
                .map(|actor| (&mut self.home, actor)),
            |_| Ok(true),
        )?;
        // A rebase must preserve every pre-commit placement, via and state.
        self.rows.adopt(parent.into_reads());
        Ok(())
    }
}

impl Schema {
    /// Fast-forward has no transaction. Home holds the receiving writer
    /// fence and supplies the actual target-to-source delta.
    pub fn check_frozen_forward(
        &self,
        head: &RowSpace,
        source: &RowSpace,
        keys: &BTreeSet<RowKey>,
        home: &RowSpace,
        actor: Option<Audience>,
    ) -> Result<(), Error> {
        if !self.has_freezes() {
            return Ok(());
        }
        let mut facts = Draft::new(home.clone());
        let no_deleted = BTreeSet::new();
        self.check_classes_frozen(
            &mut Draft::new(head.clone()),
            &mut Draft::new(source.clone()),
            keys.iter().copied(),
            &no_deleted,
            actor.map(|actor| (&mut facts, actor)),
            |_| Ok(true),
        )
    }

    /// A preview shares the landing predicate, restricted to changes and
    /// owners observable in the reader's two pinned views. A fast-forward
    /// carries the source delta instead of staged writes.
    pub fn check_frozen_preview(
        &self,
        head: &RowSpace,
        draft: &Draft,
        forward: Option<&BTreeSet<RowKey>>,
        visible: impl Fn(&RowKey) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        if !self.has_freezes() {
            return Ok(());
        }
        let changes;
        let keys = match forward {
            Some(keys) => keys,
            None => {
                changes = draft.changes()?.iter().map(|change| change.key).collect();
                &changes
            }
        };
        let no_deleted = BTreeSet::new();
        self.check_classes_frozen(
            &mut Draft::new(head.clone()),
            &mut draft.fork(),
            keys.iter().copied(),
            &no_deleted,
            None,
            visible,
        )
    }

    fn check_classes_frozen(
        &self,
        parent: &mut Draft,
        candidate: &mut Draft,
        keys: impl Iterator<Item = RowKey>,
        deleted_dirs: &BTreeSet<RowKey>,
        mut writer: Option<(&mut Draft, Audience)>,
        visible: impl Fn(&RowKey) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let mut touched = BTreeMap::<EntityId, bool>::new();
        for key in keys {
            if self.emitted_row(&key) || key.bundled() && self.produces(key.aspect()) {
                continue;
            }
            let row = key.entity();
            // Lineage records are keyed by name digest. Their holder
            // indexes identify both sides of a preserve, split or retirement.
            let holder = key.cluster() == SystemCluster::NameHolders.id();
            let edge = Edge::from_row_or_name(&key);
            if key.cluster() == SystemCluster::RelationIn.id()
                || (holder && self.emitted(row.table()))
                || edge.is_some_and(|e| self.emitted_link(e.kind))
                || (edge.is_none() && !holder && !key.bundled() && key != directory_key(row))
                || (!deleted_dirs.contains(&key) && parent.peek(&key)? == candidate.peek(&key)?)
                || !visible(&key)?
            {
                continue;
            }
            for side in [&mut *parent, &mut *candidate] {
                if let Some((owner, changed)) = self.member_change(side, key, edge)? {
                    *touched.entry(owner).or_default() |= changed;
                }
            }
        }
        for (owner, changed) in touched {
            if !visible(&directory_key(owner))? {
                continue;
            }
            let rule = self
                .freeze(owner.table())
                .ok_or(Error::Schema("missing class freeze"))?;
            let frozen = |rows: &mut Draft| -> Result<bool, Error> {
                let Some(at) = locate(rows, owner)? else {
                    return Ok(false);
                };
                let state = rows.get(&aspect_key(at, owner, rule.state))?;
                Ok(state.as_ref().and_then(|cell| cell.field(0)) == Some(&rule.variant))
            };
            if !(rule.guard)(frozen(parent)?, frozen(candidate)?, changed) {
                if let Some((home, audience)) = writer.as_mut() {
                    let visible_side = if locate(parent, owner)?.is_some() {
                        parent
                    } else {
                        candidate
                    };
                    let mut reader = FieldReader {
                        committed: false,
                        prefix: None,
                        rows: visible_side,
                        home,
                        schema: self,
                        audience: *audience,
                    };
                    if !reader.visible(owner)? {
                        return Err(Error::ReleaseUnavailable);
                    }
                }
                return Err(Error::Frozen { owner });
            }
        }
        Ok(())
    }

    /// An identified payload belongs to its source even when neither half
    /// edge changed. Resolve both images separately for rewires and deletes.
    fn member_change(
        &self,
        side: &mut Draft,
        key: RowKey,
        edge: Option<Edge>,
    ) -> Result<Option<(EntityId, bool)>, Error> {
        let row = key.entity();
        let member = match edge {
            Some(e) => e.from,
            None if self.freeze(row.table()).is_some() => row,
            None => {
                let Some(e) = identified::row_edge(self, side, row)? else {
                    return Ok(None);
                };
                e.from
            }
        };
        let Some(rule) = self.freeze(member.table()) else {
            return Ok(None);
        };
        let mut owner = member;
        loop {
            let Some(at) = locate(side, owner)? else {
                return Ok(None);
            };
            owner = class_root(self.classes(), side, owner, at)?;
            let Some((table, kind)) = self.owned_by(owner.table()) else {
                break;
            };
            // owned_by points from parent to child, unlike disclosed_with.
            // It need not share a cluster. Track the inverse edge on each side.
            let parents = sources(side, owner, kind)?;
            let [parent] = parents.as_slice() else {
                return Err(Error::Law {
                    law: worth_value::GraphBreach::Cardinality,
                    entity: owner,
                });
            };
            if parent.table() != table {
                return Err(Error::Schema("invalid ownership endpoint"));
            }
            owner = *parent;
        }
        let state_only = row == owner && key.bundled() && key.aspect() == rule.state;
        Ok(Some((owner, !state_only)))
    }
}
