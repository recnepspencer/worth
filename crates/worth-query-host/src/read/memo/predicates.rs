//! A predicate depends on its disclosed matches even when it found none.
//! Recheck changed projections on both sides, never replay the index or page.
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use worth_query_decl::{
    Declares, EndRef, EntityRef, FieldType, Index, IndexProbe, PairProducer, Query, QueryParam,
    WorthEntity, WorthIndex, WorthPairProducer, WorthQuery, WorthRow,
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
use crate::schema::{EntityLayout, Predicate};

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Probe<'a> {
    Spatial(&'static str, &'a FieldSelection),
    Query(&'static str, &'a FieldSelection),
}

impl<P> Confined<'_, P> {
    #[inline]
    pub fn settled<I: WorthIndex<On: worth_query_decl::WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.inner.settled::<I>(probe)
    }

    #[inline]
    pub fn pairs_of<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.inner.pairs_of::<W>(end)
    }

    #[inline]
    pub fn pairs_of_right<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Right>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.inner.pairs_of_right::<W>(end)
    }

    #[inline]
    pub fn pairs_of_within<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.inner.pairs_of_within::<W>(end, clearance)
    }

    /// Canonical pairs with both ends in the same disclosed spatial
    /// selection. Use `IndexProbe::overlapping_in` for a partitioned index.
    #[inline]
    pub fn settled_pairs_in<W: WorthPairProducer>(
        &self,
        probe: &IndexProbe,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.inner.settled_pairs_in::<W>(probe, clearance)
    }

    /// The first page of a declared query. A row or relation reading
    /// must opt in with [`Reading::with_queries`](super::Reading::with_queries).
    #[inline]
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query::<Q>(query)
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
        self.inner.query_after::<Q>(query, cursor)
    }

    /// Return all disclosed matches in query order under one release fence.
    #[inline]
    pub fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.inner.query_all::<Q>(query)
    }

    /// Probe with [`IndexProbe::overlapping`] or [`IndexProbe::overlapping_in`]. Returns the
    /// same disclosed rows in entity order as [`crate::PinnedSnapshot::probe`].
    #[inline]
    pub fn probe<I: WorthIndex>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: WorthEntity,
    {
        self.inner.probe::<I>(probe)
    }

    /// IDs in a disclosed spatial window. Only the box and partition
    /// columns participate in the probe, including when it finds no rows.
    #[inline]
    pub fn probe_ids<I: WorthIndex<On: WorthEntity>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Error>
    where
        P: Declares<Index, I>,
    {
        self.inner.probe_ids::<I>(probe)
    }
}

impl super::ConfinedCore<'_> {
    fn settled<I: WorthIndex<On: worth_query_decl::WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error> {
        self.call.read(|| {
            self.admit_query(I::INDEX.on())?;
            let name = I::INDEX.name();
            let pin = self.snapshot.pinned()?;
            let lowered = &pin.core.lowered;
            let part = crate::read::Partition::of(lowered, name, probe)?;
            let mut routes = super::dependencies::page_routes(lowered, part.by)?;
            let answer = pin.read(|view| part.page(view, None, &mut routes));
            self.track_settled(
                &answer,
                Read::Coverage {
                    producer: part.by.producer,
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

    fn pairs_of<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
    ) -> Result<SettledPage<W::Row>, Error> {
        self.paired::<W>(PairsOf::new::<W>(Side::Left, end.to_value()?, None))
    }

    fn pairs_of_right<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Right>,
    ) -> Result<SettledPage<W::Row>, Error> {
        self.paired::<W>(PairsOf::new::<W>(Side::Right, end.to_value()?, None))
    }

    fn pairs_of_within<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error> {
        let end = end.to_value()?;
        self.paired::<W>(PairsOf::new::<W>(Side::Left, end, Some(clearance)))
    }

    fn settled_pairs_in<W: WorthPairProducer>(
        &self,
        probe: &IndexProbe,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error> {
        self.call.read(|| {
            let name = W::PAIRS.left.name();
            let operands = super::record::spatial_operands(name, probe)?;
            let asked = PairsOf::window::<W>(probe, clearance)?;
            let lowered = &self.snapshot.pinned()?.core.lowered;
            let index = lowered.index(name)?;
            let layout = lowered.layout(index.table)?;
            let keys = index
                .plan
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
            self.admit_query(W::Row::ROW_NAME)?;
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

    fn track_settled<R: worth_query_decl::WorthSettledRow>(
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

    fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error> {
        self.run_query(query, Window::First)
    }

    fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error> {
        self.run_query(query, Window::After(cursor))
    }

    fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error> {
        self.run_query(query, Window::All).map(QueryPage::into_rows)
    }

    fn run_query<Q: WorthQuery>(
        &self,
        query: Q,
        window: Window<'_>,
    ) -> Result<QueryPage<Q::From>, Error> {
        self.call.read(|| {
            let pinned = self.snapshot.pinned()?;
            let row = query::registered::<Q>(&pinned.core)?.name;
            self.admit_source(row, self.queries || self.rows.is_none())?;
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

    fn probe<I: WorthIndex>(&self, probe: &IndexProbe) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        I::On: WorthEntity,
    {
        self.call.read(|| {
            let name = I::INDEX.name();
            let lowered = &self.snapshot.pinned()?.core.lowered;
            let index = lowered.index(name)?;
            let layout = lowered.layout(index.table)?;
            layout.admit_row_type::<I::On>()?;
            self.admit_query(layout.name)?;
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
        probe: &IndexProbe,
    ) -> Result<Vec<EntityRef<I::On>>, Error> {
        self.call.read(|| {
            let name = I::INDEX.name();
            let pinned = self.snapshot.pinned()?;
            let index = pinned.core.lowered.index(name)?;
            let layout = pinned.core.lowered.layout(index.table)?;
            layout.admit_row_type::<I::On>()?;
            self.admit_source(layout.name, self.queries || self.rows.is_none())?;
            let fields = index
                .plan
                .membership_columns()
                .ok_or(Error::Undeclared { name })?;
            self.admit_fields(layout.name, &fields)?;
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

type Operands = Vec<(bool, Vec<Value>)>;

fn parameters(bytes: &[u8]) -> Result<Vec<QueryParam>, Error> {
    let encoded: Operands = decode_admitted(bytes, DecodeBudget::STORED)?;
    Ok(encoded
        .into_iter()
        .map(|(membership, mut values)| {
            if membership {
                QueryParam::In(values)
            } else {
                QueryParam::Scalar(values.pop())
            }
        })
        .collect())
}

pub(super) fn valid(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    old: &ReadView,
    predicates: BTreeMap<Probe<'_>, Vec<&[u8]>>,
) -> Result<bool, Error> {
    if predicates.is_empty() {
        return Ok(true);
    }
    let core = &pinned.core;
    let page = core.config.engine.memo_policy().diff_page_size();
    let views = [old, disclosure.view.as_ref()];
    for (selector, operands) in predicates {
        let unchanged = match selector {
            Probe::Spatial(name, projection) => {
                let index = core.lowered.index(name)?;
                let Some(fields) = index.plan.membership_columns() else {
                    return Ok(false);
                };
                let layout = core.lowered.layout(index.table)?;
                let watch = layout
                    .slots
                    .iter()
                    .filter(|s| match projection {
                        FieldSelection::Whole => true,
                        FieldSelection::Fields(aspects) => aspects.contains(&s.aspect),
                    })
                    .fold(WatchFootprint::new(), |w, slot| {
                        w.with(layout.table, slot.aspect)
                    });
                let regions = operands
                    .into_iter()
                    .map(|bytes| {
                        let probe = if fields.len() == 2 {
                            let (key, area) = decode_admitted(bytes, DecodeBudget::STORED)?;
                            IndexProbe::OverlapsIn(key, area)
                        } else {
                            IndexProbe::Overlaps(decode_admitted(bytes, DecodeBudget::STORED)?)
                        };
                        Predicate::new(name, index.plan, &probe)
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                unaffected(views, page, &watch, (layout, &fields), |row| {
                    regions.iter().any(|region| row.matches(region))
                })?
            }
            Probe::Query(name, _) => {
                let (decl, _) = core.lowered.registered_query(&core.program, name)?;
                let matchers = operands
                    .into_iter()
                    .map(|bytes| {
                        Matcher::on_view(
                            core,
                            decl,
                            &parameters(bytes)?,
                            query::Serves::Page(&[]),
                            (disclosure.posture, disclosure.view.clone()),
                        )
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                let Some(first) = matchers.first() else {
                    continue;
                };
                // All bindings of this query read the same fields. If a filter
                // now fails, let the producer handle that refusal on a miss.
                unaffected(views, page, first.footprint(), first.selection(), |row| {
                    matchers
                        .iter()
                        .any(|m| !matches!(m.admits(row.slots()), Ok(false)))
                })?
            }
        };
        if !unchanged {
            return Ok(false);
        }
    }
    Ok(true)
}

fn unaffected(
    [old, new]: [&ReadView; 2],
    page: std::num::NonZeroUsize,
    watch: &WatchFootprint,
    selection: (&EntityLayout, &[usize]),
    matches: impl Fn(&DisclosedEntity<()>) -> bool,
) -> Result<bool, Error> {
    let mut unaffected = true;
    new.changed_row_pages(old, watch, page.get(), |ids| {
        for view in [old, new] {
            for (row, slots) in disclose_fields(view, selection, &ids)? {
                if matches(&DisclosedEntity::new(row.entity(), slots)) {
                    unaffected = false;
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
        Ok::<_, Error>(ControlFlow::Continue(()))
    })?;
    Ok(unaffected)
}
