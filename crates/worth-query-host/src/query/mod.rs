//! Declared queries, ranked search and index probes. An ordered index
//! with open keys can narrow by equality, membership, range or prefix.
//! The matcher checks all conditions after disclosure and the page
//! reports the access path that supplied its candidates.

mod cursor;
mod matcher;
mod search;

use worth_authz::{DisclosedField, PageCursor, RowOrder, SortDirection, SortKey};
use worth_id::EntityId;
use worth_query_decl::{QueryDecl, QueryParam, WorthQuery};
use worth_value::encode_column;

pub use cursor::Cursor;
pub(crate) use matcher::{footprint, Matcher, Serves};
pub(crate) use search::search;
pub use search::Ranked;

use self::cursor::Binding;
use crate::disclose::{again, disclose_rows, DisclosedEntity, Pinned, Slots};
use crate::home::Core;
use crate::schema::EntityLayout;
use crate::Error;

/// Rows per page when a query declares no limit.
const DEFAULT_LIMIT: usize = 100;

/// The access path a query ran on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryPlan {
    /// The ordered index name, or the first query requiring this unique-key probe.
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

    /// A live reset delivers the whole page. Keep the cursor and plan,
    /// but let no delivered field share storage with the retained page.
    pub(crate) fn detached(mut self) -> Self {
        for row in &mut self.rows {
            for field in row.slots_mut().iter_mut().flatten() {
                *field = field.detached();
            }
        }
        self
    }

    /// The cursor of the next page; `None` on the last page.
    pub fn next(&self) -> Option<&Cursor> {
        self.next.as_ref()
    }

    pub fn plan(&self) -> QueryPlan {
        self.plan
    }
}

/// The layout of the entity the query registered under `Q`'s name reads,
/// with `Q::From` admitted as that entity. Every typed door evaluates the
/// registered query, by name, and types its rows, field references and
/// footprints as `Q::From`, so each asks this before it evaluates, reads
/// or records anything: a query borrowing a registered name reads a
/// registered entity's rows only as that entity.
pub(crate) fn registered<Q: WorthQuery>(core: &Core) -> Result<&EntityLayout, Error> {
    let (_, layout) = core
        .lowered
        .registered_query(&core.program, Q::QUERY.name())?;
    layout.admit_row_type::<Q::From>()?;
    Ok(layout)
}

/// One call of a declared query, made only by [`QueryCall::of`].
pub(crate) struct QueryCall<'q> {
    decl: &'q QueryDecl,
    params: Vec<QueryParam>,
    after: Option<&'q Cursor>,
}

impl<'q> QueryCall<'q> {
    pub(crate) fn params(&self) -> &[QueryParam] {
        &self.params
    }

    /// The call `query` makes, after [`registered`] admits `Q`.
    pub(crate) fn of<Q: WorthQuery>(
        core: &Core,
        query: Q,
        after: Option<&'q Cursor>,
    ) -> Result<Self, Error> {
        registered::<Q>(core)?;
        let params = query.into_params()?;
        Ok(QueryCall {
            decl: &Q::QUERY,
            params,
            after,
        })
    }
}

pub(crate) fn run<E>(pinned: &Pinned, call: QueryCall<'_>) -> Result<QueryPage<E>, Error> {
    again(|| {
        let matcher = Matcher::new(pinned, call.decl, &call.params)?;
        pinned.release_after(&matcher.view, || page(pinned, &call, &matcher, call.after))
    })
}

/// Consume authenticated continuations under one observation. A failed
/// release discards the entire drain before retrying under fresh authority.
pub(crate) fn all<E>(
    pinned: &Pinned,
    call: QueryCall<'_>,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    again(|| {
        let matcher = Matcher::new(pinned, call.decl, &call.params)?;
        pinned.release_after(&matcher.view, || {
            let mut rows = Vec::new();
            let mut after = None;
            loop {
                let part = page(pinned, &call, &matcher, after.as_ref())?;
                rows.extend(part.rows);
                let Some(next) = part.next else {
                    return Ok(rows);
                };
                after = Some(next);
            }
        })
    })
}

fn page<E>(
    pinned: &Pinned,
    call: &QueryCall<'_>,
    matcher: &Matcher<'_>,
    after: Option<&Cursor>,
) -> Result<QueryPage<E>, Error> {
    let paging = Paging::new(pinned, matcher.decl, &call.params)?;
    let secret = pinned.core.config.cursor_secret();
    let after = after
        .map(|presented| cursor::verify(secret, &paging.binding, &paging.order, presented))
        .transpose()?;
    let (rows, plan) = matcher.candidates(None)?;
    let mut found = Vec::with_capacity(rows.len().min(paging.limit));
    for (row, slots) in rows {
        if matcher.admits(&slots)? {
            found.push((paging.key(row.entity(), &slots), (row.entity(), slots)));
        }
    }
    paging.page(pinned, (found, after.as_ref()), plan)
}

/// How one call of a query orders its admitted rows into a page, and binds
/// the cursor of the next.
pub(crate) struct Paging {
    order: RowOrder,
    binding: Binding,
    limit: usize,
}

impl Paging {
    pub(crate) fn new(
        pinned: &Pinned,
        decl: &QueryDecl,
        params: &[QueryParam],
    ) -> Result<Self, Error> {
        let keys = order_keys(decl);
        Ok(Self {
            binding: binding(pinned, decl, params, &keys)?,
            order: order(decl),
            limit: (decl.row_limit())
                .map_or(DEFAULT_LIMIT, worth_id::u32_to_usize)
                .max(1),
        })
    }

    /// Rows on one page.
    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    /// The position of `entity`, disclosed as `slots`, in the query's order.
    pub(crate) fn key(&self, entity: EntityId, slots: &Slots) -> SortKey {
        self.order.key(entity, |field| slot(slots, field))
    }

    /// The page of the `found` rows (by position) that follow `after`, with
    /// the cursor of the next page when more follow.
    pub(crate) fn page<E>(
        &self,
        pinned: &Pinned,
        (found, after): (Vec<(SortKey, (EntityId, Slots))>, Option<&PageCursor>),
        plan: QueryPlan,
    ) -> Result<QueryPage<E>, Error> {
        let page = self.order.page_keyed(found, self.limit, after)?;
        let secret = pinned.core.config.cursor_secret();
        let next = (page.next())
            .map(|next| cursor::issue(secret, &self.binding, next))
            .transpose()?;
        let rows = (page.into_rows().into_iter())
            .map(|(entity, slots)| DisclosedEntity::new(entity, slots))
            .collect();
        Ok(QueryPage { rows, next, plan })
    }
}

/// The keys `decl` orders its rows by, most significant first.
fn order_keys(decl: &QueryDecl) -> Vec<(usize, SortDirection)> {
    (decl.order_decls().iter())
        .map(|key| (key.field().index(), key.direction()))
        .collect()
}

/// The order `decl` ranks its rows in.
pub(crate) fn order(decl: &QueryDecl) -> RowOrder {
    (order_keys(decl).into_iter()).fold(RowOrder::new(), |order, (field, direction)| {
        order.then_by(field, direction)
    })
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
    params: &[QueryParam],
    order: &[(usize, SortDirection)],
) -> Result<Binding, Error> {
    let mut encoded = Vec::new();
    for param in params {
        match param {
            QueryParam::Scalar(Some(value)) => {
                encoded.extend_from_slice(encode_column(value)?.as_bytes())
            }
            QueryParam::Scalar(None) => encoded.push(0xFF),
            QueryParam::In(values) => {
                encoded.push(0xFE);
                encoded.extend_from_slice(&worth_id::usize_to_u64(values.len()).to_le_bytes());
                for value in values {
                    encoded.extend_from_slice(encode_column(value)?.as_bytes());
                }
            }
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
    let branch = pinned.branch().get().to_le_bytes();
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
    view: &worth_relational::ReadView,
    layout: &EntityLayout,
    ids: &[EntityId],
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    Ok(disclose_rows(view, layout, ids)?
        .into_iter()
        .map(|(row, slots)| DisclosedEntity::new(row.entity(), slots))
        .collect())
}
