//! A page depends on the postings it probed (even empty), the rows
//! returned and the individual fields used to decide membership and gaps.
use super::*;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(in crate::readings) enum Route {
    Posting(SchemaAspectId, EntityId),
    Row(EntityId),
    Field(EntityId, SchemaAspectId),
}

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct PageRoutes {
    pub(in crate::readings) exact: BTreeSet<Route>,
    // The producer's transitive projection, retained when a session widens.
    pub(in crate::readings) projection: BTreeSet<(TableId, SchemaAspectId)>,
}

impl PageRoutes {
    /// Capture only for a memo. Direct pages use an empty projection.
    pub fn recording(watch: &crate::WatchFootprint) -> Self {
        Self {
            exact: BTreeSet::new(),
            projection: watch.aspects().collect(),
        }
    }

    pub fn posting(&mut self, aspect: SchemaAspectId, key: EntityId) {
        if !self.projection.is_empty() {
            self.exact.insert(Route::Posting(aspect, key));
        }
    }

    pub fn row(&mut self, row: EntityId) {
        if !self.projection.is_empty() {
            self.exact.insert(Route::Row(row));
        }
    }

    pub fn field(&mut self, row: EntityId, aspect: SchemaAspectId) {
        if !self.projection.is_empty() {
            self.exact.insert(Route::Field(row, aspect));
        }
    }

    /// A comparison can leave an answer equal while changing its dependencies
    /// (e.g. another box inside the pad but outside the requested clearance).
    /// Never confirm a span whose installed edges would miss a future change.
    pub fn still_covers<E>(
        &self,
        new: &crate::ReadView,
        check: impl FnOnce(&crate::ReadView, &mut Self) -> Result<bool, E>,
    ) -> Result<bool, E> {
        let mut now = Self {
            exact: BTreeSet::new(),
            projection: self.projection.clone(),
        };
        Ok(check(&new.for_validation(), &mut now)? && now.exact.is_subset(&self.exact))
    }

    pub(super) fn widen(mut self) -> Self {
        self.exact.clear();
        self
    }

    /// Install the same positive and negative postings a memo observes.
    pub fn watch(
        &self,
        view: &crate::ReadView,
        mut watch: crate::WatchFootprint,
        coarse: bool,
    ) -> Result<crate::WatchFootprint, crate::Error> {
        if coarse {
            for &(table, aspect) in &self.projection {
                watch = watch.with(table, aspect);
            }
        } else {
            for route in &self.exact {
                match *route {
                    Route::Posting(aspect, key) => {
                        watch.posting(view.schema().aspect(aspect)?.table(), aspect, key)
                    }
                    Route::Row(row) => watch = watch.row(view, row, FieldSelection::Whole),
                    Route::Field(row, aspect) => {
                        watch = watch.row(view, row, FieldSelection::Fields([aspect].into()))
                    }
                }
            }
        }
        Ok(watch)
    }

    /// After widening, compare the entire disclosed producer projection.
    pub fn unchanged(
        &self,
        old: &crate::ReadView,
        new: &crate::ReadView,
        page: std::num::NonZeroUsize,
    ) -> Result<bool, crate::Error> {
        use std::ops::ControlFlow;
        let watch = self
            .projection
            .iter()
            .fold(crate::WatchFootprint::new(), |watch, &(table, aspect)| {
                watch.with(table, aspect)
            });
        let mut same = true;
        new.for_validation()
            .changed_row_pages(old, &watch, page.get(), |_| {
                same = false;
                Ok::<_, crate::Error>(ControlFlow::Break(()))
            })?;
        Ok(same)
    }

    pub(super) fn bytes(&self) -> usize {
        self.exact.len() * 24 + self.projection.len() * 8
    }

    pub(super) fn route(&self, coarse: bool, mut post: impl FnMut(RowKey)) {
        if coarse {
            for &(table, aspect) in &self.projection {
                post(field(None, table, PRESENCE));
                post(field(None, table, aspect));
            }
            return;
        }
        for route in &self.exact {
            match *route {
                Route::Posting(aspect, key) => post(posting(aspect, key)),
                Route::Row(row) => post(whole(Some(row), row.table())),
                Route::Field(row, aspect) => {
                    post(field(Some(row), row.table(), PRESENCE));
                    post(field(Some(row), row.table(), aspect));
                }
            }
        }
    }
}

// Side and gap aspects are specific to one settled producer and side.
pub(super) fn posting(aspect: SchemaAspectId, key: EntityId) -> RowKey {
    RowKey::new(Scope::Branch, 5, key, aspect)
}

use crate::{Error, IndexQuery, ReadView};
use worth_authz::DisclosedField;
use worth_value::Value;
type Bounds = ([f64; 3], [f64; 3]);
impl ReadView {
    /// Join a disclosed spatial selection against canonical left postings.
    /// Each pair candidate has exactly one left end. The caller subtracts
    /// the gap postings it reads for coverage before disclosing any payload.
    pub fn pair_candidates_in(
        &self,
        sides: &[SchemaAspectId],
        selected: &BTreeMap<EntityId, (Bounds, Bounds)>,
        routes: &mut PageRoutes,
    ) -> Result<BTreeSet<EntityId>, Error> {
        let [left, right] = sides else {
            return Err(Error::Corrupt("pair sides"));
        };
        let mut ids = BTreeSet::new();
        for (&id, (_, grown)) in selected {
            let end = Value::Entity(id);
            routes.posting(*left, id);
            for pair in self.ordered(*left, 0, end.clone()..=end.clone())? {
                let Some(row) = self.get(pair, *right)? else {
                    continue;
                };
                let Some(Value::Entity(other)) = row.field(0).and_then(DisclosedField::value)
                else {
                    continue;
                };
                if let Some((area, _)) = selected.get(other)
                    && IndexQuery::overlaps((&[], grown), (&[], area))
                {
                    ids.insert(pair);
                }
            }
        }
        Ok(ids)
    }
}
