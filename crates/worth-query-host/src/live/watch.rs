//! Recorded computation on a display offer. Installation and release are
//! separate so an abandoned renderer turn never acknowledges a value.
use super::{Accepted, Changes, DisplayFrame, DisplayFrames, Offer};
use crate::{Error, Reads, Session, Shown};
use worth_query_decl::lowering::ProgramScope;
use worth_relational::{FieldSelection, RecordedRead, RecordedReads, WatchFootprint};
use worth_value::Timestamp;

/// A stable, disclosed refusal. Raw error payloads never become watch values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct WatchRefusal {
    pub code: &'static str,
}

/// One turn of a recorded watch. Pending carries the next clock wake, if any.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Live<T> {
    Value(T),
    Refused(WatchRefusal),
    Pending(Option<Timestamp>),
    Withdrawn,
}

type Evaluate<T> = dyn Fn(&Shown<()>) -> Result<(Result<T, Error>, Option<Vec<std::sync::Arc<RecordedReads>>>), Error>
    + Send
    + Sync;

/// Follows the session's branch and purpose, remembering only the last
/// delivered value and its dependencies.
pub struct Watch<T> {
    display: DisplayFrames<()>,
    evaluate: Box<Evaluate<T>>,
    held: Option<T>,
    installed: WatchFootprint,
    withdrawal_due: bool,
    revision: u64,
    sampled: bool,
}

/// The candidate stays private until acceptance rechecks the release fence.
/// Dropping this turn leaves the watch owed.
#[must_use]
pub struct WatchFrame<'a, T> {
    watch: &'a mut Watch<T>,
    turn: Turn<T>,
}

enum Delivery<T> {
    Done(Live<T>),
    Retry { disclosed: bool },
}

enum Turn<T> {
    Quiet,
    Withdrawn,
    Candidate(Offer<()>, Result<T, Error>, WatchFootprint),
}

impl<P: ProgramScope> Session<P> {
    /// Compute from recorded reads at one time sample. The callback may be
    /// retried and must have no side effects or independent data sources.
    pub fn watch_sample<T: Clone + Eq + 'static>(
        &self,
        evaluate: impl Fn(&Reads<'_, P, worth_query_decl::lowering::Transition>, Timestamp) -> Result<T, Error>
            + Send
            + Sync
            + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Watch<T>, Error> {
        let watch = Watch::follow(self.changes()?, true, move |shown| {
            shown
                .pin()
                .inner
                .sampled(|read| evaluate(read, shown.as_of()))
        })?;
        watch.display.changes.cursor.rouse(wake)?;
        Ok(watch)
    }

    pub fn watch<Q: crate::Read<P>>(&self, query: Q) -> Result<Watch<Q::Output>, Error>
    where
        Q::Output: Clone + Eq,
    {
        Watch::open::<P, Q>(self.changes()?, query)
    }
}
impl<T: Clone + Eq + 'static> Watch<T> {
    pub(super) fn open<P: ProgramScope, Q: crate::Read<P, Output = T>>(
        changes: Changes,
        query: Q,
    ) -> Result<Self, Error> {
        Self::follow(changes, false, move |shown| {
            let mut reads = Vec::new();
            let result = shown
                .pin()
                .inner
                .evaluate::<P, Q>(&query, false, Some(&mut reads));
            let value = match result {
                Ok(answer) => Ok(answer.value),
                Err(refusal) => Err(Error::from(refusal)),
            };
            let covered = (!reads.is_empty()).then_some(reads);
            Ok((value, covered))
        })
    }

    fn follow(
        changes: Changes,
        sampled: bool,
        evaluate: impl Fn(
                &Shown<()>,
            )
                -> Result<(Result<T, Error>, Option<Vec<std::sync::Arc<RecordedReads>>>), Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<Watch<T>, Error> {
        let mut display = DisplayFrames::new(changes);
        display.changes.cursor.narrow(WatchFootprint::new())?;
        Ok(Watch {
            display,
            evaluate: Box::new(evaluate),
            held: None,
            installed: WatchFootprint::new(),
            withdrawal_due: false,
            revision: 0,
            sampled,
        })
    }
}

fn denied(error: &Error) -> bool {
    matches!(
        worth_query_runtime::error_inner(error),
        worth_query_runtime::ErrorInner::Authz(_)
            | worth_query_runtime::ErrorInner::ReleaseUnavailable
    )
}

impl<T: Clone + Eq> Watch<T> {
    pub fn on_dirty(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        self.display.changes.cursor.rouse(wake)
    }
    pub fn delivery(&self) -> Result<super::LiveDelivery, Error> {
        self.display.changes.cursor.delivery(None)
    }
    pub fn close(self) {
        drop(self)
    }
    /// Counts released value changes and refusals on this handle only.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Arm the host's clock for the earliest authority or validity boundary.
    pub fn next_wake(&self) -> Result<Option<Timestamp>, Error> {
        self.display.next_wake()
    }

    /// Evaluate, leaving the final handoff to the renderer.
    pub fn frames(&mut self) -> Result<WatchFrame<'_, T>, Error> {
        let turn = match self.evaluate_turn() {
            Err(ref e) if denied(e) => Turn::Withdrawn,
            other => other?,
        };
        // Display withdrawal clears the offered pin immediately. Preserve the
        // notification if the renderer abandons this turn before acceptance.
        self.withdrawal_due = matches!(turn, Turn::Withdrawn);
        Ok(WatchFrame { watch: self, turn })
    }

    pub fn poll(&mut self) -> Result<Live<T>, Error> {
        self.frames()?.accept()
    }

    fn evaluate_turn(&mut self) -> Result<Turn<T>, Error> {
        if self.withdrawal_due {
            return Ok(Turn::Withdrawn);
        }
        let offer = match self.display.offer(false)? {
            DisplayFrame::Withdrawn => return Ok(Turn::Withdrawn),
            DisplayFrame::Quiet | DisplayFrame::Pending { .. } => return Ok(Turn::Quiet),
            DisplayFrame::Offered(offer) => offer,
        };
        let (answer, reads) = (self.evaluate)(offer.shown())?;
        let next = match reads {
            Some(reads) => {
                let mut next = WatchFootprint::new();
                for observed in reads {
                    next = footprint(offer.shown(), &observed, next)?;
                }
                next
            }
            None => WatchFootprint::broad(),
        };
        Ok(Turn::Candidate(offer, answer, next))
    }

    fn withdraw(&mut self) -> Live<T> {
        self.withdrawal_due = false;
        self.display.withdraw();
        self.held = None;
        Live::Withdrawn
    }

    fn deliver(&mut self, turn: Turn<T>) -> Result<Delivery<T>, Error> {
        let (offer, answer, next) = match turn {
            Turn::Quiet => {
                if self.display.withdrawn()? {
                    return Ok(Delivery::Done(self.withdraw()));
                }
                if self.display.changes.cursor.owed().any() {
                    return Ok(Delivery::Retry { disclosed: true });
                }
                return Ok(Delivery::Done(Live::Pending(self.next_wake()?)));
            }
            Turn::Withdrawn => return Ok(Delivery::Done(self.withdraw())),
            Turn::Candidate(offer, answer, next) => (offer, answer, next),
        };
        // Run user Eq and Clone before the fence, never after it.
        let keep = answer
            .as_ref()
            .ok()
            .and_then(|value| super::relation_fold::replacement(self.held.as_ref(), value, false));
        let cursor = &mut self.display.changes.cursor;
        // Each replacement is atomic under Home's publication lock. Until
        // validation, either the old or the candidate route must cause a wake.
        let both = self.installed.union(&next);
        let retire = both != next;
        let gap = !cursor.registered(&both)?;
        if gap {
            cursor.narrow(both)?;
        }
        let current = cursor
            .core()
            .open_view(cursor.branch(), cursor.reader(), None)?;
        // If the union already covered evaluation, every disclosed change is
        // queued for display.accept. Retrying on a raw position alone in that
        // case would let continuous hidden writes starve a disclosed answer.
        if current.view.branch_head()?.0 != *offer.shown().head().position() && gap {
            // A newly read row could have changed before it was registered.
            // Invalidate the dropped-offer identity, even without a wake.
            if self.display.withdrawn()? {
                return Ok(Delivery::Done(self.withdraw()));
            }
            let disclosed = !self.display.holds(&offer);
            self.display.renew();
            return Ok(Delivery::Retry { disclosed });
        }
        if retire {
            cursor.narrow(next.clone())?;
        }
        let expired = !self.sampled && !offer.shown().is_current()?;
        match self.display.accept(offer)? {
            Accepted::Withdrawn => return Ok(Delivery::Done(self.withdraw())),
            Accepted::Superseded => return Ok(Delivery::Retry { disclosed: true }),
            Accepted::Shown => self.installed = next,
        }
        if expired {
            self.held = None;
            return Ok(Delivery::Done(Live::Withdrawn));
        }
        Ok(Delivery::Done(match answer {
            Ok(value) if keep.is_some() => {
                self.held = keep;
                Live::Value(value)
            }
            Ok(_) => Live::Pending(self.next_wake()?),
            Err(error) => {
                self.held = None;
                Live::Refused(WatchRefusal { code: error.code() })
            }
        }))
    }
}

impl<T: Clone + Eq> WatchFrame<'_, T> {
    /// Last accepted revision. A dropped turn never advances it.
    pub fn revision(&self) -> u64 {
        self.watch.revision()
    }
    /// Release exactly one answer. A stale evaluation is retried from a
    /// fresh offer. Sustained contention yields an immediate clock wake.
    pub fn accept(self) -> Result<Live<T>, Error> {
        let Self { watch, turn } = self;
        let finish = |watch: &mut Watch<T>| {
            let mut spent = false;
            let mut candidate = turn;
            loop {
                match watch.deliver(candidate)? {
                    Delivery::Done(answer) => return Ok(answer),
                    Delivery::Retry { disclosed } => {
                        let Some(next) = worth_query_runtime::watch_retry(spent, disclosed) else {
                            return Ok(Live::Pending(Some(
                                watch.display.changes.cursor.core().now()?,
                            )));
                        };
                        spent = next;
                        candidate = watch.evaluate_turn()?;
                    }
                }
            }
        };
        match finish(watch) {
            Err(ref e) if denied(e) => Ok(watch.withdraw()),
            Err(error) => {
                // A failed validation may already have installed the union.
                // Never reuse a pin sampled before that installation.
                watch.display.renew();
                Err(error)
            }
            Ok(result) => {
                if !matches!(result, Live::Pending(_)) {
                    watch.revision = watch.revision.saturating_add(1);
                }
                Ok(result)
            }
        }
    }
}

fn footprint(
    shown: &Shown<()>,
    reads: &RecordedReads,
    mut watch: WatchFootprint,
) -> Result<WatchFootprint, Error> {
    use RecordedRead as Read;
    let pin = shown.pin().pinned()?;
    let view = pin.origin();
    let mut areas = std::collections::BTreeMap::<_, Option<worth_relational::Selector>>::new();
    for read in reads.reads() {
        watch = match read {
            Read::Row { row, aspects } => watch.row(view, *row, aspects.clone()),
            Read::Output { row, aspect, .. } => {
                watch.row(view, *row, FieldSelection::Fields([*aspect].into()))
            }
            Read::Neighbours {
                relation,
                owner,
                incoming,
                ..
            } => watch.relation(view, *relation, Some((*owner, *incoming)))?,
            Read::NeighbourBatch {
                relation,
                sources,
                incoming,
                ..
            } => {
                for &owner in sources {
                    watch = watch.relation(view, *relation, Some((owner, *incoming)))?;
                }
                watch
            }
            Read::Relation { relation } => watch.relation(view, *relation, None)?,
            Read::Query { table, .. } | Read::Index { table, .. } | Read::Table { table, .. } => {
                watch = watch.table(*table);
                for slot in pin.core.lowered.layout(*table)?.field_slots() {
                    watch = watch.with(*table, slot.aspect());
                }
                if let Read::Table { outputs, .. } = read {
                    for &aspect in outputs {
                        watch = watch.with(*table, aspect);
                    }
                }
                watch
            }
            Read::Asked { .. } => watch,
            Read::Witness { subject, table, .. } => watch.witness(*subject, *table),
            Read::Group {
                table,
                aspect,
                owner,
                key,
            } => watch.group(*table, *aspect, *owner, key),
            Read::Area {
                table,
                aspect,
                partition,
                corners,
                ..
            } => {
                let selector = worth_relational::Selector::Area {
                    aspect: *aspect,
                    partition: (!partition.is_empty()).then(|| partition.clone()),
                    corners: Box::new(*corners),
                };
                areas
                    .entry(*table)
                    .and_modify(|prior| {
                        if prior.as_ref() != Some(&selector) {
                            *prior = None;
                        }
                    })
                    .or_insert(Some(selector));
                watch
            }
            Read::Pairs { routes, .. } => routes.watch(view, watch, false)?,
            Read::Coverage {
                partition, routes, ..
            } => routes.watch(view, watch, partition.is_none())?,
            Read::Resolution(..) | Read::HeldName(_) | Read::Lineage(..) => {
                watch.watch_name(view, read)?
            }
        };
    }
    for (table, selector) in areas {
        let narrow = !watch.watches_table(table);
        watch = watch.table(table);
        for slot in pin.core.lowered.layout(table)?.field_slots() {
            watch = watch.with(table, slot.aspect());
        }
        if narrow && let Some(selector) = selector {
            watch = watch.select(table, selector);
        }
    }
    Ok(watch)
}
