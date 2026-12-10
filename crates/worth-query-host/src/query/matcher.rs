//! Which rows a declared query admits: its authority, its parameters'
//! conditions and its declared filter, judged once per call and then row
//! by row, so a page, a live page and a live fold admit exactly the same
//! rows.

use worth_authz::{DisclosedRow, GrantTarget, RowFilter};
use worth_id::EntityId;
use worth_query_decl::{CompareOp, QueryAuthority, QueryDecl};
use worth_relational::Select;
use worth_value::Value;

use super::{slot, Condition, QueryPlan};
use crate::disclose::{disclose_row, slots_of, Pinned, Slots};
use crate::schema::{EntityLayout, IndexPlan};
use crate::Error;

/// One call's admission of rows.
pub(crate) struct Matcher<'p> {
    pub(crate) decl: &'p QueryDecl,
    pub(crate) layout: &'p EntityLayout,
    conditions: Vec<Condition>,
    filter: Option<&'p RowFilter>,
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
        let core = &*pinned.core;
        let decl = (core.program.parts().queries.iter())
            .find(|query| query.name() == called.name())
            .ok_or(Error::Undeclared {
                name: called.name(),
            })?;
        authorize(pinned, decl.authority())?;
        let layout = core.lowered.query_layout(&core.program, decl)?;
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
            conditions,
            filter: core.program.query_filter(decl.name()),
        })
    }

    /// Whether the disclosed `row` satisfies every condition and the
    /// declared filter; a filter reading a field the reader is not
    /// disclosed never admits the row.
    pub(crate) fn admits(&self, row: &DisclosedRow, slots: &Slots) -> Result<bool, Error> {
        let conditions = (self.conditions.iter())
            .all(|(field, op, value)| op.admits(slot(slots, *field), value));
        Ok(conditions
            && match self.filter {
                Some(filter) => {
                    (filter.reads().iter()).all(|f| slots.get(*f).is_some_and(Option::is_some))
                        && filter.matches(row)?
                }
                None => true,
            })
    }

    /// Row `entity` as the reader observes it, when it exists, is visible
    /// and is admitted.
    pub(crate) fn row(&self, pinned: &Pinned, entity: EntityId) -> Result<Option<Slots>, Error> {
        match disclose_row(&*pinned.view()?, self.layout, entity)? {
            Some((row, slots)) if self.admits(&row, &slots)? => Ok(Some(slots)),
            Some(_) | None => Ok(None),
        }
    }

    /// The rows the query reads before its conditions: an ordered index's
    /// candidates when one is driven by the parameters, else every row.
    pub(crate) fn candidates(
        &self,
        pinned: &Pinned,
    ) -> Result<(Vec<(DisclosedRow, Slots)>, QueryPlan), Error> {
        candidates(pinned, self.layout, &self.conditions)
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
    layout: &EntityLayout,
    conditions: &[Condition],
) -> Result<(Vec<(DisclosedRow, Slots)>, QueryPlan), Error> {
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
        for entity in view.ordered(layout.row, usize::from(first), low, high)? {
            rows.extend(disclose_row(view, layout, entity)?);
        }
        return Ok((rows, QueryPlan::Ordered { index: name }));
    }
    let page = view.select(&Select::new(layout.row).page(usize::MAX - 1, None))?;
    let rows = (page.into_rows().into_iter())
        .map(|row| slots_of(view, layout, &row).map(|slots| (row, slots)))
        .collect::<Result<_, _>>()?;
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
