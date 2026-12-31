//! Which rows a declared query admits and which of their fields it reads:
//! its authority, its parameters' conditions and its declared filter,
//! judged once per call and then row by row, so a page, a live page and a
//! grouped live view admit exactly the same rows. A call serving the
//! query's rows ([`Serves::Page`]) reads the fields it selects (every field
//! when it selects none) and every field it compares, filters or orders by;
//! one serving groups of them ([`Serves::Groups`]) reads only the fields it
//! compares or filters by. No other field of a row is read but the
//! caller's own, never shown on the query's rows, and a live query watches
//! exactly the aspects of the fields it reads.

use std::sync::Arc;

use worth_authz::{RowFilter, RowRef};
use worth_exec::{ChargedBytes, Work};
use worth_id::{usize_to_u64, EntityId, SchemaAspectId};
use worth_query_decl::{
    lowering::ParamOp, lowering::QueryAccess, lowering::QueryAuthority, lowering::QueryDecl,
    lowering::QueryParam, Comparison,
};
use worth_relational::{OrderedRows, OrderedScan, ReadView, WatchFootprint};

use super::access::{selector, RowSource};
use super::{slot, QueryPlan};
use crate::disclose::{decode, disclose_fields, disclose_scan, Slots};
use crate::home::Core;
use crate::home::Pinned;
use crate::schema::EntityLayout;
use crate::Error;

/// What a call serves of the rows it admits, and so reads of them besides
/// what admits them.
#[derive(Clone, Copy)]
pub(crate) enum Serves<'a> {
    /// The query's rows: the fields it selects and orders by, and the
    /// caller's fields, read but never shown on them.
    Page(&'a [usize]),
    /// No row, only the caller's fields of each, for its groups.
    Groups(&'a [usize]),
}

type Condition = (usize, ParamOp, QueryParam);

/// Sort membership operands once so a disclosed row needs only a binary search through the alternatives.
fn conditions(decl: &QueryDecl, params: &[QueryParam]) -> Result<Vec<Condition>, Error> {
    let mut bound = Vec::new();
    for (param, value) in decl.param_decls().iter().zip(params) {
        let mut value = value.clone();
        match &mut value {
            QueryParam::Scalar(None) => continue,
            QueryParam::Scalar(Some(_)) if param.op() != ParamOp::Member => {}
            QueryParam::Scalar(Some(_)) => {
                return Err(Error::unsupported(
                    decl.name(),
                    "a membership parameter takes a set of values",
                ));
            }
            QueryParam::In(values) => {
                if param.op() != ParamOp::Member {
                    return Err(Error::unsupported(
                        decl.name(),
                        "only a membership parameter takes a set of values",
                    ));
                }
                values.sort_unstable_by(|a, b| {
                    a.kind()
                        .cmp(&b.kind())
                        .then_with(|| Comparison::Gt.holds(a, b).cmp(&Comparison::Lt.holds(a, b)))
                });
                values.dedup();
            }
        }
        bound.push((param.field().index(), param.op(), value));
    }
    Ok(bound)
}

/// One call's admission of rows.
pub(crate) struct Matcher<'p> {
    pub(super) core: &'p Core,
    pub(super) view: Arc<ReadView>,
    pub(crate) posture: crate::home::DisclosureFingerprint,
    pub(crate) decl: &'p QueryDecl,
    pub(crate) layout: &'p EntityLayout,
    /// The fields read of each row, ascending.
    reads: Vec<usize>,
    /// The fields read only for the caller, which the query does not show.
    unshown: Vec<usize>,
    /// The aspects of the fields read.
    footprint: WatchFootprint,
    conditions: Vec<Condition>,
    access: QueryAccess,
    filter: Option<&'p RowFilter>,
}

/// The program's declaration of the query named as `called`, with the
/// layout of its entity, the fields a call serving `serves` reads of each
/// row, ascending, and those of them read only for the caller, ascending.
fn reads<'c>(
    core: &'c Core,
    called: &QueryDecl,
    serves: Serves<'_>,
) -> Result<(&'c QueryDecl, &'c EntityLayout, Vec<usize>, Vec<usize>), Error> {
    let (decl, layout) = core
        .lowered
        .registered_query(&core.program, called.name())?;
    let mut fields: Vec<usize> = (decl.param_decls().iter())
        .map(|param| param.field().index())
        .collect();
    let filter = core.program.query_filter(decl.name());
    fields.extend(filter.map(RowFilter::reads).unwrap_or_default());
    let also = match serves {
        Serves::Page(also) => {
            match decl.selected() {
                [] => fields.extend(0..layout.slots.len()),
                selected => fields.extend(selected.iter().map(|field| field.index())),
            }
            fields.extend(decl.order_decls().iter().map(|o| o.field().index()));
            also
        }
        Serves::Groups(also) => also,
    };
    fields.sort_unstable();
    fields.dedup();
    let mut unshown: Vec<usize> = (also.iter().copied())
        .filter(|field| fields.binary_search(field).is_err())
        .collect();
    unshown.sort_unstable();
    unshown.dedup();
    fields.extend(&unshown);
    fields.sort_unstable();
    if let Serves::Groups(_) = serves {
        unshown.clear();
    }
    Ok((decl, layout, fields, unshown))
}

/// The footprint a live run of the query named as `called` watches: the
/// aspect of every field a call serving `serves` reads of its entity's
/// rows.
pub(crate) fn footprint(
    core: &Core,
    called: &QueryDecl,
    params: &[QueryParam],
    serves: Serves<'_>,
) -> Result<WatchFootprint, Error> {
    let (decl, layout, fields, _) = reads(core, called, serves)?;
    let footprint = watching(layout, &fields)?;
    if let Some(selector) = selector(core, layout, &access(core, decl, params)?)? {
        return Ok(footprint.select(layout.table, selector));
    }
    Ok(footprint)
}

/// The access the program planned for `decl`, bound to `params`.
fn access(core: &Core, decl: &QueryDecl, params: &[QueryParam]) -> Result<QueryAccess, Error> {
    let plan =
        (core.program.query_access(decl.name())).ok_or(Error::Undeclared { name: decl.name() })?;
    Ok(plan.bind(params))
}

/// The footprint watching `layout`'s rows, their birth and removal even
/// when they declare no field, and `fields` of them.
fn watching<'f>(
    layout: &EntityLayout,
    fields: impl IntoIterator<Item = &'f usize>,
) -> Result<WatchFootprint, Error> {
    let rows = WatchFootprint::new().table(layout.table);
    (fields.into_iter()).try_fold(rows, |footprint, field| {
        Ok(footprint.with(layout.table, layout.aspect_of(*field)?))
    })
}

impl<'p> Matcher<'p> {
    /// The admission of the program's query named as `called`, bound to
    /// `params`; refused unless the reader holds the query's authority on
    /// the branch, before any row is scanned or projected.
    pub(crate) fn new(
        pinned: &'p Pinned,
        called: &QueryDecl,
        params: &[QueryParam],
    ) -> Result<Self, Error> {
        Self::reading(pinned, called, params, Serves::Page(&[]))
    }

    /// [`Matcher::new`] for a call serving `serves`; the caller's fields
    /// are cleared by [`Matcher::show`] unless the query reads them itself.
    pub(crate) fn reading(
        pinned: &'p Pinned,
        called: &QueryDecl,
        params: &[QueryParam],
        serves: Serves<'_>,
    ) -> Result<Self, Error> {
        Self::on_view(&pinned.core, called, params, serves, pinned.answer()?)
    }

    /// Memo validation must use the exact disclosure being checked.
    pub(crate) fn on_view(
        core: &'p Core,
        called: &QueryDecl,
        params: &[QueryParam],
        serves: Serves<'_>,
        (posture, view): (crate::home::DisclosureFingerprint, Arc<ReadView>),
    ) -> Result<Self, Error> {
        let (decl, layout, reads, unshown) = reads(core, called, serves)?;
        if let Some(QueryAuthority::Requires(ability)) = decl.authority() {
            view.require_on_branch(ability)?;
        }
        let footprint = watching(layout, &reads)?;
        let conditions = conditions(decl, params)?;
        Ok(Self {
            core,
            view,
            posture,
            decl,
            layout,
            reads,
            unshown,
            footprint,
            conditions,
            access: access(core, decl, params)?,
            filter: core.program.query_filter(decl.name()),
        })
    }

    /// Whether the disclosed row `slots` satisfies every condition and the
    /// declared filter; a filter reading a field the reader is not
    /// disclosed never admits the row.
    pub(crate) fn admits(&self, slots: &Slots) -> Result<bool, Error> {
        let conditions = (self.conditions.iter()).all(|(field, op, value)| {
            let cell = slot(slots, *field);
            let op = match op {
                ParamOp::Compare(op) => Some(op),
                ParamOp::Member => Some(&Comparison::Eq),
                ParamOp::Overlaps { .. } => None,
            };
            let Some(op) = op else {
                let QueryParam::Scalar(Some(window)) = value else {
                    return false;
                };
                let Some(axes) = self
                    .layout
                    .fields
                    .get(*field)
                    .and_then(|f| f.shape().spatial_dimensions())
                else {
                    return false;
                };
                let Some(area) = crate::schema::bounds(window, axes) else {
                    return false;
                };
                return crate::schema::Window {
                    field: *field,
                    axes,
                    partition: None,
                    area,
                    key: Vec::new(),
                }
                .admits(|i| slot(slots, i)?.value());
            };
            match value {
                QueryParam::Scalar(value) => value.as_ref().is_none_or(|v| op.admits(cell, v)),
                QueryParam::In(values) => {
                    let at = values.partition_point(|v| Comparison::Gt.admits(cell, v));
                    values.get(at).is_some_and(|v| op.admits(cell, v))
                }
            }
        });
        Ok(conditions
            && match self.filter {
                Some(filter) => {
                    (filter.reads().iter()).all(|f| slots.get(*f).is_some_and(Option::is_some))
                        && filter.matches_fields(|field| slot(slots, field))?
                }
                None => true,
            })
    }

    /// Each candidate uses one slot per declared field, including empty slots.
    pub(super) fn projection_bytes(&self, rows: usize) -> ChargedBytes {
        let bytes = self
            .layout
            .slots
            .len()
            .saturating_mul(size_of::<Option<worth_authz::DisclosedField>>());
        ChargedBytes::new(usize_to_u64(rows.saturating_mul(bytes)))
    }

    /// The disclosed diff already excludes hidden changes. Charge it once,
    /// including removals, before projecting the surviving rows in a batch.
    pub(crate) fn changed_rows(
        &self,
        ids: &[EntityId],
        work: &Work,
    ) -> Result<Vec<(RowRef, Slots)>, Error> {
        work.charge(usize_to_u64(ids.len()), self.projection_bytes(ids.len()))?;
        disclose_fields(&self.view, self.selection(), ids)
    }

    pub(crate) fn selection(&self) -> (&EntityLayout, &[usize]) {
        (self.layout, &self.reads)
    }

    /// The aspects of every field read of each row.
    pub(crate) fn footprint(&self) -> &WatchFootprint {
        &self.footprint
    }

    /// Clears from the read row `slots` the fields read only for the
    /// caller, so the row is the one the query itself shows.
    pub(crate) fn show(&self, slots: &mut Slots) {
        for field in &self.unshown {
            if let Some(slot) = slots.get_mut(*field) {
                *slot = None;
            }
        }
    }

    /// Where the call's candidate rows are read: the plan's choice. A
    /// query requiring an index refuses a call none narrows.
    pub(super) fn source(&self) -> Result<RowSource, Error> {
        if self.decl.requires_index() && !self.access.narrows() {
            return Err(worth_query_decl::Error::QueryRequiresIndex {
                query: self.decl.name(),
            }
            .into());
        }
        RowSource::of(self.core, self.layout, &self.access)
    }

    /// Every row the query reads before its conditions: an index's
    /// candidates when one narrows the call, else every row.
    pub(crate) fn candidates(
        &self,
        work: &Work,
    ) -> Result<(Vec<(RowRef, Slots)>, QueryPlan), Error> {
        let source = self.source()?;
        let rows = match &source {
            RowSource::Spatial { predicate, .. } => {
                let rows = crate::disclose::candidates(&self.view, predicate, &self.aspects()?)?;
                work.charge(usize_to_u64(rows.len()), self.projection_bytes(rows.len()))?;
                Some(rows)
            }
            RowSource::Listed { keys, .. } if self.access.narrows() => match keys.ranges(None) {
                Some(ranges) => {
                    let scan = OrderedScan {
                        index: keys.aspect,
                        ranges: &ranges,
                        reverse: false,
                        after: None,
                        limit: None,
                        aspects: &self.aspects()?,
                        bytes: self.projection_bytes(1),
                    };
                    (self.view.scan_ordered(&scan, work)?).map(OrderedRows::into_rows)
                }
                None => None,
            },
            RowSource::Listed { .. } | RowSource::Table => None,
        };
        if let Some(rows) = rows {
            return Ok((decode(self.selection(), rows)?, source.plan()));
        }
        let charge = Some((work, self.projection_bytes(1)));
        let rows = disclose_scan(&self.view, self.selection(), None, charge)?;
        Ok((rows, QueryPlan::Scan))
    }

    /// The aspects of the fields read of each row, in field order.
    pub(crate) fn aspects(&self) -> Result<Vec<SchemaAspectId>, Error> {
        (self.reads.iter())
            .map(|field| self.layout.aspect_of(*field))
            .collect()
    }
}
