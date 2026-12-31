//! A predicate depends on its disclosed matches even when it found none.
//! Recheck changed projections on both sides, never replay the index or page.
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use worth_query_decl::lowering::{
    Declares, FieldType, Index, PairProducer, Query, WorthEntity, WorthIndex, WorthPairProducer,
    WorthQuery, WorthRow,
};
use worth_query_decl::{
    lowering::EndRef, lowering::QueryParam, lowering::RawIndexProbe, EntityRef,
};
use worth_relational::{FieldSelection, ReadView, RecordedRead as Read, WatchFootprint};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};

use super::{Confined, Error, MemoDisclosure, Pinned};
use crate::disclose::{disclose_fields, DisclosedEntity};
use crate::query::{self, Cursor, Matcher, QueryCall, QueryPage, Window};
use crate::read::{
    pairs::{PairsOf, Side},
    SettledPage,
};
use worth_query_settle::EntityLayout;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Probe<'a> {
    Spatial(&'static str, &'a FieldSelection),
    Query(&'static str, &'a FieldSelection),
}

impl<P, W> Confined<'_, P, W> {
    #[inline]
    pub fn settled<I: WorthIndex<On: worth_query_decl::lowering::WorthSettledRow>>(
        &self,
        probe: impl Into<I::Probe>,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        let raw = I::lower_probe(probe.into())?;
        self.inner.settled::<I>(&raw)
    }

    #[inline]
    pub fn pairs_of<R: WorthPairProducer>(
        &self,
        end: EndRef<R::Left>,
    ) -> Result<SettledPage<R::Row>, Error>
    where
        P: Declares<PairProducer, R>,
    {
        self.inner
            .paired::<R>(PairsOf::new::<R>(Side::Left, end.to_value()?, None))
    }

    #[inline]
    pub fn pairs_of_right<R: WorthPairProducer>(
        &self,
        end: EndRef<R::Right>,
    ) -> Result<SettledPage<R::Row>, Error>
    where
        P: Declares<PairProducer, R>,
    {
        self.inner
            .paired::<R>(PairsOf::new::<R>(Side::Right, end.to_value()?, None))
    }

    #[inline]
    pub fn pairs_of_within<R: WorthPairProducer>(
        &self,
        end: EndRef<R::Left>,
        clearance: f64,
    ) -> Result<SettledPage<R::Row>, Error>
    where
        P: Declares<PairProducer, R>,
    {
        let end = end.to_value()?;
        self.inner
            .paired::<R>(PairsOf::new::<R>(Side::Left, end, Some(clearance)))
    }

    /// Canonical pairs with both ends in the same disclosed spatial selection.
    #[inline]
    pub fn settled_pairs_in<R: WorthPairProducer>(
        &self,
        probe: impl Into<<R::LeftIndex as WorthIndex>::Probe>,
        clearance: f64,
    ) -> Result<SettledPage<R::Row>, Error>
    where
        P: Declares<PairProducer, R>,
    {
        let raw = <R::LeftIndex as WorthIndex>::lower_probe(probe.into())?;
        self.inner.settled_pairs_in::<R>(&raw, clearance)
    }

    /// The first page of a declared query. The answer depends on all its
    /// disclosed matches, including a future first one.
    #[inline]
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.run_query(query, Window::First)
    }

    /// Continue the same disclosed query after its authenticated cursor.
    /// All pages depend on the same predicate, including the final page.
    #[inline]
    pub fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.run_query(query, Window::After(cursor))
    }

    /// Return all disclosed matches in query order under one release fence.
    #[inline]
    pub fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner
            .run_query(query, Window::All)
            .map(QueryPage::into_rows)
    }

    /// Probe a declared spatial index. Returns the
    /// same disclosed rows in entity order as [`crate::SnapshotRead::probe`].
    #[inline]
    pub fn probe<I: WorthIndex>(
        &self,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: WorthEntity,
    {
        let raw = I::lower_probe(probe.into())?;
        self.inner.probe::<I>(&raw)
    }

    /// IDs in a disclosed spatial window. Only the box and partition
    /// columns participate in the probe, including when it finds no rows.
    #[inline]
    pub fn probe_ids<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: impl Into<I::Probe>,
    ) -> Result<Vec<EntityRef<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        let raw = I::lower_probe(probe.into())?;
        self.inner.probe_ids::<I>(&raw)
    }
}

impl super::ConfinedCore<'_> {
    fn settled<I: WorthIndex<On: worth_query_decl::lowering::WorthSettledRow>>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<SettledPage<I::On>, Error> {
        self.call.read(|| {
            self.admit(I::INDEX.on())?;
            let name = I::INDEX.name();
            let pin = self.snapshot.pinned()?;
            let lowered = &pin.core.lowered;
            let part = crate::read::Partition::of(lowered, name, probe)?;
            let mut routes = super::dependencies::page_routes(lowered, part.by)?;
            let answer = pin.read(|view| part.page(view, None, &mut routes));
            self.track_settled(
                &answer,
                Read::Coverage {
                    producer: part.by.producer(),
                    partition: Some((part.side, part.key)),
                    routes,
                },
            );
            let operands = super::record::spatial_operands(name, probe)?;
            self.track(
                Probe::Spatial(name, &FieldSelection::Whole),
                operands,
                answer,
            )
        })
    }

    fn settled_pairs_in<W: WorthPairProducer>(
        &self,
        probe: &RawIndexProbe,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error> {
        self.call.read(|| {
            let name = W::PAIRS.left.name();
            let operands = super::record::spatial_operands(name, probe)?;
            let asked = PairsOf::window::<W>(probe, clearance)?;
            let lowered = &self.snapshot.pinned()?.core.lowered;
            let index = lowered.index(name)?;
            let layout = lowered.layout(index.table())?;
            let keys = index
                .membership_columns()
                .ok_or(Error::Undeclared { name })?
                .into_iter()
                .map(|i| layout.aspect_of(i))
                .collect::<Result<_, _>>()?;
            let answer = self.paired::<W>(Ok(asked));
            self.track(
                Probe::Spatial(name, &FieldSelection::Fields(keys)),
                operands,
                answer,
            )
        })
    }

    fn paired<W: WorthPairProducer>(
        &self,
        asked: Result<PairsOf, Error>,
    ) -> Result<SettledPage<W::Row>, Error> {
        self.call.read(|| {
            self.admit(W::Row::ROW_NAME)?;
            let asked = asked?;
            let lowered = &self.snapshot.pinned()?.core.lowered;
            let mut routes =
                super::dependencies::page_routes(lowered, lowered.settled_by(W::NAME)?)?;
            let answer = self.snapshot.paired::<W>(&asked, &mut routes);
            self.track_settled(
                &answer,
                Read::Pairs {
                    producer: W::NAME,
                    operands: encode_column(&asked)?.into_vec(),
                    routes,
                },
            );
            answer
        })
    }

    fn track_settled<R: worth_query_decl::lowering::WorthSettledRow>(
        &self,
        answer: &Result<SettledPage<R>, Error>,
        read: Read,
    ) {
        if let Ok(page) = answer {
            for row in &page.rows {
                self.record_row(row.row.entity());
            }
            self.call
                .evidence
                .borrow_mut()
                .observe(&self.snapshot.pinned, read);
        } else {
            self.call.evidence.borrow_mut().incomplete = true;
        }
    }

    fn run_query<Q: WorthQuery>(
        &self,
        query: Q,
        window: Window<'_>,
    ) -> Result<QueryPage<Q::From>, Error> {
        self.call.read(|| {
            let pinned = self.snapshot.pinned()?;
            let row = query::registered::<Q>(&pinned.core)?.name();
            let call = QueryCall::of(&pinned.core, query, window)?;

            let matcher =
                Matcher::reading(pinned, &Q::QUERY, call.params(), query::Serves::Page(&[]))?;
            self.admit_fields(row, matcher.selection().1)?;
            let projected = FieldSelection::Fields(matcher.aspects()?.into_iter().collect());
            let params: Vec<_> = call
                .params()
                .iter()
                .map(|param| match param {
                    QueryParam::Scalar(value) => (false, value.iter().cloned().collect()),
                    QueryParam::In(values) => (true, values.clone()),
                })
                .collect();
            let answer = query::run(pinned, call);
            if let Ok(page) = &answer {
                for row in page.rows() {
                    self.record(row.entity(), matcher.selection().1.iter().copied());
                }
            }
            self.track(
                Probe::Query(Q::QUERY.name(), &projected),
                encode_column(&params)?.into_vec(),
                answer,
            )
        })
    }

    fn probe<I: WorthIndex>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        I::On: WorthEntity,
    {
        self.call.read(|| {
            let name = I::INDEX.name();
            let lowered = &self.snapshot.pinned()?.core.lowered;
            let index = lowered.index(name)?;
            let layout = lowered.layout(index.table())?;
            layout.admit_row_type::<I::On>()?;
            self.admit(layout.name())?;
            let operands = super::record::spatial_operands(name, probe)?;
            let answer = self.snapshot.probe::<I>(probe);
            for row in answer.iter().flatten() {
                self.record_row(row.entity());
            }
            self.track(
                Probe::Spatial(name, &FieldSelection::Whole),
                operands,
                answer,
            )
        })
    }

    fn probe_ids<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &RawIndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Error> {
        self.call.read(|| {
            let name = I::INDEX.name();
            let pinned = self.snapshot.pinned()?;
            let index = pinned.core.lowered.index(name)?;
            let layout = pinned.core.lowered.layout(index.table())?;
            layout.admit_row_type::<I::On>()?;
            let fields = index
                .membership_columns()
                .ok_or(Error::Undeclared { name })?;
            self.admit_fields(layout.name(), &fields)?;
            let keys = fields
                .iter()
                .map(|&i| layout.aspect_of(i))
                .collect::<Result<_, _>>()?;
            let operands = super::record::spatial_operands(name, probe)?;
            let answer = crate::disclose::probe::<I::On>(pinned, name, probe, Some(&fields));
            let rows = self.track(
                Probe::Spatial(name, &FieldSelection::Fields(keys)),
                operands,
                answer,
            )?;
            rows.into_iter()
                .map(|row| {
                    self.record(row.entity(), fields.iter().copied());
                    Ok(EntityRef::new(row.entity())?)
                })
                .collect()
        })
    }

    fn track<T>(
        &self,
        selector: Probe<'_>,
        operands: Vec<u8>,
        answer: Result<T, Error>,
    ) -> Result<T, Error> {
        let mut evidence = self.call.evidence.borrow_mut();
        if answer.is_ok() {
            let pinned = self.snapshot.pinned()?;
            if pinned.records() && !evidence.incomplete {
                evidence.incomplete =
                    super::record::predicate(pinned, &mut evidence.session, selector, operands)
                        .is_err();
                evidence.account(pinned);
            }
        } else {
            // A handled refusal need not have a valid predicate to replay.
            evidence.incomplete = true;
        }
        answer
    }
}

mod replay;
pub(super) use replay::valid;
