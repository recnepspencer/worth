//! Hits and coverage are disclosed and released under one fence.
use super::coverage::{corrupt, coverage, watched};
use super::{Gap, PinnedSnapshot, PreviewSnapshot};
use crate::{
    disclose::{candidates, decode, disclose_fields, Slots},
    schema::{EntityLayout, IndexPlan, Lowered, Predicate, Settling},
    DisclosedEntity, Error,
};
use worth_id::EntityId;
use worth_query_decl::{
    Declares, Disclosed, FieldRef, FieldType, Index, IndexProbe, SettledRef, WorthIndex,
    WorthSettledRow,
};
use worth_relational::{ReadView, WatchFootprint};
use worth_value::Value;

pub struct SettledView<R: WorthSettledRow> {
    id: SettledRef<R>,
    pub(crate) row: DisclosedEntity<R>,
}
impl<R: WorthSettledRow> SettledView<R> {
    pub fn id(&self) -> SettledRef<R> {
        self.id
    }
    pub fn decode(&self) -> Result<R, Error> {
        self.row.decode()
    }
    pub fn value<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<R, T, I>,
    ) -> Result<Disclosed<T>, Error> {
        self.row.value(field)
    }
}
/// Disclosed hits together with every visible gap in the requested partition.
/// Even an empty spatial result can have gaps.
#[must_use]
pub struct SettledPage<R: WorthSettledRow> {
    pub(crate) rows: Vec<SettledView<R>>,
    pub(crate) gaps: Vec<Gap>,
}
pub struct Incomplete<R: WorthSettledRow>(SettledPage<R>);
impl<R: WorthSettledRow> std::fmt::Debug for Incomplete<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Incomplete").field(&self.0.gaps).finish()
    }
}
impl<R: WorthSettledRow> Incomplete<R> {
    pub fn gaps(&self) -> &[Gap] {
        &self.0.gaps
    }
    pub fn into_parts(self) -> (Vec<SettledView<R>>, Vec<Gap>) {
        self.0.into_parts()
    }
}
impl<R: WorthSettledRow> SettledPage<R> {
    /// Only a complete partition can certify that the hits are exhaustive.
    pub fn complete(self) -> Result<Vec<SettledView<R>>, Incomplete<R>> {
        if self.gaps.is_empty() {
            Ok(self.rows)
        } else {
            Err(Incomplete(self))
        }
    }
    pub fn into_parts(self) -> (Vec<SettledView<R>>, Vec<Gap>) {
        (self.rows, self.gaps)
    }
}

impl<R: WorthSettledRow> SettledPage<R> {
    /// The page of `rows` settled `by` one producer, as `view` shows them.
    pub(super) fn disclosed(
        view: &ReadView,
        by: &Settling,
        rows: Vec<(EntityId, Slots)>,
        gaps: Vec<Gap>,
    ) -> Result<Self, Error> {
        let named = *by.sides.first().ok_or_else(corrupt)?;
        let rows = rows.into_iter().map(|(id, slots)| {
            let disclosed = view.get(id, named)?.ok_or_else(corrupt)?;
            Ok::<_, Error>(SettledView {
                id: SettledRef::disclosed(&disclosed)?,
                row: DisclosedEntity::new(id, slots),
            })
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
    probe: &IndexProbe,
) -> Result<Option<(&'l Settling, usize, EntityId)>, Error> {
    let index = lowered.index(name)?;
    let Some(by) = lowered.settling(index.table) else {
        return Ok(None);
    };
    let refused =
        || Error::unsupported(name, "coverage is partitioned by a key of the settled row");
    let (IndexPlan::Spatial { partition, .. }, IndexProbe::OverlapsIn(Value::Entity(key), _)) =
        (index.plan, probe)
    else {
        return Err(refused());
    };
    let (field, _) = partition.ok_or_else(refused)?;
    let field = lowered.layout(index.table)?.aspect_of(field)?;
    let side = by.sides.iter().position(|&side| side == field);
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
        probe: &IndexProbe,
    ) -> Result<Self, Error> {
        let index = lowered.index(name)?;
        let (by, side, key) =
            partitioned(lowered, name, probe)?.ok_or(Error::Undeclared { name })?;
        Ok(Self {
            lowered,
            layout: lowered.layout(index.table)?,
            by,
            side,
            key,
            predicate: Predicate::new(name, index.plan, probe)?,
        })
    }

    /// The fields read of the settled rows themselves.
    pub(crate) fn rows_watched(&self) -> WatchFootprint {
        (self.layout.slots.iter()).fold(WatchFootprint::new(), |watch, slot| {
            watch.with(self.layout.table, slot.aspect)
        })
    }

    /// What moves a page: settled rows meeting the probed area, and every
    /// row its coverage is decided from. An undecided row has no area, so
    /// routing passes it on whatever the selector says.
    pub(crate) fn watched(&self) -> WatchFootprint {
        let watch = watched(self.lowered, self.layout.table, self.rows_watched());
        match self.predicate.selector() {
            Some(area) => watch.select(self.layout.table, area),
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
        let every: Vec<_> = (0..self.layout.slots.len()).collect();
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
        let gaps = coverage(
            view,
            self.lowered,
            (self.by.table, &[self.side], self.key),
            routes,
        )?;
        SettledPage::disclosed(view, self.by, hits.collect(), gaps)
    }
}

impl<P> PinnedSnapshot<P> {
    #[inline]
    pub fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.inner.settled::<I>(probe)
    }
}

impl crate::read::PinnedCore {
    pub(super) fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error> {
        let pin = self.pinned()?;
        let partition = Partition::of(&pin.core.lowered, I::INDEX.name(), probe)?;
        pin.read(|view| partition.page(view, None, &mut Default::default()))
    }
}

impl<P> PreviewSnapshot<'_, P> {
    #[inline]
    pub fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.settled.settled::<I>(probe)
    }
}
