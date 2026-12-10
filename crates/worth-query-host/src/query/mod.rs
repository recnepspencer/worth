//! Declared queries, ranked search and index probes. A query runs on the
//! best declared index its parameters can drive (an ordered index probed
//! by an equality or a closed range on its first field) and falls back to
//! a disclosed scan; either way it returns exactly the rows the reader may
//! see that satisfy every parameter and the declared filter, in the
//! declared order, one keyset page at a time.

mod cursor;
mod matcher;
mod search;

use worth_authz::{DisclosedField, RowOrder, SortDirection};
use worth_id::EntityId;
use worth_query_decl::{CompareOp, QueryDecl};
use worth_value::{encode_column, Value};

pub use cursor::Cursor;
pub(crate) use matcher::Matcher;
pub(crate) use search::{probe, search};
pub use search::{Probe, Ranked};

use self::cursor::Binding;
use crate::disclose::{disclose_row, DisclosedEntity, Pinned};
use crate::schema::EntityLayout;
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

pub(crate) type Condition = (usize, CompareOp, Value);

pub(crate) fn run<E>(pinned: &Pinned, call: QueryCall<'_>) -> Result<QueryPage<E>, Error> {
    let matcher = Matcher::new(pinned, call.decl, &call.params)?;
    let decl = matcher.decl;
    let keys: Vec<(usize, SortDirection)> = decl
        .order_decls()
        .iter()
        .map(|key| (key.field().index(), key.direction()))
        .collect();
    let order = (keys.iter()).fold(RowOrder::new(), |order, &(field, direction)| {
        order.then_by(field, direction)
    });
    let binding = binding(pinned, decl, &call.params, &keys)?;
    let secret = pinned.core.config.cursor_secret();
    let after = (call.after)
        .map(|presented| cursor::verify(secret, &binding, &order, presented))
        .transpose()?;
    let (rows, plan) = matcher.candidates(pinned)?;
    let mut found = Vec::new();
    for (row, slots) in rows {
        if matcher.admits(&row, &slots)? {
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

/// The disclosed field `field` of a row's `slots`; the slots are laid
/// out from the row's declared fields, which every condition and order
/// key names, so a field past them reads as absent only in a dead branch.
pub(crate) fn slot(slots: &[Option<DisclosedField>], field: usize) -> Option<&DisclosedField> {
    slots.get(field).and_then(Option::as_ref)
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
