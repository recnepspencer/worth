//! Hits and coverage are disclosed and released under one fence.
use super::coverage::{corrupt, coverage};
use super::{Gap, PinnedSnapshot, PreviewSnapshot};
use crate::{
    disclose::{candidates, decode, Slots},
    schema::{IndexPlan, Lowered, Predicate, Settling},
    DisclosedEntity, Error, IndexProbe,
};
use worth_id::EntityId;
use worth_query_decl::{
    Declares, Disclosed, FieldRef, FieldType, Index, SettledRef, WorthIndex, WorthSettledRow,
};
use worth_relational::ReadView;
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

impl<P> PinnedSnapshot<P> {
    pub fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        let pin = self.pinned()?;
        let name = I::INDEX.name();
        let index = pin.core.lowered.index(name)?;
        let layout = pin.core.lowered.layout(index.table)?;
        let lowered = &pin.core.lowered;
        let (by, side, key) =
            partitioned(lowered, name, probe)?.ok_or(Error::Undeclared { name })?;
        let predicate = Predicate::new(name, index.plan, probe)?;
        let fields = layout.field_aspects();
        let every: Vec<_> = (0..layout.slots.len()).collect();
        pin.read(|view| {
            let hits = decode((layout, &every), candidates(view, &predicate, &fields)?)?;
            let rows = hits.into_iter().filter_map(|(row, slots)| {
                let id = row.entity();
                let row = DisclosedEntity::<()>::new(id, slots);
                row.matches(&predicate).then(|| (id, row.slots().clone()))
            });
            let gaps = coverage(view, lowered, (by.table, &[side], key))?;
            SettledPage::disclosed(view, by, rows.collect(), gaps)
        })
    }
}

impl<P> PreviewSnapshot<'_, P> {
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
