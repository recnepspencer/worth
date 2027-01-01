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

pub(crate) struct LiveFold<T> {
    changes: Changes,
    evaluate: Box<Evaluate<T>>,
    held: Option<T>,
    /// A withheld answer can turn on a private line, which no notice may
    /// announce. Each poll compares the answer itself instead.
    unannounced: bool,
}

impl<P: worth_query_decl::lowering::ProgramScope> Session<P> {
    pub(crate) fn live_fold_inner<F: WorthFold<Audience = ReaderFold>>(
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
                crate::read::JobContext::<P>::new(&pin.inner, &pin, work).fold::<F>(root)
            }),
        })
    }

    pub(crate) fn live_released_inner<F: WorthFold<Audience = ReleasedFold>>(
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
                    .released_fold_inner::<F>(root)
            }),
        })
    }
}

/// Stage the replacement before a cursor pays delivery debt or releases a
/// value. Neither user comparison nor cloning belongs after that fence.
pub(super) fn replacement<T: Clone + Eq>(held: Option<&T>, value: &T, reset: bool) -> Option<T> {
    worth_query_runtime::fold_notify(reset, held == Some(value)).then(|| value.clone())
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
        let next = replacement(self.held.as_ref(), &value, reset);
        self.changes.cursor.delivered();
        let Some(next) = next else {
            return Ok(Frame::Quiet);
        };
        self.held = Some(next);
        Ok(if reset {
            Frame::Reset(value)
        } else {
            Frame::Delta(value)
        })
    }
}
