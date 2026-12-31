//! Declared queries, ranked search and index probes. The program's one
//! access plan for a query picks the index that narrows a call or lists
//! its order; the matcher checks all conditions after disclosure, and the
//! page reports the access path that supplied its candidates.

mod access;
mod arrival;
mod cursor;
mod listing;
mod matcher;
mod search;

use worth_authz::{DisclosedField, PageCursor, RowOrder, SortDirection, SortKey};
use worth_exec::CancellationSource;
use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::lowering::WorthQuery;
use worth_query_decl::{lowering::QueryDecl, lowering::QueryParam};
use worth_value::encode_column;

pub(crate) use access::PageRead;
pub use cursor::Cursor;
pub(crate) use matcher::{footprint, Matcher, Serves};
pub(crate) use search::search;
pub use search::Ranked;

use self::cursor::Binding;
use crate::disclose::{disclose_rows, DisclosedEntity, Slots};
use crate::home::Core;
use crate::home::{again, Pinned};
use crate::Error;
use worth_query_settle::EntityLayout;

/// The access path a query ran on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryPlan {
    /// A closed spatial probe refined against disclosed source boxes.
    Spatial { index: &'static str },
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

/// The portion of the disclosed order requested by the caller.
pub(crate) enum Window<'q> {
    First,
    After(&'q Cursor),
    All,
}

/// One call of a declared query, made only by [`QueryCall::of`].
pub(crate) struct QueryCall<'q> {
    decl: &'q QueryDecl,
    params: Vec<QueryParam>,
    window: Window<'q>,
    pub(crate) limit: Option<std::num::NonZeroUsize>,
}

impl<'q> QueryCall<'q> {
    pub(crate) fn params(&self) -> &[QueryParam] {
        &self.params
    }

    /// The call `query` makes, after [`registered`] admits `Q`.
    pub(crate) fn of<Q: WorthQuery>(
        core: &Core,
        query: Q,
        window: Window<'q>,
    ) -> Result<Self, Error> {
        registered::<Q>(core)?;
        let params = query.into_params()?;
        Ok(QueryCall {
            decl: &Q::QUERY,
            params,
            window,
            limit: None,
        })
    }
}

pub(crate) fn run<E>(pinned: &Pinned, call: QueryCall<'_>) -> Result<QueryPage<E>, Error> {
    run_reading(pinned, call).map(|(page, _)| page)
}

/// [`run`], with what of the branch decided the page and the aspects it
/// read of each row there.
pub(crate) fn run_reading<E>(
    pinned: &Pinned,
    call: QueryCall<'_>,
) -> Result<(QueryPage<E>, (PageRead, Vec<SchemaAspectId>)), Error> {
    again(|| {
        let mut matcher = Matcher::new(pinned, call.decl, &call.params)?;
        let view = matcher.view.clone();
        if let Some(candidates) = view.for_candidates() {
            matcher.view = candidates.into();
        }
        pinned.release_after(&view, || {
            let (page, read) = page(pinned, &call, &matcher)?;
            view.collect_selected(page.rows().iter().map(DisclosedEntity::entity))?;
            Ok((page, (read, matcher.aspects()?)))
        })
    })
}

fn page<E>(
    pinned: &Pinned,
    call: &QueryCall<'_>,
    matcher: &Matcher<'_>,
) -> Result<(QueryPage<E>, PageRead), Error> {
    let mut paging = Paging::new(pinned, matcher.decl, &call.params)?;
    if let Some(limit) = call.limit {
        paging.limit = paging.limit.min(limit.get());
    }
    let after = match call.window {
        Window::First => None,
        Window::After(cursor) => Some(cursor::verify(
            &pinned.core.config.cursor_key,
            &paging.binding,
            &paging.order,
            cursor,
        )?),
        Window::All => {
            // Every candidate is disclosed once and sorted, without a
            // continuation.
            paging.limit = usize::MAX;
            None
        }
    };
    let work = pinned.core.config.engine.worker_pool().issue_root_work(
        pinned.core.config.execution.query_budget(),
        CancellationSource::new().token(),
    );
    let found = matcher.page_rows(&paging, after.as_ref(), &work)?;
    let page = paging.page(pinned, (found.rows, after.as_ref()), found.plan)?;
    Ok((page, found.read))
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
            order: decl.row_order(),
            limit: worth_id::u32_to_usize(
                decl.row_limit()
                    .unwrap_or(pinned.core.config.query.default_page_size.get()),
            )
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

    /// Whether the row at `earlier` comes before the one at `later`.
    fn precedes(&self, earlier: &SortKey, later: &SortKey) -> bool {
        self.order.compare_keys(earlier, later).is_lt()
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
        let secret = &pinned.core.config.cursor_key;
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
    let home = pinned.core.config.engine.id().to_bytes();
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
