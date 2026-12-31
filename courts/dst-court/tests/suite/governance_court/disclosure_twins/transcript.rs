//! What the public reader observes of one twin after a step, rendered
//! line by line so twins compare byte for byte: the query page, a cold
//! and a live fold with the live one's fold work, the diff since the
//! previous step, a merge preview of the feature branch (conflicts,
//! withheld count, landed rows with their values and edges), the change
//! stream's frames and the page a live page's frames built, how often the
//! stream was woken, and the memo's hits and misses for a reading over the
//! public rows. Commit ids are content hashes of rows the reader may not
//! see, so no line carries one; the page cursor counts by presence.

use crate::suite::{governed_home::Tally, one_job};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsConflictReviewExt;
use worth_query_ops::OpsLiveExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{
    Aggregate, BranchId, CommitId, DisclosedEntity, Error, Frame, Home, LivePage, Pace, Session,
    SnapshotRead,
};
use worth_query_ops::Changes;

use super::super::super::governed_home::{Gov, Item, Items, Seen};

/// The surfaces the reader keeps open on main across steps.
pub struct Reader {
    pub session: Session<Gov>,
    stream: Changes,
    /// How often the stream's dirty callback ran.
    woken: Arc<AtomicUsize>,
    watch: LivePage<Gov, Items>,
    held: Vec<DisclosedEntity<Item>>,
    total: LivePage<Gov, Items>,
    seen: CommitId,
}

impl Reader {
    pub fn open(home: &Home<Gov>, reader: EntityId) -> Self {
        let session = home.session(reader).expect("a session opens");
        let stream = session.changes().expect("subscribes");
        let woken = Arc::new(AtomicUsize::new(0));
        let wakes = woken.clone();
        stream
            .on_dirty(move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            })
            .expect("watches the stream");
        let watch = session.live(Items, Pace::immediate()).expect("opens");
        let total = session.live(Items, Pace::immediate()).expect("opens");
        let total = total.with_fold(Item::AMOUNT);
        let seen = session.pin().expect("pins").commit();
        Self {
            session,
            stream,
            woken,
            watch,
            held: Vec::new(),
            total,
            seen,
        }
    }

    /// The reader's transcript of `home` now, given the public rows and
    /// the feature branch.
    pub fn observe(
        &mut self,
        home: &Home<Gov>,
        (public, feature): (&[EntityRef<Item>], BranchId),
    ) -> Result<Vec<String>, Error> {
        let session = &self.session;
        let head = session.pin()?.commit();
        let page = session.pin()?.query(Items)?;
        let rows: Vec<String> = (page.rows().iter())
            .map(|row| {
                format!(
                    "{:?} {:?} {:?}",
                    row.entity(),
                    row.value(Item::AMOUNT),
                    row.value(Item::COST)
                )
            })
            .collect();
        let cold = folded(
            &mut session
                .live(Items, Pace::immediate())?
                .with_fold(Item::AMOUNT),
        )?;
        let live = folded(&mut self.total)?;
        let diff = session
            .pin_at(worth_query_host::PinTarget::Commit(head))?
            .diff_from(&session.pin_at(worth_query_host::PinTarget::Commit(self.seen))?)?;
        self.seen = head;
        let before_review = session.pin()?;
        let review = session
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(feature))?;
        let conflicts: Vec<String> = (review.conflicts().iter())
            .map(|conflict| format!("{:?} {:?}", conflict.entity(), conflict))
            .collect();
        let candidate_diffs = review
            .with_candidate(|p| {
                Ok((
                    p.diff_from(&before_review)?,
                    p.edge_diff_from(&before_review)?,
                ))
            })
            .ok();
        let watched = match self.watch.poll()? {
            Frame::Reset(page) => {
                self.held = page.into_rows();
                format!("reset {}", self.held.len())
            }
            Frame::Delta(deltas) => {
                let told = deltas.len();
                deltas
                    .into_iter()
                    .for_each(|delta| delta.apply(&mut self.held));
                format!("delta {told} to {}", self.held.len())
            }
            Frame::Pending { .. } => "pending".to_owned(),
            Frame::Quiet => "quiet".to_owned(),
        };
        // Over every public row, and over the first alone, which most
        // steps leave untouched: a hit there must not turn into a miss for
        // hidden writes.
        let memo = (
            memo(session, public)?,
            memo(session, public.get(..1).unwrap_or_default())?,
        );
        let stats = worth_query_ops::OpsHome::new(home).memo_stats()?;
        Ok(vec![
            format!("page {rows:?} next {}", page.next().is_some()),
            format!(
                "aggregate cold {}/{} live {}/{}",
                cold.count, cold.sum, live.count, live.sum
            ),
            format!("live fold work {}", self.total.stats().fold_work),
            format!("diff {diff:?}"),
            format!("preview conflicts {conflicts:?}"),
            format!(
                "preview ff {} up to date {}",
                review.fast_forward(),
                review.up_to_date()
            ),
            format!("preview candidate {candidate_diffs:?}"),
            format!("stream {:?}", self.stream.poll()?),
            format!("stream woken {}", self.woken.load(Ordering::SeqCst)),
            format!("watch {watched}"),
            format!("memo {memo:?} hits {} misses {}", stats.hits, stats.misses),
        ])
    }
}

/// The fold as of a poll now.
fn folded(live: &mut LivePage<Gov, Items>) -> Result<Aggregate, Error> {
    live.poll()?;
    Ok(live.folded().unwrap_or_default())
}

/// A memoized sum of the public amounts the reader sees on a fresh pin.
fn memo(session: &Session<Gov>, public: &[EntityRef<Item>]) -> Result<i64, Error> {
    one_job::ask::<_, Seen>(&session.pin()?, &Tally::Amounts(public.to_vec()))
}
