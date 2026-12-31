//! A page for a consumer that is shown no row handles. A minted handle
//! derives from the branch clock and the home's count of transactions,
//! which commits the reader may not see also move. Handle order would
//! therefore tell it of them, both in a row's place and in which of the
//! rows tied at the limit the page holds. Such a page breaks ties by what
//! the consumer was already shown.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use worth_authz::{DisclosedField, RowOrder, SortDirection, SortKey};
use worth_id::{EntityId, TableId};
use worth_query_decl::lowering::QueryDecl;

use super::{slot, Paging, QueryPage, QueryPlan};
use crate::disclose::{DisclosedEntity, Slots};

/// Stands in for every row's handle, so only declared keys compare.
const NO_HANDLE: EntityId = EntityId::new(TableId::new(0), 0, 0);

type Found = (SortKey, (EntityId, Slots));

/// Where a row stands among those alike under the declared keys.
enum Place {
    Held(usize),
    /// Its selected values.
    New(SortKey),
}

impl Paging {
    /// The first page of the admitted rows `prefix` lists in the query's
    /// order. Rows alike under its declared keys keep the order `held`
    /// shows them in, then newcomers follow by the values `decl` selects.
    /// Only newcomers alike in those too stand in handle order: nothing
    /// tells the consumer them apart until one of them changes. Cursors
    /// resume in handle order, so this page has none.
    pub(crate) fn arrived<E>(
        &self,
        decl: &QueryDecl,
        held: &[(EntityId, Slots)],
        prefix: impl Fn(usize) -> Vec<Found>,
        plan: QueryPlan,
    ) -> QueryPage<E> {
        let places: BTreeMap<EntityId, usize> = (held.iter().enumerate())
            .map(|(at, (entity, _))| (*entity, at))
            .collect();
        let found = self.through_ties(prefix);
        let width = found.first().map_or(0, |(_, (_, slots))| slots.len());
        let shown = shown_values(decl, width);
        let mut rows: Vec<_> = (found.into_iter())
            .map(|(_, (entity, slots))| {
                let place = match places.get(&entity) {
                    Some(at) => Place::Held(*at),
                    None => Place::New(shown_key(&shown, &slots)),
                };
                (self.key(NO_HANDLE, &slots), place, (entity, slots))
            })
            .collect();
        rows.sort_by(|(left, was, _), (right, other, _)| {
            (self.order.compare_keys(left, right)).then_with(|| match (was, other) {
                (Place::Held(was), Place::Held(other)) => was.cmp(other),
                (Place::New(was), Place::New(other)) => shown.compare_keys(was, other),
                (Place::Held(_), Place::New(_)) => Ordering::Less,
                (Place::New(_), Place::Held(_)) => Ordering::Greater,
            })
        });
        rows.truncate(self.limit);
        let rows = (rows.into_iter())
            .map(|(.., (entity, slots))| DisclosedEntity::new(entity, slots))
            .collect();
        QueryPage {
            rows,
            next: None,
            plan,
        }
    }

    /// The first page's rows and every further row tied with its last. The
    /// listing doubles only while that tie runs on.
    fn through_ties(&self, prefix: impl Fn(usize) -> Vec<Found>) -> Vec<Found> {
        let mut listed = self.limit.saturating_add(1);
        loop {
            let found = prefix(listed);
            let declared = |(_, (_, slots)): &Found| self.key(NO_HANDLE, slots);
            let tied = match (found.get(self.limit - 1), found.last()) {
                (Some(cut), Some(last)) => declared(cut) == declared(last),
                _ => false,
            };
            if found.len() < listed || !tied {
                return found;
            }
            listed = listed.saturating_mul(2);
        }
    }
}

/// Orders rows by the fields `decl` selects, or by all `width` of them.
fn shown_values(decl: &QueryDecl, width: usize) -> RowOrder {
    let by = |order: RowOrder, field| order.then_by(field, SortDirection::Ascending);
    match decl.selected() {
        [] => (0..width).fold(RowOrder::new(), by),
        selected => (selected.iter().map(|field| field.index())).fold(RowOrder::new(), by),
    }
}

/// A row's place among `shown` values. Every field without one reads
/// alike, whether it is absent, sealed or withheld.
fn shown_key(shown: &RowOrder, slots: &Slots) -> SortKey {
    shown.key(NO_HANDLE, |field| {
        slot(slots, field).filter(|field| DisclosedField::value(field).is_some())
    })
}
