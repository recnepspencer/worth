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

use std::ops::Bound;

use worth_authz::{RowFilter, RowRef};
use worth_id::EntityId;
use worth_query_decl::{CompareOp, QueryAuthority, QueryDecl};
use worth_relational::WatchFootprint;
use worth_value::Value;

use super::{slot, Condition, QueryPlan};
use crate::disclose::{disclose_fields, Pinned, Slots};
use crate::home::Core;
use crate::schema::{EntityLayout, IndexPlan};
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
/// layout of its entity, the fields a call serving `serves` reads of each
/// row, ascending, and those of them read only for the caller, ascending.
fn reads<'c>(
    core: &'c Core,
    called: &QueryDecl,
    serves: Serves<'_>,
) -> Result<(&'c QueryDecl, &'c EntityLayout, Vec<usize>, Vec<usize>), Error> {
    let decl = (core.program.parts().queries.iter())
        .find(|query| query.name() == called.name())
        .ok_or(Error::Undeclared {
            name: called.name(),
        })?;
    let layout = core.lowered.query_layout(&core.program, decl)?;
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
    params: &[Option<Value>],
    serves: Serves<'_>,
) -> Result<WatchFootprint, Error> {
    let (decl, layout, fields, _) = reads(core, called, serves)?;
    let footprint = watching(layout, &fields)?;
    // Only a bound equality is necessary for admission. The spine checks
    // the actual aspect policy and ordered index before registering it.
    if let ([param], [Some(Value::Int(key))]) = (decl.param_decls(), params)
        && param.op() == CompareOp::Eq
    {
        return Ok(footprint.with_int_equality(layout.aspect_of(param.field().index())?, *key));
    }
    Ok(footprint)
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
        params: &[Option<Value>],
    ) -> Result<Self, Error> {
        Self::reading(pinned, called, params, Serves::Page(&[]))
    }

    /// [`Matcher::new`] for a call serving `serves`; the caller's fields
    /// are cleared by [`Matcher::show`] unless the query reads them itself.
    pub(crate) fn reading(
        pinned: &'p Pinned,
        called: &QueryDecl,
        params: &[Option<Value>],
        serves: Serves<'_>,
    ) -> Result<Self, Error> {
        let core = &*pinned.core;
        let (decl, layout, reads, unshown) = reads(core, called, serves)?;
        authorize(pinned, decl.authority())?;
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
    Ok(pinned.view()?.require_on_branch(ability)?)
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
        let Some(range) = range_on(usize::from(first), conditions) else {
            continue;
        };
        let mut rows = Vec::new();
        let aspect = layout.aspect_of(usize::from(first))?;
        let bounds = (range.0.as_ref(), range.1.as_ref());
        for entity in view.ordered(aspect, 0, bounds)? {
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

/// The range of `field`'s values the conditions confine every admitted
/// row to, when one of them bounds it on either side: an equality on
/// both, an order comparison on its side, a prefix from the prefix to the
/// first text past every text it begins. Every admitted row lies in it;
/// the conditions still decide each row.
fn range_on(field: usize, conditions: &[Condition]) -> Option<(Bound<Value>, Bound<Value>)> {
    let mut range = (Bound::Unbounded, Bound::Unbounded);
    for (_, op, value) in conditions.iter().filter(|(f, _, _)| *f == field) {
        let (low, high) = match op {
            CompareOp::Eq => (Bound::Included(value), Bound::Included(value)),
            CompareOp::Gt => (Bound::Excluded(value), Bound::Unbounded),
            CompareOp::Ge => (Bound::Included(value), Bound::Unbounded),
            CompareOp::Lt => (Bound::Unbounded, Bound::Excluded(value)),
            CompareOp::Le => (Bound::Unbounded, Bound::Included(value)),
            CompareOp::StartsWith => (Bound::Included(value), Bound::Unbounded),
            CompareOp::Ne => continue,
        };
        if let Bound::Unbounded = range.0 {
            range.0 = low.cloned();
        }
        if let Bound::Unbounded = range.1 {
            range.1 = match (op, value) {
                (CompareOp::StartsWith, Value::Text(prefix)) => past_prefix(prefix),
                _ => high.cloned(),
            };
        }
    }
    match range {
        (Bound::Unbounded, Bound::Unbounded) => None,
        bounded => Some(bounded),
    }
}

/// The least text past every text that begins with `prefix`: the prefix
/// with its last character that has a successor moved to it, the rest
/// dropped; unbounded when no character has one (every one is
/// `char::MAX`), so every text from the prefix on begins with it.
fn past_prefix(prefix: &str) -> Bound<Value> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let next =
            (u32::from(last).saturating_add(1)..=u32::from(char::MAX)).find_map(char::from_u32);
        if let Some(next) = next {
            chars.push(next);
            return Bound::Excluded(Value::text(chars.into_iter().collect::<String>()));
        }
    }
    Bound::Unbounded
}
