//! Hits and coverage are disclosed and released under one fence.
use super::coverage::{corrupt, coverage_for, watched};
use super::Gap;
use crate::{
    disclose::{candidates, decode, disclose_fields, Slots},
    DisclosedEntity, Error,
};
use worth_id::EntityId;
use worth_query_decl::lowering::{RawIndexProbe, SettledRef, WorthIndex, WorthSettledRow};
use worth_query_settle::{EntityLayout, Lowered, Predicate, Settling};
use worth_relational::{ReadView, WatchFootprint};
use worth_value::Value;

/// Disclosed hits together with every visible gap in the requested partition.
/// Even an empty spatial result can have gaps.
#[must_use]
// v2-guard: plain-data
pub struct SettledPage<R: WorthSettledRow> {
    pub rows: Vec<(SettledRef<R>, DisclosedEntity<R>)>,
    pub gaps: Vec<Gap>,
}

impl<R: WorthSettledRow> std::fmt::Debug for SettledPage<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettledPage")
            .field("rows", &self.rows.len())
            .field("gaps", &self.gaps)
            .finish()
    }
}

impl<R: WorthSettledRow> SettledPage<R> {
    pub fn into_parts(self) -> (Vec<(SettledRef<R>, DisclosedEntity<R>)>, Vec<Gap>) {
        (self.rows, self.gaps)
    }

    pub fn complete(self) -> Result<Vec<(SettledRef<R>, DisclosedEntity<R>)>, Self> {
        if self.gaps.is_empty() {
            Ok(self.rows)
        } else {
            Err(self)
        }
    }

    /// The page of `rows` settled `by` one producer, as `view` shows them.
    pub(super) fn disclosed(
        view: &ReadView,
        by: &Settling,
        rows: Vec<(EntityId, Slots)>,
        gaps: Vec<Gap>,
    ) -> Result<Self, Error> {
        let named = *by.sides().first().ok_or_else(corrupt)?;
        let rows = rows.into_iter().map(|(id, slots)| {
            let disclosed = view.get(id, named)?.ok_or_else(corrupt)?;
            Ok::<_, Error>((
                SettledRef::disclosed(&disclosed)?,
                DisclosedEntity::new(id, slots),
            ))
        });
        Ok(Self {
            rows: rows.collect::<Result<_, _>>()?,
            gaps,
        })
    }
}

/// The settled producer and the side of its key a spatial `probe` of index
/// `name` is partitioned by, if its rows are settled ones.
pub(super) fn partitioned<'l>(
    lowered: &'l Lowered,
    name: &'static str,
    probe: &RawIndexProbe,
) -> Result<Option<(&'l Settling, usize, EntityId)>, Error> {
    let index = lowered.index(name)?;
    let Some(by) = lowered.settling(index.table()) else {
        return Ok(None);
    };
    let refused =
        || Error::unsupported(name, "coverage is partitioned by a key of the settled row");
    let (Some((_, _, partition, _)), RawIndexProbe::OverlapsIn(Value::Entity(key), _)) =
        (index.spatial(), probe)
    else {
        return Err(refused());
    };
    let field = partition.ok_or_else(refused)?;
    let field = lowered.layout(index.table())?.aspect_of(field)?;
    let side = by.sides().iter().position(|&side| side == field);
    Ok(Some((by, side.ok_or_else(refused)?, *key)))
}

/// One partition of a settled index, as one probe asks for it.
pub(crate) struct Partition<'l> {
    lowered: &'l Lowered,
    layout: &'l EntityLayout,
    pub(super) by: &'l Settling,
    pub(super) side: usize,
    pub(super) key: EntityId,
    predicate: Predicate,
}

impl<'l> Partition<'l> {
    pub(crate) fn of(
        lowered: &'l Lowered,
        name: &'static str,
        probe: &RawIndexProbe,
    ) -> Result<Self, Error> {
        let index = lowered.index(name)?;
        let (by, side, key) =
            partitioned(lowered, name, probe)?.ok_or(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Undeclared { name },
            ))?;
        Ok(Self {
            lowered,
            layout: lowered.layout(index.table())?,
            by,
            side,
            key,
            predicate: index.predicate(name, probe)?,
        })
    }

    /// The fields read of the settled rows themselves.
    pub(crate) fn rows_watched(&self) -> WatchFootprint {
        self.layout
            .field_slots()
            .fold(WatchFootprint::new(), |watch, slot| {
                watch.with(self.layout.table(), slot.aspect())
            })
    }

    /// What moves a page: settled rows meeting the probed area, and every
    /// row its coverage is decided from. An undecided row has no area, so
    /// routing passes it on whatever the selector says.
    pub(crate) fn watched(&self) -> WatchFootprint {
        let watch = watched(self.lowered, self.layout.table(), self.rows_watched());
        match self.predicate.selector() {
            Some(area) => watch.select(self.layout.table(), area),
            None => watch,
        }
    }

    /// The hits among `rows`, or among every candidate, and all the gaps.
    pub(crate) fn page<R: WorthSettledRow>(
        &self,
        view: &ReadView,
        rows: Option<&[EntityId]>,
        routes: &mut worth_relational::PageRoutes,
    ) -> Result<SettledPage<R>, Error> {
        let every: Vec<_> = (0..self.layout.field_slots().len()).collect();
        let selection = (self.layout, every.as_slice());
        let found = match rows {
            Some(rows) => disclose_fields(view, selection, rows)?,
            None => {
                let fields = self.layout.field_aspects();
                decode(selection, candidates(view, &self.predicate, &fields)?)?
            }
        };
        let hits = found.into_iter().filter_map(|(row, slots)| {
            let id = row.entity();
            let row = DisclosedEntity::<()>::new(id, slots);
            row.matches(&self.predicate)
                .then(|| (id, row.slots().clone()))
        });
        let gaps = coverage_for(
            view,
            self.lowered,
            std::iter::once((self.by.table(), self.side, self.key)),
            routes,
            |_| {},
        )?;
        SettledPage::disclosed(view, self.by, hits.collect(), gaps)
    }
}

impl crate::read::PinnedCore {
    pub(crate) fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<SettledPage<I::On>, Error> {
        let pin = self.pinned()?;
        let partition = Partition::of(&pin.core.lowered, I::INDEX.name(), probe)?;
        pin.read(|view| partition.page(view, None, &mut Default::default()))
    }
}
