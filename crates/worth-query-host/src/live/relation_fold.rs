//! A fold follows the same cursor and delivery debt as other live reads.
//! A failed computation leaves the movement owed for a later poll.
use super::{Changes, Frame};
use crate::{Error, PinnedSnapshot, Session, Work};
use worth_query_decl::lowering::{Declares, Fold, Reduced, WorthFold};
use worth_query_decl::{
    lowering::FoldMode, lowering::FoldSubject, lowering::ReaderFold, lowering::ReleasedFold,
    EntityRef,
};

type Evaluate<T> = dyn Fn(&Changes, &Work) -> Result<T, Error> + Send + Sync;

pub struct LiveFold<T> {
    changes: Changes,
    evaluate: Box<Evaluate<T>>,
    held: Option<T>,
    /// A withheld answer can turn on a private line, which no notice may
    /// announce. Each poll compares the answer itself instead.
    unannounced: bool,
}

impl<P> Session<P> {
    /// Follow one root under this session's authority. Notices announce
    /// visible movement only. Poll a `withheld_targets` fold before acting
    /// on its answer, since a private line gives no notice.
    pub fn live_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFold<Reduced<F::Summary>>, Error>
    where
        P: Declares<Fold, F>,
    {
        Ok(LiveFold {
            changes: self.changes()?,
            held: None,
            unannounced: matches!(F::MODE, FoldMode::WithheldTargets { .. }),
            evaluate: Box::new(move |changes, work| {
                let cursor = &changes.cursor;
                let pin =
                    PinnedSnapshot::<P>::head(cursor.core(), cursor.branch(), cursor.reader())?;
                crate::JobContext::<P>::new(&pin.inner, &pin, work).fold::<F>(root)
            }),
        })
    }

    /// Follow a released answer. Only a move in this fold's settled output
    /// wakes it, and a poll is quiet while the root's own answer stands.
    pub fn live_released<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFold<Option<F::Summary>>, Error>
    where
        P: Declares<Fold, F>,
    {
        let mut changes = self.changes()?;
        let (table, aspect) = changes.cursor.core().lowered.output(F::FOLD.name())?;
        changes
            .cursor
            .narrow(worth_relational::WatchFootprint::new().with(table, aspect))?;
        Ok(LiveFold {
            changes,
            held: None,
            unannounced: false,
            evaluate: Box::new(move |changes, work| {
                let cursor = &changes.cursor;
                work.checkpoint()?;
                PinnedSnapshot::<P>::head(cursor.core(), cursor.branch(), cursor.reader())?
                    .released_fold::<F>(root)
            }),
        })
    }
}

impl<T: Clone + Eq> LiveFold<T> {
    pub fn notifications(&self) -> &Changes {
        &self.changes
    }

    /// Evaluate under the caller's budget. A stop leaves the change owed.
    pub fn poll(&mut self, work: &Work) -> Result<Frame<T, T>, Error> {
        let wake = self.changes.cursor.poll()?;
        let reset = self.held.is_none() || wake.owed.posture();
        if !reset && !self.unannounced && !wake.owed.any() {
            return Ok(Frame::Quiet);
        }
        let value = (self.evaluate)(&self.changes, work)?;
        let notify = crate::kernel::fold_notify(reset, self.held.as_ref() == Some(&value));
        self.changes.cursor.delivered();
        if !notify {
            return Ok(Frame::Quiet);
        }
        self.held = Some(value.clone());
        Ok(if reset {
            Frame::Reset(value)
        } else {
            Frame::Delta(value)
        })
    }
}
