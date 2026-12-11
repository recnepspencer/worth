//! Which rows a declared query admits and which of their fields it reads:
//! its authority, its parameters' conditions and its declared filter,
//! judged once per call and then row by row, so a page, a live page and a
//! live fold admit exactly the same rows. The fields read are the ones it
//! selects (every field when it selects none) and every field it compares,
//! filters or orders by; no other field of a row is read, and a live
//! query watches exactly their aspects. A field read only for a live fold
//! is never shown on the query's rows.

use worth_authz::{GrantTarget, RowFilter, RowRef};
use worth_id::EntityId;
use worth_query_decl::{CompareOp, QueryAuthority, QueryDecl};
use worth_relational::WatchFootprint;
use worth_value::Value;

use super::{slot, Condition, QueryPlan};
use crate::disclose::{disclose_fields, Pinned, Slots};
use crate::home::Core;
use crate::schema::{EntityLayout, IndexPlan};
use crate::Error;

/// One call's admission of rows.
pub(crate) struct Matcher<'p> {
    pub(crate) decl: &'p QueryDecl,
    pub(crate) layout: &'p EntityLayout,
    /// The fields read of each row, ascending.
    reads: Vec<usize>,
    /// The fields read only for the caller, which the query does not show.
    unshown: Vec<usize>,
    /// The aspects of the fields read.
    footprint: WatchFootprint,
    conditions: Vec<Condition>,
    filter: Option<&'p RowFilter>,
}

/// The program's declaration of the query named as `called`, with the
/// layout of its entity and the fields it reads of each row, ascending.
fn reads<'c>(
    core: &'c Core,
    called: &QueryDecl,
) -> Result<(&'c QueryDecl, &'c EntityLayout, Vec<usize>), Error> {
    let decl = (core.program.parts().queries.iter())
        .find(|query| query.name() == called.name())
        .ok_or(Error::Undeclared {
            name: called.name(),
        })?;
    let layout = core.lowered.query_layout(&core.program, decl)?;
    let mut fields: Vec<usize> = match decl.selected() {
        [] => (0..layout.slots.len()).collect(),
        selected => selected.iter().map(|field| field.index()).collect(),
    };
    fields.extend(decl.param_decls().iter().map(|p| p.field().index()));
    fields.extend(decl.order_decls().iter().map(|o| o.field().index()));
    let filter = core.program.query_filter(decl.name());
    fields.extend(filter.map(RowFilter::reads).unwrap_or_default());
    fields.sort_unstable();
    fields.dedup();
    Ok((decl, layout, fields))
}

/// The footprint a live run of the query named as `called` watches: the
/// aspect of every field it reads of its entity's rows, and of `also`.
pub(crate) fn footprint(
    core: &Core,
    called: &QueryDecl,
    also: &[usize],
) -> Result<WatchFootprint, Error> {
    let (_, layout, fields) = reads(core, called)?;
    watching(layout, fields.iter().chain(also))
}

/// The footprint watching `fields` of `layout`'s rows.
fn watching<'f>(
    layout: &EntityLayout,
    fields: impl IntoIterator<Item = &'f usize>,
) -> Result<WatchFootprint, Error> {
    (fields.into_iter()).try_fold(WatchFootprint::new(), |footprint, field| {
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
        params: &[Option<Value>],
    ) -> Result<Self, Error> {
        Self::reading(pinned, called, params, &[])
    }

    /// [`Matcher::new`], also reading fields `also` of each row, which
    /// [`Matcher::show`] then clears unless the query reads them itself.
    pub(crate) fn reading(
        pinned: &'p Pinned,
        called: &QueryDecl,
        params: &[Option<Value>],
        also: &[usize],
    ) -> Result<Self, Error> {
        let core = &*pinned.core;
        let (decl, layout, mut reads) = reads(core, called)?;
        authorize(pinned, decl.authority())?;
        let mut unshown: Vec<usize> = (also.iter().copied())
            .filter(|field| reads.binary_search(field).is_err())
            .collect();
        unshown.sort_unstable();
        unshown.dedup();
        reads.extend(&unshown);
        reads.sort_unstable();
        let footprint = watching(layout, &reads)?;
        let conditions = (decl.param_decls().iter().zip(params))
            .filter_map(|(param, value)| {
                value
                    .clone()
                    .map(|value| (param.field().index(), param.op(), value))
            })
            .collect();
        Ok(Self {
            decl,
            layout,
            reads,
            unshown,
            footprint,
            conditions,
            filter: core.program.query_filter(decl.name()),
        })
    }

    /// Whether the disclosed row `slots` satisfies every condition and the
    /// declared filter; a filter reading a field the reader is not
    /// disclosed never admits the row.
    pub(crate) fn admits(&self, slots: &Slots) -> Result<bool, Error> {
        let conditions = (self.conditions.iter())
            .all(|(field, op, value)| op.admits(slot(slots, *field), value));
        Ok(conditions
            && match self.filter {
                Some(filter) => {
                    (filter.reads().iter()).all(|f| slots.get(*f).is_some_and(Option::is_some))
                        && filter.matches_fields(|field| slot(slots, field))?
                }
                None => true,
            })
    }

    /// Row `entity` as the reader observes it, with the row it is
    /// disclosed on, when it exists, is visible and is admitted.
    pub(crate) fn row(
        &self,
        pinned: &Pinned,
        entity: EntityId,
    ) -> Result<Option<(RowRef, Slots)>, Error> {
        match disclose_fields(&*pinned.view()?, (self.layout, &self.reads), entity)? {
            Some((row, slots)) if self.admits(&slots)? => Ok(Some((row, slots))),
            Some(_) | None => Ok(None),
        }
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

    /// The rows the query reads before its conditions: an ordered index's
    /// candidates when one is driven by the parameters, else every row.
    pub(crate) fn candidates(
        &self,
        pinned: &Pinned,
    ) -> Result<(Vec<(RowRef, Slots)>, QueryPlan), Error> {
        candidates(pinned, (self.layout, &self.reads), &self.conditions)
    }
}

/// Refuses a call the declared authority does not admit: a query that
/// requires an ability runs only for a caller holding it on the branch it
/// reads, before any row is scanned or projected (DX-040).
fn authorize(pinned: &Pinned, authority: Option<QueryAuthority>) -> Result<(), Error> {
    let Some(QueryAuthority::Requires(ability)) = authority else {
        return Ok(());
    };
    match pinned.view()?.allows_on_branch(ability)? {
        true => Ok(()),
        false => Err(worth_authz::Error::MissingRight {
            principal: pinned.reader.principal(),
            ability,
            target: GrantTarget::Branch(pinned.view()?.branch()),
        }
        .into()),
    }
}

/// The rows a query reads before its conditions: an ordered index's
/// candidates when one is driven by the parameters, else every row.
fn candidates(
    pinned: &Pinned,
    (layout, reads): (&EntityLayout, &[usize]),
    conditions: &[Condition],
) -> Result<(Vec<(RowRef, Slots)>, QueryPlan), Error> {
    let view = &*pinned.view()?;
    for (name, index) in pinned.core.lowered.indexes_on(layout.table) {
        let IndexPlan::Ordered { fields } = index.plan else {
            continue;
        };
        let Some(&first) = fields.first() else {
            continue;
        };
        let Some((low, high)) = range_on(usize::from(first), conditions) else {
            continue;
        };
        let mut rows = Vec::new();
        let aspect = layout.aspect_of(usize::from(first))?;
        for entity in view.ordered(aspect, 0, low, high)? {
            rows.extend(disclose_fields(view, (layout, reads), entity)?);
        }
        return Ok((rows, QueryPlan::Ordered { index: name }));
    }
    let mut rows = Vec::new();
    for entity in view.entities(layout.table, None)? {
        rows.extend(disclose_fields(view, (layout, reads), entity)?);
    }
    Ok((rows, QueryPlan::Scan))
}

/// The closed range the conditions pin `field` to, if any.
fn range_on(field: usize, conditions: &[Condition]) -> Option<(&Value, &Value)> {
    let on = |ops: &[CompareOp]| {
        conditions
            .iter()
            .find(|(f, op, _)| *f == field && ops.contains(op))
            .map(|(_, _, v)| v)
    };
    if let Some(value) = on(&[CompareOp::Eq]) {
        return Some((value, value));
    }
    Some((
        on(&[CompareOp::Ge, CompareOp::Gt])?,
        on(&[CompareOp::Le, CompareOp::Lt])?,
    ))
}
