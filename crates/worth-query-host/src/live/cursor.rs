//! The one adapter every live front door (a change stream, a live page,
//! a live fold) follows its branch through: a spine subscription for
//! one reader on the branch its session stands on, refused at every poll
//! once the reader may no longer enter it, before anything is told. When
//! the session switches branch (or an undo, redo or history checkout
//! moves it to another line), the next poll re-subscribes on the branch
//! it stands on now and says so, so the handle answers what differs
//! between the two heads. The subscription itself
//! follows the reader's authority, so a revocation, a grant reaching it
//! or one of its grant windows opening or lapsing (with no commit at all)
//! arrives as a lag: the handle resynchronizes under the authority that
//! stands now and never serves a row decided under the old.
//!
//! A cursor narrowed to a footprint keeps every subscription it follows
//! its session through narrowed alike, so a commit changing nothing its
//! handle reads wakes it on no branch. It counts the wakes it delivers.
//!
//! Draining the subscription forgets what it held, so the cursor keeps
//! every disclosed movement as a debt until its handle says it was
//! [`delivered`](LiveCursor::delivered): a poll that fails after a drain
//! leaves the change to the next one.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use worth_home::{Polled, Subscription};
use worth_id::BranchId;
use worth_relational::{Reader, WatchFootprint};
use worth_value::Timestamp;

use crate::home::{Core, DisclosureFingerprint, Standing};
use crate::Error;

/// What moved on the branch a cursor follows, as its reader observes it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Moved {
    /// Commits the reader may observe something of.
    pub(crate) commits: usize,
    /// What the cursor missed: deliveries it fell behind on, commits it
    /// could not be told about, or moves of the reader's posture. Any lag
    /// means re-reading from the head under the authority now.
    pub(crate) lagged: u64,
    /// The posture the reader's moved to last through nothing it
    /// observes, with no lag after it, drained in one poll with the
    /// commits and the lag: nothing to evaluate, yet its posture's
    /// fingerprint moved.
    pub(crate) readopted: Option<DisclosureFingerprint>,
    /// The branch of the selection left on a branch or display reader switch.
    pub(crate) left: Option<BranchId>,
}

impl Moved {
    pub(super) fn posture(self) -> bool {
        self.lagged > 0 || self.left.is_some()
    }

    pub(crate) fn any(self) -> bool {
        self.commits > 0 || self.posture()
    }

    /// This movement, then `later`. The branch left is the one the first
    /// switch left, and the posture adopted is the last.
    fn then(self, later: Self) -> Self {
        Self {
            commits: self.commits + later.commits,
            lagged: self.lagged + later.lagged,
            readopted: later.readopted.or(self.readopted),
            left: self.left.or(later.left),
        }
    }

    /// The part a reader is owed: a posture adopted through nothing it
    /// observes is never one.
    fn disclosed(self) -> Self {
        Self {
            readopted: None,
            ..self
        }
    }
}

/// What a successful poll answers, to two separate questions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wake {
    pub(super) disclosure_changed: bool,
    pub(super) overflow: bool,
    /// What no poll reported before. Pacing hears each movement here once.
    pub(crate) fresh: Moved,
    /// Every disclosed movement not yet delivered, `fresh` included.
    pub(crate) owed: Moved,
}

/// What a cursor's caller asked to be woken by.
type Callback = Arc<dyn Fn() + Send + Sync>;

/// A non-owning check on a live query's original delivery authority.
/// It expires when that subscription closes or the query follows a switch.
pub struct LiveDelivery(
    pub(super) Weak<Subscription>,
    pub(super) Weak<super::demand::Demand>,
);

impl LiveDelivery {
    /// Earliest graph wake translated to the reactor clock at observation.
    /// Only monotonic time advances the graph.
    pub fn wake_deadline(&self) -> Option<Timestamp> {
        self.1.upgrade()?.deadline()
    }

    /// Whether a group assignment was withdrawn since this delivery opened.
    pub fn assignment_withdrawn(&self) -> Result<bool, Error> {
        Ok(self
            .0
            .upgrade()
            .map(|s| s.assignment_withdrawn())
            .transpose()?
            .unwrap_or(false))
    }
    /// The adopted fingerprint, or None once a posture change makes
    /// previously queued bytes unsafe. This does not drain the query.
    pub fn posture(&self) -> Result<Option<crate::DisclosureFingerprint>, Error> {
        let Some(subscription) = self.0.upgrade() else {
            return Ok(None);
        };
        Ok(subscription.continuous_posture()?.map(Into::into))
    }
}

/// One reader's live position on the branch its session stands on.
pub(crate) struct LiveCursor {
    core: Arc<Core>,
    subscription: Option<Arc<Subscription>>,
    branch: BranchId,
    reader: Reader,
    follows: Weak<Mutex<Standing>>,
    pub(super) follow_purpose: bool,
    wake: Mutex<Option<Callback>>,
    /// What the handle reads; `None` for everything the reader observes.
    footprint: Option<Arc<Mutex<WatchFootprint>>>,
    /// Wakes delivered to the caller.
    wakes: Arc<AtomicU64>,
    /// Drained by a poll that then failed, so reported by none.
    unreported: Moved,
    /// Disclosed and reported, but not yet delivered.
    owed: Moved,
}

impl LiveCursor {
    /// A cursor for `reader` on `branch`, where `follows` stands now,
    /// refused unless it may enter the branch.
    pub(crate) fn open(
        core: &Arc<Core>,
        (branch, reader): (BranchId, Reader),
        follows: Weak<Mutex<Standing>>,
    ) -> Result<Self, Error> {
        core.open_view(branch, reader, None)?;
        let subscription = Arc::new(core.rel.subscribe(branch, reader)?);
        Ok(Self::attached(core, branch, reader, subscription, follows))
    }

    pub(super) fn attached(
        core: &Arc<Core>,
        branch: BranchId,
        reader: Reader,
        subscription: Arc<Subscription>,
        follows: Weak<Mutex<Standing>>,
    ) -> Self {
        Self {
            core: core.clone(),
            branch,
            reader,
            subscription: Some(subscription),
            follows,
            follow_purpose: false,
            wake: Mutex::default(),
            footprint: None,
            wakes: Arc::default(),
            unreported: Moved::default(),
            owed: Moved::default(),
        }
    }

    /// Narrows the cursor to `footprint` from now on.
    pub(crate) fn narrow(
        &mut self,
        footprint: WatchFootprint,
    ) -> Result<&Arc<Mutex<WatchFootprint>>, Error> {
        self.subscription()?.narrow(footprint.clone())?;
        let watch = self.footprint.get_or_insert_with(Arc::default);
        *watch.lock()? = footprint;
        Ok(watch)
    }

    /// How many wakes the cursor delivered to its caller.
    pub(crate) fn wakes(&self) -> u64 {
        self.wakes.load(Ordering::Relaxed)
    }

    pub(super) fn owed(&self) -> Moved {
        self.owed
    }

    pub(crate) fn core(&self) -> &Arc<Core> {
        &self.core
    }

    pub(crate) fn branch(&self) -> BranchId {
        self.branch
    }

    pub(crate) fn reader(&self) -> Reader {
        self.reader
    }

    /// Calls `wake` whenever something the reader may observe lands, or
    /// its posture moves; `wake` should only schedule a poll.
    pub(super) fn rouse(&self, wake: impl Fn() + Send + Sync + 'static) -> Result<(), Error> {
        let wakes = self.wakes.clone();
        let wake: Callback = Arc::new(move || {
            wakes.fetch_add(1, Ordering::Relaxed);
            wake();
        });
        let mut registered = self.wake.lock()?;
        arm(self.subscription()?, &wake)?;
        let displaced = registered.replace(wake);
        drop(registered);
        drop(displaced);
        Ok(())
    }

    /// A fixed listener never follows session switches. Drain the same
    /// bounded window as poll, preserving each transition across coalesced wakes.
    pub(super) fn listen_commits(
        &self,
        notify: impl Fn(crate::CommitNotice) + Send + Sync + 'static,
    ) -> Result<(), Error> {
        let subscription = self.subscription.as_ref().ok_or(Error::LiveClosed)?;
        let stream = Arc::downgrade(subscription);
        let host = Arc::downgrade(&self.core);
        let (branch, reader) = (self.branch, self.reader);
        // The window serializes wakes with each other. Keep its first wake
        // behind the initial drain too, so that drain cannot consume a
        // revocation while the callback holds pending heads.
        let starting = Arc::new(Mutex::new(()));
        let initial = starting.lock()?;
        let ready = starting.clone();
        let wake: Callback = Arc::new(move || {
            let Ok(started) = ready.lock() else { return };
            drop(started);
            let (Some(stream), Some(core)) = (stream.upgrade(), host.upgrade()) else {
                return;
            };
            let mut pending = VecDeque::new();
            loop {
                // Drain even while denied so a later grant cannot release old data.
                let admitted = core.open_view(branch, reader, None).is_ok();
                let Ok(batch) = stream.poll() else { return };
                if !admitted {
                    return;
                }
                // The subscription distinguishes silent adoption from revocation.
                // Visible placements can reset rows while preserving heads.
                if let Some(notices) = batch.placement_notices {
                    pending.extend(notices);
                } else if batch.lagged > 0 {
                    return;
                } else {
                    pending.extend(batch.changes.iter().map(|c| **c));
                }
                if pending.len() > core.config.engine.delivery_policy().live_capacity.get() {
                    return;
                }
                let Some(notice) = pending.pop_front() else {
                    return;
                };
                notify(notice);
            }
        });
        arm(subscription, &wake)?;
        // Establish the starting cursor even if a publication raced arming.
        subscription.poll()?;
        drop(initial);
        Ok(())
    }

    /// What moved since the last poll and what is still owed, after
    /// following the session onto the branch it stands on now; refused once
    /// the reader may no longer enter the branch, before anything is told:
    /// not a lag, not even that nothing moved. A refusal keeps what was
    /// already drained for the next poll to report.
    pub(crate) fn poll(&mut self) -> Result<Wake, Error> {
        self.follow()?;
        let subscription = self.subscription()?;
        self.core.open_view(self.branch, self.reader, None)?;
        let Polled {
            changes,
            disclosure_changed,
            placement_notices,
            lagged,
            readopted,
            ..
        } = subscription.poll()?;
        let fresh = std::mem::take(&mut self.unreported).then(Moved {
            commits: changes.len(),
            lagged,
            readopted: readopted.map(DisclosureFingerprint::from),
            left: None,
        });
        self.owed = self.owed.then(fresh.disclosed());
        Ok(Wake {
            disclosure_changed,
            overflow: lagged > 0 && placement_notices.is_none() && !disclosure_changed,
            fresh,
            owed: self.owed,
        })
    }

    /// Settles the debt: the handle returned a frame telling everything the
    /// last poll owed, or evaluated and found its answer unchanged.
    pub(crate) fn delivered(&mut self) {
        self.owed = Moved::default();
    }

    /// Re-subscribes on the branch the session stands on, when it moved
    /// off the cursor's. The branch it left, and what the subscription it
    /// drops still held of a lag or a move of the reader's posture there,
    /// are recorded at once, so neither a revocation that landed before the
    /// switch nor the switch itself is lost if the poll then fails.
    fn follow(&mut self) -> Result<(), Error> {
        let held = self.subscription()?;
        let Some(standing) = self.follows.upgrade() else {
            return Ok(());
        };
        let (branch, reader) = {
            let selected = standing.lock()?;
            let reader = if self.follow_purpose {
                self.reader.for_purpose(selected.purpose)
            } else {
                self.reader
            };
            (selected.branch(), reader)
        };
        if branch == self.branch && reader == self.reader {
            return Ok(());
        }
        self.core.open_view(branch, reader, None)?;
        let footprint = self.footprint.as_ref().map(|w| w.lock()).transpose()?;
        let subscription = subscribe(&self.core, (branch, reader), footprint.as_deref())?;
        drop(footprint);
        if let Some(wake) = self.wake.lock()?.as_ref() {
            arm(&subscription, wake)?;
        }
        // Drained only once the branch followed opens, so a refused switch
        // leaves the lag for the branch the cursor stays on.
        let Polled {
            lagged, readopted, ..
        } = held.poll()?;
        self.reader = reader;
        self.subscription = Some(Arc::new(subscription));
        self.unreported = self.unreported.then(Moved {
            commits: 0,
            lagged,
            readopted: readopted.map(DisclosureFingerprint::from),
            left: Some(std::mem::replace(&mut self.branch, branch)),
        });
        Ok(())
    }

    /// The first instant after now at which the reader's posture moves
    /// with no commit at all; `None` when none lies ahead. A poll at or
    /// after it finds the cursor lagged, so a caller holding the handle
    /// idle wakes then. Refused, like a poll, once the reader may no
    /// longer enter the branch, so no grant window is told after that, nor
    /// whether the branch still exists.
    pub(super) fn earliest_wake(
        &self,
        deadline: Option<Timestamp>,
    ) -> Result<Option<Timestamp>, Error> {
        let subscription = self.subscription()?;
        self.core.open_view(self.branch, self.reader, None)?;
        Ok(subscription
            .next_posture_boundary()?
            .into_iter()
            .chain(deadline)
            .min())
    }

    pub(super) fn delivery(
        &self,
        demand: &Arc<super::demand::Demand>,
    ) -> Result<LiveDelivery, Error> {
        Ok(LiveDelivery(
            Arc::downgrade(self.subscription.as_ref().ok_or(Error::LiveClosed)?),
            Arc::downgrade(demand),
        ))
    }

    /// Releases the subscription; every later call refuses.
    pub(crate) fn close(&mut self) {
        self.subscription = None;
        self.wake = Mutex::default();
        self.footprint = None;
    }

    fn subscription(&self) -> Result<&Subscription, Error> {
        self.subscription.as_deref().ok_or(Error::LiveClosed)
    }
}

/// A subscription for `reader` on `branch`, narrowed to `footprint`.
fn subscribe(
    core: &Core,
    (branch, reader): (BranchId, Reader),
    footprint: Option<&WatchFootprint>,
) -> Result<Subscription, Error> {
    let subscription = core.rel.subscribe(branch, reader)?;
    if let Some(footprint) = footprint {
        subscription.narrow(footprint.clone())?;
    }
    Ok(subscription)
}

/// Calls `wake` whenever `subscription` has something to poll.
fn arm(subscription: &Subscription, wake: &Callback) -> Result<(), Error> {
    let wake = wake.clone();
    Ok(subscription.on_dirty(move || wake())?)
}
