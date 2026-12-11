//! An entity's declared fields as the audience observes them. Every
//! declared field is its own single-field aspect, and all of an entity's
//! aspects share one bundle, so a read of any subset of its fields is one
//! placement lookup and one bundle lookup; only the requested aspects are
//! disclosed, and only those the audience observes are ever read.

use std::sync::atomic::Ordering;

use std::sync::Arc;

use worth_authz::{DisclosedOptional, DisclosedRow, Disclosure, FieldAccess, RowRef, RowShape};
use worth_id::{usize_to_u64, EntityId, SchemaAspectId, Stamp, TableId};
use worth_value::Value;

use super::lookup::DisclosedLookup;
use super::ReadView;
use crate::rows::{RowKey, Scope, SystemCluster, PRESENCE};
use crate::Error;

/// An entity's requested field cells as one audience observes them, with
/// the row they are disclosed on: one verdict per requested aspect, in
/// request order.
pub type DisclosedFields = (RowRef, Vec<DisclosedOptional<Arc<[Value]>>>);

impl ReadView {
    /// The single-field aspects `aspects` of `entity` with the row they
    /// are disclosed on: each cell present (a cleared field reads as
    /// absent), absent or withheld; `None` when the entity is absent or
    /// hidden, never which. A withheld field's cell is never read.
    pub fn fields(
        &self,
        entity: EntityId,
        aspects: &[SchemaAspectId],
    ) -> Result<Option<DisclosedFields>, Error> {
        let shapes = (aspects.iter())
            .map(|aspect| self.shape(*aspect))
            .collect::<Result<Vec<_>, _>>()?;
        self.disclose(|disclosure| {
            let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
                return Ok(None);
            };
            let bundle = self.rows().bundle(&at.key(PRESENCE))?;
            let mut fields = Vec::with_capacity(aspects.len());
            for (aspect, shape) in aspects.iter().zip(&shapes) {
                let row = disclosure.row(at.row(), shape)?;
                fields.push(row.optional(0, || {
                    let cell = bundle.as_ref().and_then(|bundle| bundle.cell(*aspect));
                    cell.filter(|cell| !cell.is_empty()).cloned()
                }));
            }
            self.aspects_read
                .fetch_add(usize_to_u64(aspects.len()), Ordering::Relaxed);
            Ok(Some((at.row(), fields)))
        })
    }

    /// How many aspects field reads on this view (and its clones) have
    /// disclosed: a read charges exactly the aspects it requested.
    pub fn aspects_read(&self) -> u64 {
        self.aspects_read.load(Ordering::Relaxed)
    }

    /// The newest stamp of the rows of `entity` the audience observes, for
    /// [`Tx::expect_stamp`](crate::Tx::expect_stamp); `None` when absent or
    /// hidden. An aspect with a field the audience may not observe (withheld,
    /// or a secret seen only as its summary) never moves it, so a write the
    /// reader cannot see leaves its stamp byte-identical.
    pub fn stamp(&self, entity: EntityId) -> Result<Option<Stamp>, Error> {
        self.disclose(|disclosure| {
            let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
                return Ok(None);
            };
            let Some(bundle) = self.rows().bundle(&at.key(PRESENCE))? else {
                return Ok(None);
            };
            let mut newest = None;
            for (aspect, atom) in bundle.atoms() {
                let observed = match aspect == PRESENCE {
                    true => true,
                    false => {
                        let decl = self.schema.aspect(aspect)?;
                        let row = disclosure.row(at.row(), &decl.shape())?;
                        (0..decl.width()).all(|field| {
                            matches!(
                                row.field_access(field),
                                FieldAccess::Observed | FieldAccess::Revealable
                            )
                        })
                    }
                };
                if observed {
                    newest = newest.max(Some(atom.stamp()));
                }
            }
            Ok(newest)
        })
    }

    /// Every entity of `table` the audience may see, in entity order; in
    /// `cluster` alone when given, read as that cluster's one contiguous
    /// key range of bundles.
    pub fn entities(&self, table: TableId, cluster: Option<u64>) -> Result<Vec<EntityId>, Error> {
        let candidates = match cluster {
            Some(cluster) => {
                let range = RowKey::cluster_range(Scope::Branch, cluster);
                let mut found = self.rows().entities_in(&range)?;
                found.retain(|entity| entity.table() == table);
                found
            }
            None => {
                let first = EntityId::new(table, 0, 0);
                let last = EntityId::new(table, u64::MAX, u32::MAX);
                let range = RowKey::system(SystemCluster::Directory, first, PRESENCE)
                    ..=RowKey::system(SystemCluster::Directory, last, PRESENCE);
                let mut found = Vec::new();
                self.rows()
                    .scan(&range, |key, _| found.push(key.entity()))?;
                found
            }
        };
        self.disclose(|disclosure| {
            let mut visible = Vec::with_capacity(candidates.len());
            for entity in candidates {
                if let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)?
                    && cluster.is_none_or(|cluster| at.cluster() == cluster)
                {
                    visible.push(entity);
                }
            }
            Ok(visible)
        })
    }
}

/// `cell` of `row` as `disclosure` shows it: `None` where the row is
/// hidden, and where the audience observes none of the aspect's fields (a
/// withheld field, or a secret seen only as its summary), present or not,
/// so whether such an aspect is set never shows (S8), as
/// [`ReadView::stamp`] judges it.
pub(super) fn project_observed(
    disclosure: &Disclosure<'_>,
    row: RowRef,
    shape: &RowShape,
    cell: &[Value],
) -> Result<Option<DisclosedRow>, Error> {
    if !shape.is_empty() {
        let decided = disclosure.row(row, shape)?;
        let observed = (0..shape.len()).any(|field| {
            matches!(
                decided.field_access(field),
                FieldAccess::Observed | FieldAccess::Revealable
            )
        });
        if !observed {
            return Ok(None);
        }
    }
    Ok(disclosure.project(row, shape, cell)?)
}
