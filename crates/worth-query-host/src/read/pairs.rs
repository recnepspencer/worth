//! Settled pairs by one of their ends.
use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::lowering::RawIndexProbe;

use worth_authz::DisclosedField;
use worth_id::EntityId;
use worth_query_decl::lowering::{FieldType, WorthIndex, WorthPairProducer, WorthSettledRow};
use worth_query_decl::WorthBinaryValue;
use worth_relational::{PageRoutes, ReadView};
use worth_value::Value;

use super::coverage::{corrupt, coverage_for, Gap};
use super::SettledPage;
use crate::disclose::{disclose_fields, disclose_rows, Slots};
use crate::Error;
use worth_query_settle::{bounds, grown, Lowered, Settling};

pub(crate) use worth_query_runtime::PairQuery;

/// Which end a reader names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Side {
    Left,
    Right,
}

#[derive(WorthBinaryValue)]
#[worth(name = "worth.settled.selection")]
#[repr(u8)]
enum Selection {
    End(EntityId) = 0,
    Window(Option<Value>, Value) = 1,
}

/// A single end or a spatial self-join.
#[derive(WorthBinaryValue)]
#[worth(name = "worth.settled.pairs_of")]
pub(crate) struct PairsOf {
    either: bool,
    right: bool,
    selection: Selection,
    /// The clearance asked for, as bits.
    within: Option<u64>,
}

pub(crate) fn spatial_selection<'a>(
    name: &'static str,
    probe: &'a RawIndexProbe,
) -> Result<(Option<&'a Value>, &'a Value), Error> {
    Ok(match probe {
        RawIndexProbe::Overlaps(area) => (None, area),
        RawIndexProbe::OverlapsIn(key, area) => (Some(key), area),
        RawIndexProbe::Exact(_)
        | RawIndexProbe::All(_)
        | RawIndexProbe::Any(_)
        | RawIndexProbe::Range(..)
        | RawIndexProbe::Predecessor { .. }
        | RawIndexProbe::Successor { .. }
        | RawIndexProbe::Stab(_) => {
            return Err(Error::unsupported(name, "expected spatial selection"))
        }
    })
}

impl PairsOf {
    pub(crate) fn from_query<W: WorthPairProducer>(query: PairQuery<W>) -> Result<Self, Error> {
        match query {
            PairQuery::Left(end) => Self::new::<W>(Side::Left, end.to_value()?, None),
            PairQuery::Right(end) => Self::new::<W>(Side::Right, end.to_value()?, None),
            PairQuery::Within { end, clearance } => {
                Self::new::<W>(Side::Left, end.to_value()?, Some(clearance))
            }
            PairQuery::Window { probe, clearance } => {
                let raw = <W::LeftIndex as WorthIndex>::lower_probe(probe)?;
                Self::window::<W>(&raw, clearance)
            }
        }
    }

    pub(crate) fn new<W: WorthPairProducer>(
        side: Side,
        end: Value,
        clearance: Option<f64>,
    ) -> Result<Self, Error> {
        let Value::Entity(end) = end else {
            return Err(corrupt());
        };
        Self::request::<W>(side, Selection::End(end), clearance)
    }

    pub(crate) fn window<W: WorthPairProducer>(
        probe: &RawIndexProbe,
        clearance: f64,
    ) -> Result<Self, Error> {
        let (key, area) = spatial_selection(W::NAME, probe)?;
        let selection = Selection::Window(key.cloned(), area.clone());
        if W::PAIRS.left.name() != W::PAIRS.right.name() {
            return Err(Error::unsupported(W::NAME, "expected a spatial self-join"));
        }
        Self::request::<W>(Side::Left, selection, Some(clearance))
    }

    fn request<W: WorthPairProducer>(
        side: Side,
        selection: Selection,
        clearance: Option<f64>,
    ) -> Result<Self, Error> {
        if let Some(clearance) = clearance {
            let declared = matches!(
                W::PAIRS.left.kind(),
                worth_query_decl::lowering::IndexKind::Spatial { .. }
            );
            // Written so that no NaN passes.
            let settled = clearance >= 0.0 && clearance <= W::PAIRS.pad.unwrap_or_default();
            if !declared || !settled {
                let reason = "a clearance is between zero and the pad the pairs were settled with";
                let (item, reason) = (W::NAME.into(), reason.into());
                return Err(worth_query_decl::Error::InvalidDeclaration { item, reason }.into());
            }
        }
        Ok(Self {
            either: W::PAIRS.joins_itself(),
            right: side == Side::Right,
            selection,
            within: clearance.map(f64::to_bits),
        })
    }

    fn sides(&self) -> &'static [usize] {
        match (self.either, self.right) {
            (true, _) => &[0, 1],
            (false, false) => &[0],
            (false, true) => &[1],
        }
    }

    /// The decided pairs this view shows, and its gaps.
    pub(crate) fn answer(
        &self,
        view: &ReadView,
        lowered: &Lowered,
        by: &Settling,
        routes: &mut PageRoutes,
    ) -> Result<(Vec<(EntityId, Slots)>, Vec<Gap>), Error> {
        let id = match &self.selection {
            Selection::End(id) => *id,
            Selection::Window(key, area) => {
                let probe = match key {
                    Some(key) => RawIndexProbe::OverlapsIn(key.clone(), area.clone()),
                    None => RawIndexProbe::Overlaps(area.clone()),
                };
                return self.selected(view, lowered, by, routes, &probe);
            }
        };
        let end = Value::Entity(id);
        let named = |aspect| view.ordered(aspect, 0, end.clone()..=end.clone());
        let mut ids = BTreeSet::new();
        for &side in self.sides() {
            let aspect = *by.sides().get(side).ok_or_else(corrupt)?;
            routes.posting(aspect, id);
            ids.extend(named(aspect)?);
        }
        let ends = self.sides().iter().map(|&side| (by.table(), side, id));
        let gaps = coverage_for(view, lowered, ends, routes, |row| {
            ids.remove(&row);
        })?;
        let ids: Vec<_> = ids.into_iter().collect();
        let mut rows = Vec::new();
        for (row, slots) in disclose_rows(view, lowered.layout(by.table())?, &ids)? {
            if self.reaches(view, lowered, (by, row.entity()), routes)? {
                routes.row(row.entity());
                rows.push((row.entity(), slots));
            }
        }
        Ok((rows, gaps))
    }

    fn selected(
        &self,
        view: &ReadView,
        lowered: &Lowered,
        by: &Settling,
        routes: &mut PageRoutes,
        probe: &RawIndexProbe,
    ) -> Result<(Vec<(EntityId, Slots)>, Vec<Gap>), Error> {
        let end = by.ends().first().ok_or_else(corrupt)?;
        let index = lowered.index(end.index())?;
        let layout = lowered.layout(end.table())?;
        let predicate = index.predicate(end.index(), probe)?;
        let window = predicate.window().ok_or_else(corrupt)?;
        let clearance = f64::from_bits(self.within.ok_or_else(corrupt)?);
        let fields: Vec<_> = std::iter::once(window.field())
            .chain(window.partition())
            .collect();
        let aspects = fields
            .iter()
            .map(|&i| layout.aspect_of(i))
            .collect::<Result<Vec<_>, _>>()?;
        let candidates = crate::disclose::candidates(view, &predicate, &aspects)?;
        let mut selected = BTreeMap::new();
        for (row, slots) in crate::disclose::decode((layout, &fields), candidates)? {
            let value = |i: usize| slots.get(i)?.as_ref()?.value();
            if window.admits(value) {
                let area = value(window.field())
                    .and_then(|v| bounds(v, window.axes()))
                    .ok_or_else(corrupt)?;
                selected.insert(row.entity(), (area, grown(area, clearance)));
            }
        }
        let mut ids = view.pair_candidates_in(by.sides(), &selected, routes)?;
        let ends = selected
            .keys()
            .flat_map(|&id| [(by.table(), 0, id), (by.table(), 1, id)]);
        let upstream = super::settled::partitioned(lowered, end.index(), probe)?
            .map(|(by, side, key)| (by.table(), side, key));
        let gaps = coverage_for(view, lowered, ends.chain(upstream), routes, |row| {
            ids.remove(&row);
        })?;
        let ids: Vec<_> = ids.into_iter().collect();
        for &id in &ids {
            routes.row(id);
        }
        let rows = disclose_rows(view, lowered.layout(by.table())?, &ids)?;
        Ok((
            rows.into_iter().map(|(r, s)| (r.entity(), s)).collect(),
            gaps,
        ))
    }

    /// Whether the boxes of `pair` meet within the clearance asked for. The
    /// same side grows as when it was settled, so the full pad asks nothing
    /// new.
    fn reaches(
        &self,
        view: &ReadView,
        lowered: &Lowered,
        (by, pair): (&Settling, EntityId),
        routes: &mut PageRoutes,
    ) -> Result<bool, Error> {
        let Some(clearance) = self.within.map(f64::from_bits) else {
            return Ok(true);
        };
        let mut boxes = Vec::new();
        for (&side, end) in by.sides().iter().zip(by.ends()) {
            let cell = view.get(pair, side)?.ok_or_else(corrupt)?;
            let Some(Value::Entity(row)) = cell.field(0).and_then(|field| field.value()) else {
                return Err(corrupt());
            };
            let index = lowered.index(end.index())?;
            let Some((_, field, _, axes)) = index.spatial() else {
                return Err(corrupt());
            };
            let layout = lowered.layout(index.table())?;
            routes.field(*row, layout.aspect_of(field)?);
            let shown = disclose_fields(view, (layout, &[field]), &[*row])?;
            let area = shown.first().and_then(|(_, slots)| slots.get(field));
            let Some(Some(DisclosedField::Value(area))) = area else {
                return Err(corrupt());
            };
            boxes.push(bounds(area, axes).ok_or_else(corrupt)?);
        }
        let [left, right] = boxes.as_slice() else {
            return Err(corrupt());
        };
        let left = grown(*left, clearance);
        Ok(worth_relational::IndexQuery::overlaps(
            (&[], &left),
            (&[], right),
        ))
    }
}

impl crate::read::PinnedCore {
    pub(crate) fn paired<W: WorthPairProducer>(
        &self,
        asked: &PairsOf,
        routes: &mut PageRoutes,
    ) -> Result<SettledPage<W::Row>, Error> {
        let pin = self.pinned()?;
        let lowered = &pin.core.lowered;
        let by = lowered.settling(W::Row::SETTLED.layout().table());
        let by = by.filter(|by| by.producer() == W::NAME);
        let by = by.ok_or(worth_query_runtime::error_from_inner(
            worth_query_runtime::ErrorInner::Undeclared { name: W::NAME },
        ))?;
        pin.read(|view| {
            let (rows, gaps) = asked.answer(view, lowered, by, routes)?;
            SettledPage::disclosed(view, by, rows, gaps)
        })
    }
}
