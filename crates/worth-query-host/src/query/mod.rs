//! Declared queries, ranked search and index probes. A query runs on the
//! best declared index its parameters can drive (an ordered index probed
//! by an equality or a closed range on its first field) and falls back to
//! a disclosed scan; either way it returns exactly the rows the reader may
//! see that satisfy every parameter and the declared filter, in the
//! declared order, one keyset page at a time.

mod cursor;
mod search;

use worth_authz::{DisclosedField, DisclosedRow, GrantTarget, RowOrder, SortDirection};
use worth_id::EntityId;
use worth_query_decl::{CompareOp, QueryAuthority, QueryDecl};
use worth_relational::Select;
use worth_value::{encode_column, Value};

pub use cursor::Cursor;
pub(crate) use search::{probe, search};
pub use search::{Probe, Ranked};

use self::cursor::Binding;
use crate::disclose::{disclose_row, slots_of, DisclosedEntity, Pinned, Slots};
use crate::schema::{EntityLayout, IndexPlan};
use crate::Error;

/// Rows per page when a query declares no limit.
const DEFAULT_LIMIT: usize = 100;

/// The access path a query ran on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryPlan {
    /// Candidates came from this declared ordered index.
    Ordered { index: &'static str },
    /// Every visible row of the entity was read.
    Scan,
}

/// One page of a query's rows.
pub struct QueryPage<E> {
    rows: Vec<DisclosedEntity<E>>,
    next: Option<Cursor>,
    plan: QueryPlan,
}

impl<E> QueryPage<E> {
    pub fn rows(&self) -> &[DisclosedEntity<E>] {
        &self.rows
    }

    pub fn into_rows(self) -> Vec<DisclosedEntity<E>> {
        self.rows
    }

    /// The cursor of the next page; `None` on the last page.
    pub fn next(&self) -> Option<&Cursor> {
        self.next.as_ref()
    }

    pub fn plan(&self) -> QueryPlan {
        self.plan
    }
}

/// One call of a declared query.
pub(crate) struct QueryCall<'q> {
    pub(crate) decl: &'q QueryDecl,
    pub(crate) params: Vec<Option<Value>>,
    pub(crate) after: Option<&'q Cursor>,
}

type Condition = (usize, CompareOp, Value);

pub(crate) fn run<E>(pinned: &Pinned, call: QueryCall<'_>) -> Result<QueryPage<E>, Error> {
    let core = &pinned.core;
    let decl = (core.program.parts().queries.iter())
        .find(|query| query.name() == call.decl.name())
        .ok_or(Error::Undeclared {
            name: call.decl.name(),
        })?;
    authorize(pinned, decl.authority())?;
    let layout = core.lowered.query_layout(&core.program, decl)?;
    let conditions: Vec<Condition> = (decl.param_decls().iter().zip(&call.params))
        .filter_map(|(param, value)| {
            value
                .clone()
                .map(|value| (param.field().index(), param.op(), value))
        })
        .collect();
    let keys: Vec<(usize, SortDirection)> = decl
        .order_decls()
        .iter()
        .map(|key| (key.field().index(), key.direction()))
        .collect();
    let order = (keys.iter()).fold(RowOrder::new(), |order, &(field, direction)| {
        order.then_by(field, direction)
    });
    let binding = binding(pinned, decl, &call.params, &keys)?;
    let secret = core.config.cursor_secret();
    let after = (call.after)
        .map(|presented| cursor::verify(secret, &binding, &order, presented))
        .transpose()?;
    let (rows, plan) = candidates(pinned, layout, &conditions)?;
    let filter = core.program.query_filter(decl.name());
    let mut found = Vec::new();
    for (row, slots) in rows {
        let matched = conditions
            .iter()
            .all(|(field, op, value)| op.admits(slot(&slots, *field), value))
            && match filter {
                Some(filter) => {
                    filter
                        .reads()
                        .iter()
                        .all(|f| slots.get(*f).is_some_and(Option::is_some))
                        && filter.matches(&row)?
                }
                None => true,
            };
        if matched {
            let key = order.key(row.row(), |field| slot(&slots, field));
            found.push((key, (row.row().entity(), slots)));
        }
    }
    let limit = decl
        .row_limit()
        .map_or(DEFAULT_LIMIT, worth_id::u32_to_usize)
        .max(1);
    let page = order.page_keyed(found, limit, after.as_ref())?;
    let next = (page.next())
        .map(|next| cursor::issue(secret, &binding, next))
        .transpose()?;
    let rows = (page.into_rows().into_iter())
        .map(|(entity, slots)| DisclosedEntity::new(entity, slots))
        .collect();
    Ok(QueryPage { rows, next, plan })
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

/// The disclosed field `field` of a row's `slots`; the slots are laid
/// out from the row's declared fields, which every condition and order
/// key names, so a field past them reads as absent only in a dead branch.
fn slot(slots: &[Option<DisclosedField>], field: usize) -> Option<&DisclosedField> {
    slots.get(field).and_then(Option::as_ref)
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

fn binding(
    pinned: &Pinned,
    decl: &QueryDecl,
    params: &[Option<Value>],
    order: &[(usize, SortDirection)],
) -> Result<Binding, Error> {
    let mut encoded = Vec::new();
    for param in params {
        match param {
            Some(value) => encoded.extend_from_slice(encode_column(value)?.as_bytes()),
            None => encoded.push(0xFF),
        }
    }
    let ordering: Vec<u8> = (order.iter())
        .flat_map(|(field, direction)| {
            // The whole field index, so no two orders share a binding.
            let index = u64::try_from(*field).unwrap_or(u64::MAX).to_le_bytes();
            index
                .into_iter()
                .chain([u8::from(*direction == SortDirection::Descending)])
        })
        .collect();
    let home = pinned.core.config.home.to_bytes();
    let branch = pinned.view()?.branch().get().to_le_bytes();
    let filter = decl.filter_source().unwrap_or("").as_bytes();
    Ok(Binding::new(&[
        &home,
        &branch,
        decl.name().as_bytes(),
        &encoded,
        filter,
        &ordering,
    ]))
}

pub(crate) fn entities<E>(
    pinned: &Pinned,
    layout: &EntityLayout,
    ids: Vec<EntityId>,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let mut rows = Vec::with_capacity(ids.len());
    for entity in ids {
        if let Some((_, slots)) = disclose_row(&*pinned.view()?, layout, entity)? {
            rows.push(DisclosedEntity::new(entity, slots));
        }
    }
    Ok(rows)
}
