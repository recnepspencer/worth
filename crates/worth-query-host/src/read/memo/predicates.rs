//! A predicate depends on its disclosed matches even when it found none.
//! Recheck changed projections on both sides, never replay the index or page.
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use worth_query_decl::{
    Declares, EndRef, FieldType, Index, IndexProbe, PairProducer, Query, QueryParam, WorthEntity,
    WorthIndex, WorthPairProducer, WorthQuery, WorthRow,
};
use worth_relational::{ReadView, WatchFootprint};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};

use super::{keys, Confined, Dependency, Error, MemoDisclosure, Pinned, DIFF_PAGE};
use crate::disclose::{disclose_fields, DisclosedEntity};
use crate::memo::Selector;
use crate::query::{self, Cursor, Matcher, QueryCall, QueryPage, Window};
use crate::read::{
    coverage::coverage,
    pairs::{PairsOf, Side},
    settled::partitioned,
    SettledPage,
};
use crate::schema::{EntityLayout, IndexPlan, Predicate};

impl<P> Confined<'_, P> {
    pub fn settled<I: WorthIndex<On: worth_query_decl::WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.call.read(|| {
            self.admit_query(I::INDEX.on())?;
            let name = I::INDEX.name();
            let answer = self.snapshot.settled::<I>(probe);
            self.track_settled(
                Selector::Spatial(name),
                spatial_operands(name, probe)?,
                answer,
            )
        })
    }

    pub fn pairs_of<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.paired::<W>(PairsOf::new::<W>(Side::Left, end.to_value()?, None))
    }

    pub fn pairs_of_right<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Right>,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        self.paired::<W>(PairsOf::new::<W>(Side::Right, end.to_value()?, None))
    }

    pub fn pairs_of_within<W: WorthPairProducer>(
        &self,
        end: EndRef<W::Left>,
        clearance: f64,
    ) -> Result<SettledPage<W::Row>, Error>
    where
        P: Declares<PairProducer, W>,
    {
        let end = end.to_value()?;
        self.paired::<W>(PairsOf::new::<W>(Side::Left, end, Some(clearance)))
    }

    fn paired<W: WorthPairProducer>(
        &self,
        asked: Result<PairsOf, Error>,
    ) -> Result<SettledPage<W::Row>, Error> {
        self.call.read(|| {
            self.admit_query(W::Row::ROW_NAME)?;
            let asked = asked?;
            self.track_settled(
                Selector::Pairs(W::NAME),
                encode_column(&asked)?.into_vec(),
                self.snapshot.paired::<W>(&asked),
            )
        })
    }

    fn track_settled<R: worth_query_decl::WorthSettledRow>(
        &self,
        selector: Selector,
        operands: Vec<u8>,
        answer: Result<SettledPage<R>, Error>,
    ) -> Result<SettledPage<R>, Error> {
        if let Ok(page) = &answer {
            for row in &page.rows {
                self.record_row(row.row.entity());
            }
        }
        self.track(selector, operands, answer)
    }

    /// The first page of a declared query. A row or relation reading
    /// must opt in with [`Reading::with_queries`](super::Reading::with_queries).
    pub fn query<Q: WorthQuery>(&self, query: Q) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.run_query(query, Window::First)
    }

    /// Continue the same disclosed query after its authenticated cursor.
    /// All pages depend on the same predicate, including the final page.
    pub fn query_after<Q: WorthQuery>(
        &self,
        query: Q,
        cursor: &Cursor,
    ) -> Result<QueryPage<Q::From>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.run_query(query, Window::After(cursor))
    }

    /// Return all disclosed matches in query order under one release fence.
    pub fn query_all<Q: WorthQuery>(&self, query: Q) -> Result<Vec<DisclosedEntity<Q::From>>, Error>
    where
        P: Declares<Query, Q>,
    {
        self.run_query(query, Window::All).map(QueryPage::into_rows)
    }

    fn run_query<Q: WorthQuery>(
        &self,
        query: Q,
        window: Window<'_>,
    ) -> Result<QueryPage<Q::From>, Error> {
        self.call.read(|| {
            let pinned = self.snapshot.pinned()?;
            self.admit_query(query::registered::<Q>(&pinned.core)?.name)?;
            let call = QueryCall::of(&pinned.core, query, window)?;

            let matcher =
                Matcher::reading(pinned, &Q::QUERY, call.params(), query::Serves::Page(&[]))?;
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
            if !self.queries {
                return answer;
            }
            self.track(
                Selector::Query(Q::QUERY.name()),
                encode_column(&params)?.into_vec(),
                answer,
            )
        })
    }

    /// Probe with [`IndexProbe::overlapping`] or [`IndexProbe::overlapping_in`]. Returns the
    /// same disclosed rows in entity order as [`crate::PinnedSnapshot::probe`].
    pub fn probe<I: WorthIndex>(
        &self,
        probe: &IndexProbe,
    ) -> Result<Vec<DisclosedEntity<I::On>>, Error>
    where
        P: Declares<Index, I>,
        I::On: WorthEntity,
    {
        self.call.read(|| {
            let name = I::INDEX.name();
            let lowered = &self.snapshot.pinned()?.core.lowered;
            let index = lowered.index(name)?;
            let layout = lowered.layout(index.table)?;
            layout.admit_row_type::<I::On>()?;
            self.admit_query(layout.name)?;
            let operands = spatial_operands(name, probe)?;
            let answer = self.snapshot.probe::<I>(probe);
            for row in answer.iter().flatten() {
                self.record_row(row.entity());
            }
            if !self.queries {
                return answer;
            }
            self.track(Selector::Spatial(name), operands, answer)
        })
    }

    fn track<T>(
        &self,
        selector: Selector,
        operands: Vec<u8>,
        answer: Result<T, Error>,
    ) -> Result<T, Error> {
        let mut evidence = self.call.evidence.borrow_mut();
        if answer.is_ok() {
            evidence
                .dependencies
                .insert(Dependency::Predicate(selector, operands));
        } else {
            // A handled refusal need not have a valid predicate to replay.
            evidence.incomplete = true;
        }
        answer
    }
}

// Keep the unpartitioned operand in its original single-value format.
fn spatial_operands(name: &'static str, probe: &IndexProbe) -> Result<Vec<u8>, Error> {
    match probe {
        IndexProbe::Overlaps(area) => Ok(encode_column(area)?.into_vec()),
        IndexProbe::OverlapsIn(key, area) => {
            Ok(encode_column(&(key.clone(), area.clone()))?.into_vec())
        }
        IndexProbe::Exact(_)
        | IndexProbe::All(_)
        | IndexProbe::Any(_)
        | IndexProbe::Range(..)
        | IndexProbe::Predecessor { .. }
        | IndexProbe::Successor { .. }
        | IndexProbe::Stab(_) => Err(Error::unsupported(
            name,
            "a confined probe requires a spatial overlap",
        )),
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
    from: worth_id::CommitId,
    predicates: BTreeMap<Selector, Vec<&[u8]>>,
) -> Result<bool, Error> {
    if predicates.is_empty() {
        return Ok(true);
    }
    let Some(old) = keys::previous(pinned, disclosure, from)? else {
        return Ok(false);
    };
    let core = &pinned.core;
    let views = [&old.view, disclosure.view.as_ref()];
    for (selector, operands) in predicates {
        let unchanged = match selector {
            Selector::Spatial(name) => {
                let index = core.lowered.index(name)?;
                let IndexPlan::Spatial {
                    field, partition, ..
                } = index.plan
                else {
                    return Ok(false);
                };
                let layout = core.lowered.layout(index.table)?;
                // Return full rows, but decide membership using both disclosed keys.
                let fields: Vec<_> = std::iter::once(field)
                    .chain(partition.map(|p| p.0))
                    .collect();
                let watch = layout.slots.iter().fold(WatchFootprint::new(), |w, slot| {
                    w.with(layout.table, slot.aspect)
                });
                let probes = operands.into_iter().map(|bytes| {
                    Ok::<_, Error>(if partition.is_some() {
                        let (key, area) = decode_admitted(bytes, DecodeBudget::STORED)?;
                        IndexProbe::OverlapsIn(key, area)
                    } else {
                        IndexProbe::Overlaps(decode_admitted(bytes, DecodeBudget::STORED)?)
                    })
                });
                let probes = probes.collect::<Result<Vec<_>, _>>()?;
                for probe in &probes {
                    if let Some((by, side, key)) = partitioned(&core.lowered, name, probe)? {
                        let [old, new] = views
                            .map(|view| coverage(view, &core.lowered, (by.table, &[side], key)));
                        if old? != new? {
                            return Ok(false);
                        }
                    }
                }
                let regions = probes
                    .iter()
                    .map(|probe| Predicate::new(name, index.plan, probe))
                    .collect::<Result<Vec<_>, Error>>()?;
                unaffected(views, &watch, (layout, &fields), |row| {
                    regions.iter().any(|region| row.matches(region))
                })?
            }
            Selector::Pairs(name) => {
                let mut pairs = core.program.parts().pair_producers.iter();
                let row = pairs.find(|pair| pair.name() == name).map(|pair| pair.row);
                let by = row.and_then(|row| core.lowered.settling(row.layout().table()));
                let Some(by) = by else {
                    return Ok(false);
                };
                let mut same = true;
                for bytes in operands {
                    let asked: PairsOf = decode_admitted(bytes, DecodeBudget::STORED)?;
                    let [old, new] = views.map(|view| asked.answer(view, &core.lowered, by));
                    same = same && old? == new?;
                }
                same
            }
            Selector::Query(name) => {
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
                unaffected(views, first.footprint(), first.selection(), |row| {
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
    watch: &WatchFootprint,
    selection: (&EntityLayout, &[usize]),
    matches: impl Fn(&DisclosedEntity<()>) -> bool,
) -> Result<bool, Error> {
    let mut unaffected = true;
    new.changed_row_pages(old, watch, DIFF_PAGE, |ids| {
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
