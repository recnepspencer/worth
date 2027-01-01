//! One dirty signal per interest. Publication calls listeners outside the
//! registry and writer locks, after checking disclosure at both heads.
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, SchemaAspectId};
use worth_ptree::Interval;
use worth_signal::{DeliveryWindow, DirtySignal, SubscriberId, Wakes};

use super::Home;
use crate::Error;
use worth_relational::{admit, SubscribeOp};
use worth_relational::{AuthorityPosture, Reader, WatchFootprint};

mod authority;
mod disclosures;
mod entry;
mod footprint;
mod interest;
mod posture;
mod range;
mod registration;
mod release;

use disclosures::scope_of;
pub use entry::EntryWatch;
pub use interest::Polled;
use posture::Impact;
pub(crate) use posture::Touched;
pub use registration::{DispatchMeter, LiveDispatch};

use range::FieldRange;
use registration::{BranchRoutes, Destination, Posting};

/// The exact branch and resulting head of one disclosed publication.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitNotice {
    /// The branch whose rows changed.
    pub branch: BranchId,
    /// Its head at this transition, including intermediate heads in a batch.
    pub head: CommitId,
}

enum Listener {
    Entry,
    Changes(Box<(DeliveryWindow<CommitNotice>, SubscriberId)>),
    /// Told that something moved, never what: it retains no notices.
    Dirty {
        signal: DirtySignal,
        /// A publication already owes its wake; the next poll rearms it.
        told: bool,
    },
}

struct Interest {
    range: Option<Box<FieldRange>>,
    // A whole-audience watch never narrows to a query footprint. Alike
    // queries on one watch share theirs.
    footprint: Option<Arc<WatchFootprint>>,
    listener: Listener,
    lagged: u64,
    // Visible placements without rights loss reset row projections without invalidating heads.
    placement_resets: u64,
    widened: bool,
    readopted: bool,
    /// A real authority change permanently invalidates queued output from
    /// this interest, even if a later grant restores the original digest.
    interrupted: bool,
    withdrawn: bool,
}

struct Watch {
    branch: BranchId,
    /// Who observes, for the purpose it reads for.
    reader: Reader,
    /// The opening interest and every query sharing the audience since, in
    /// ascending interest id, which only grows.
    interests: Vec<(u64, Box<Interest>)>,
    /// The audience's posture on the branch as last decided: a move of it
    /// leaves the subscription lagged, so nothing decided under the old
    /// authority is delivered under the new.
    posture: AuthorityPosture,
    inputs: Option<Box<authority::Inputs>>,
}

#[derive(Default)]
pub(crate) struct Live {
    dispatch: DispatchMeter,
    watches: BTreeMap<u64, Watch>,
    /// One id per watch, independent of the number of sibling interests.
    authority: authority::WatchIndex,
    posture_checks: u64,
    next: u64,
    narrowed: u64,
    /// Every interest posts once on its branch, even when sharing a watch.
    ranges: BTreeMap<BranchId, BranchRoutes>,
    records: registration::RecordRoutes,
}

impl Live {
    /// Only readers hold the home open. An entry fence has no delivery
    /// queue or callback and cannot admit a report once closing starts.
    pub(crate) fn len(&self) -> usize {
        self.watches.values().filter(|w| !w.entry_only()).count()
    }
}

/// A live query of one branch for one reader.
pub struct Subscription {
    home: Home,
    id: u64,
    interest: u64,
}

impl Home {
    /// Every change `reader` can observe on `branch`.
    pub fn subscribe(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
    ) -> Result<Subscription, Error> {
        self.watch(
            branch,
            reader.into(),
            None,
            Listener::changes(self.shared.config.delivery.live_capacity),
        )
    }

    /// Only changes to rows whose `Int` `field` of `aspect` is, before or
    /// after, within `low..=high` as `reader` observes it: a field the
    /// reader may not read never matches.
    pub fn subscribe_range(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
        aspect: SchemaAspectId,
        field: usize,
        range: (i64, i64),
    ) -> Result<Subscription, Error> {
        self.watch(
            branch,
            reader.into(),
            Some(((aspect, field), range)),
            Listener::changes(self.shared.config.delivery.live_capacity),
        )
    }
    fn observe_watch(
        &self,
        branch: BranchId,
        reader: Reader,
        entry: bool,
    ) -> Result<authority::Observation, Error> {
        let root = self.root()?;
        authority::observe(
            &root,
            &self.shared.schema,
            reader.on(branch, self.now()?),
            entry,
        )
    }

    fn watch(
        &self,
        branch: BranchId,
        reader: Reader,
        range: Option<((SchemaAspectId, usize), (i64, i64))>,
        listener: Listener,
    ) -> Result<Subscription, Error> {
        // Checked under the lock the close's census reads, so a watch is
        // either counted or refused.
        let mut live = self.shared.live.lock().map_err(|_| Error::Poisoned)?;
        admit::<SubscribeOp>(&self.shared.admission)?;
        let entry = matches!(listener, Listener::Entry);
        let authority::Observation { posture, inputs } =
            self.observe_watch(branch, reader, entry)?;
        let range = match range {
            Some((key, (low, high))) => Some(FieldRange {
                key,
                bounds: Interval::new(low, high)?,
            }),
            None => None,
        };

        let id = live.next;
        live.next = id.checked_add(1).ok_or(Error::Poisoned)?;
        let first = Interest::new(range.map(Box::new), listener);
        if !entry {
            let routes = first.routes(&self.shared.schema, reader);
            live.ranges.entry(branch).or_default().replace(
                Destination {
                    watch: id,
                    interest: id,
                },
                None,
                Some(Posting::of(routes.as_ref(), posture)),
            );
        }
        let watch = Watch {
            branch,
            reader,
            interests: vec![(id, Box::new(first))],
            posture,
            inputs,
        };
        live.authority.register(id, &watch);
        live.watches.insert(id, watch);
        Ok(Subscription {
            home: self.clone(),
            id,
            interest: id,
        })
    }

    pub fn readings(&self) -> std::sync::Arc<std::sync::Mutex<worth_relational::Readings>> {
        self.shared.readings.clone()
    }
    pub fn track_readings(&self, branch: BranchId) -> Result<(), Error> {
        let _guard = self.shared.live.lock().map_err(|_| Error::Poisoned)?;
        let root = self.root()?;
        self.shared
            .readings
            .lock()
            .map_err(|_| Error::Poisoned)?
            .track(&root, branch)
    }

    /// Snapshot routing under the registry lock. Disclosure of the selected
    /// changes can then read cold pages without blocking subscription or poll.
    fn fanout(
        &self,
        live: &mut Live,
        step: &super::shown::Transition,
        touched: &Touched<'_>,
    ) -> Fanout {
        let staged = &step.staged;
        let at = self.now();
        let mut matched = range::Matches::default();
        if let Some(branch) = staged
            .branch
            .filter(|_| !staged.changes.is_empty() && touched.rows.is_some())
        {
            matched = live.matched(
                self,
                branch,
                (&step.before, &step.after),
                touched,
                at.as_ref().ok().copied(),
            );
        }
        for record in staged.home_records() {
            for id in live.records.watching(record) {
                matched.recorded(id);
            }
        }
        let targets = matched
            .destinations
            .into_iter()
            .filter_map(|(destination, coverage)| {
                let watch = live.watches.get_mut(&destination.watch)?;
                let (branch, reader) = (watch.branch, watch.reader);
                let interest = watch.interest(destination.interest).ok()?;
                Some(Target {
                    destination,
                    branch,
                    reader,
                    range: interest.range.as_deref().copied(),
                    footprint: interest.footprint.clone(),
                    coverage,
                })
            })
            .collect();
        Fanout {
            generation: (live.next, live.narrowed),
            targets,
            at,
            widened: matched.widened,
        }
    }

    pub(super) fn prepare_live(
        &self,
        step: &super::shown::Transition,
        touched: &Touched<'_>,
    ) -> Result<Option<Notices>, Error> {
        if step.change.is_some() || touched.rows.is_none() {
            return Ok(None);
        }
        let pending = {
            let mut live = self.shared.live.lock().map_err(|_| Error::Poisoned)?;
            if live.watches.is_empty() {
                return Ok(None);
            }
            self.fanout(&mut live, step, touched)
        };
        Ok(Some(pending.judge(self, step, touched, &BTreeMap::new())))
    }

    /// Install in publication order. A new registration or replacement of
    /// a footprint invalidates the snapshot. Removed ids are never reused.
    pub(super) fn notify_live(
        &self,
        live: &mut Live,
        step: &super::shown::Transition,
        touched: &Touched<'_>,
        interrupted: &BTreeMap<u64, Impact>,
        wakes: &mut Vec<Wakes>,
        prepared: Option<Notices>,
    ) {
        let staged = &step.staged;
        if live.watches.is_empty()
            || (staged.changes.is_empty() && staged.home_records().next().is_none())
        {
            return;
        }
        let notices = match prepared {
            Some(batch) if batch.generation == (live.next, live.narrowed) => batch,
            _ => self
                .fanout(live, step, touched)
                .judge(self, step, touched, interrupted),
        };
        if let Some(branch) = staged.branch.filter(|_| !staged.changes.is_empty()) {
            let moved = step
                .change
                .as_ref()
                .is_some_and(|change| change.branches.binary_search(&branch).is_ok());
            if touched.rows.is_none() {
                wakes.extend(live.interrupt_branch(branch));
            } else if !moved && !self.shared.schema.policy().inheriting().is_empty() {
                self.class_placements(live, step, touched, interrupted, notices.at, wakes);
            }
        }
        let mut lagged = Vec::new();
        for (destination, observed) in notices.changes {
            let Some(watch) = live.watches.get_mut(&destination.watch) else {
                continue;
            };
            let Ok(interest) = watch.interest(destination.interest) else {
                continue;
            };
            match observed {
                Ok(change) => {
                    let wake = interest.publish(change);
                    if !interrupted.contains_key(&destination.watch) {
                        wakes.extend(wake);
                    }
                }
                Err(_) => {
                    interest.lagged += 1;
                    lagged.extend(interest.wake());
                }
            }
        }
        live.dispatch.record(notices.dispatch);
        wakes.extend(lagged);
    }
}

struct Target {
    destination: Destination,
    branch: BranchId,
    reader: Reader,
    range: Option<FieldRange>,
    footprint: Option<Arc<WatchFootprint>>,
    coverage: range::Coverage,
}
struct Fanout {
    generation: (u64, u64),
    targets: Vec<Target>,
    at: Result<worth_value::Timestamp, Error>,
    widened: u64,
}
pub(super) struct Notices {
    generation: (u64, u64),
    at: Option<worth_value::Timestamp>,
    dispatch: LiveDispatch,
    changes: Vec<(Destination, Result<CommitNotice, Error>)>,
}
impl Fanout {
    fn judge(
        self,
        home: &Home,
        step: &super::shown::Transition,
        touched: &Touched<'_>,
        interrupted: &BTreeMap<u64, Impact>,
    ) -> Notices {
        let mut changes = Vec::new();
        let mut selected = Vec::new();
        let mut judged = 0;
        for Target {
            destination,
            branch,
            reader,
            range,
            footprint,
            coverage,
        } in self.targets
        {
            let mut recorded = coverage.recorded;
            let relevant =
                coverage.candidates(touched.rows.as_deref().unwrap_or_default(), &mut selected);
            let observed = self.at.clone().and_then(|at| {
                let audience = reader.on(branch, at);
                let watched;
                let relevant = if let Some(fp) = &footprint {
                    judged += u64::from(!relevant.is_empty());
                    recorded = recorded
                        || fp.recorded_changed(
                            &home.shared.schema,
                            (&step.before, &step.after),
                            audience,
                            relevant,
                        )?;
                    watched = footprint::judged(fp, relevant);
                    if watched.is_empty() && !recorded {
                        return Ok(None);
                    }
                    &watched[..]
                } else {
                    relevant
                };
                let visible = range.is_none()
                    && footprint.is_none()
                    && matches!(
                        interrupted.get(&destination.watch),
                        Some(Impact::DisclosedEdge | Impact::Widened)
                    );
                home.disclosed_change(
                    audience,
                    range,
                    (&step.before, &step.after),
                    relevant,
                    recorded || visible,
                )
            });
            if let Some(change) = observed.transpose() {
                changes.push((destination, change));
            }
        }
        Notices {
            generation: self.generation,
            at: self.at.ok(),
            dispatch: LiveDispatch {
                judged,
                widened: self.widened,
            },
            changes,
        }
    }
}
