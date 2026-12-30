//! Check effective authored changes against both images of the receiving
//! class. A thaw cannot hide an edit, even if the edited child vanishes.
//! Work follows changed keys and their owner paths, never all class rows.

use std::collections::{BTreeMap, BTreeSet};
use worth_authz::Audience;
use worth_id::EntityId;

use super::{identified, FieldReader, Tx};
use crate::constraints::class_root;
use crate::rows::{aspect_key, directory_key, locate, Draft, Edge, LoggedWrite, RowKey, RowSpace};
use crate::{Error, Schema};

impl Tx {
    pub(super) fn check_frozen(&mut self, writes: &[LoggedWrite]) -> Result<(), Error> {
        if !self.schema.has_freezes() {
            return Ok(());
        }
        let mut parent = Draft::new(self.rows.base().clone());
        let keys = writes.iter().filter(|w| !w.restamped).map(|w| w.key);
        self.schema.check_classes_frozen(
            &mut parent,
            &mut self.rows,
            keys,
            &mut self.home,
            self.authority.account_principal(),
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
        self.check_classes_frozen(
            &mut Draft::new(head.clone()),
            &mut Draft::new(source.clone()),
            keys.iter().copied(),
            &mut Draft::new(home.clone()),
            actor,
        )
    }

    fn check_classes_frozen(
        &self,
        parent: &mut Draft,
        candidate: &mut Draft,
        keys: impl Iterator<Item = RowKey>,
        home: &mut Draft,
        actor: Option<Audience>,
    ) -> Result<(), Error> {
        let mut touched = BTreeMap::<EntityId, bool>::new();
        for key in keys {
            if self.emitted_row(&key) || key.bundled() && self.produces(key.aspect()) {
                continue;
            }
            let row = key.entity();
            let edge = Edge::from_out_row(&key);
            if edge.is_none() && !key.bundled() && key != directory_key(row) {
                continue;
            }
            if parent.peek(&key)? == candidate.peek(&key)? {
                continue;
            }
            for side in [&mut *parent, &mut *candidate] {
                if let Some((owner, changed)) = self.member_change(side, key, edge)? {
                    *touched.entry(owner).or_default() |= changed;
                }
            }
        }
        for (owner, changed) in touched {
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
                if let Some(audience) = actor {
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
                        audience,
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
        let Some(at) = locate(side, member)? else {
            return Ok(None);
        };
        let owner = class_root(self.classes(), side, member, at)?;
        let state_only = row == owner && key.bundled() && key.aspect() == rule.state;
        Ok(Some((owner, !state_only)))
    }
}
