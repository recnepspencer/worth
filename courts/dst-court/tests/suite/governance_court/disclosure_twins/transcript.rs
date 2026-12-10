//! What the public reader observes of one twin after a step, rendered
//! line by line so twins compare byte for byte: the query page, a cold
//! and a live aggregate with the live one's refresh work, the diff since
//! the previous step, a merge preview of the feature branch (conflicts,
//! withheld count, landed rows with their values and edges), the change
//! stream's and the query watch's deliveries, how often the stream was
//! woken, and the memo's hits and misses for a reading over the public
//! rows. Commit ids are content hashes of rows the reader may not see, so
//! no line carries one; the page cursor counts by presence.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::EntityRef;
use worth_query_host::{
    BranchId, ChangeStream, CommitId, EntityId, Error, Home, LiveAggregate, QueryWatch, ReadAccess,
    Reading, Resolutions, Session, WatchDelivery, WatchPolicy,
};

use super::super::super::governed_home::{Gov, Item, Items, Seen};

/// The surfaces the reader keeps open on main across steps.
pub struct Reader {
    pub session: Session<Gov>,
    stream: ChangeStream,
    /// How often the stream's dirty callback ran.
    woken: Arc<AtomicUsize>,
    watch: QueryWatch<Gov, Items>,
    total: LiveAggregate<Gov, Item>,
    seen: CommitId,
}

impl Reader {
    pub fn open(home: &Home<Gov>, reader: EntityId) -> Self {
        let session = home.session(reader).expect("a session opens");
        let stream = session.subscribe_changes().expect("subscribes");
        let woken = Arc::new(AtomicUsize::new(0));
        let wakes = woken.clone();
        stream
            .on_dirty(move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            })
            .expect("watches the stream");
        let watch = session
            .watch_query(Items, WatchPolicy::immediate())
            .expect("watches");
        let total = session.aggregate::<Item>(Item::AMOUNT).expect("aggregates");
        let seen = session.pin().expect("pins").commit();
        Self {
            session,
            stream,
            woken,
            watch,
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
        let page = session.query(Items)?;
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
        let cold = session.aggregate::<Item>(Item::AMOUNT)?.value();
        let live = self.total.refresh()?;
        let diff = session.diff_commits(self.seen, head)?;
        self.seen = head;
        let review = session
            .branches()
            .preview_merge(feature, &Resolutions::new())?;
        let conflicts: Vec<String> = (review.conflicts().iter())
            .map(|conflict| format!("{:?} {:?}", conflict.entity(), conflict.aspect()))
            .collect();
        let watched = match self.watch.poll()? {
            WatchDelivery::Changed(page) => format!("changed {}", page.rows().len()),
            WatchDelivery::Pending { .. } => "pending".to_owned(),
            WatchDelivery::Quiet => "quiet".to_owned(),
        };
        // Over every public row, and over the first alone, which most
        // steps leave untouched: a hit there must not turn into a miss for
        // hidden writes.
        let memo = (
            memo(session, public)?,
            memo(session, public.get(..1).unwrap_or_default())?,
        );
        let stats = home.memo_stats()?;
        Ok(vec![
            format!("page {rows:?} next {}", page.next().is_some()),
            format!(
                "aggregate cold {}/{} live {}/{}",
                cold.count, cold.sum, live.count, live.sum
            ),
            format!("live refresh work {}", self.total.last_refresh_work()),
            format!("diff {diff:?}"),
            format!("preview conflicts {conflicts:?}"),
            format!(
                "preview ff {} up to date {}",
                review.fast_forward(),
                review.up_to_date()
            ),
            format!("preview landed {:?}", review.landed()),
            format!("preview values {:?}", review.landed_values()),
            format!("preview edges {:?}", review.landed_edges()),
            format!("stream {:?}", self.stream.poll()?),
            format!("stream woken {}", self.woken.load(Ordering::SeqCst)),
            format!("watch {watched}"),
            format!("memo {memo:?} hits {} misses {}", stats.hits, stats.misses),
        ])
    }
}

/// A memoized sum of the public amounts the reader sees on a fresh pin.
fn memo(session: &Session<Gov>, public: &[EntityRef<Item>]) -> Result<i64, Error> {
    let rows: Vec<EntityId> = public.iter().map(|item| item.id()).collect();
    session
        .pin()?
        .memoized::<Seen>(Reading::of(b"amounts").rows(&rows), |reads| {
            let mut sum = 0;
            for item in public {
                if reads.exists(*item)? {
                    sum += reads
                        .read(*item)?
                        .value(Item::AMOUNT)?
                        .present()
                        .unwrap_or(0);
                }
            }
            Ok(sum)
        })
}
