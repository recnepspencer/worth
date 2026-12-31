//! Settle the inputs and nested readings of a stored question at each
//! commit that could have changed them.
use super::dependencies::{self, Compared};
use super::engine::{self, Mode};
use super::{record, MemoDisclosure, Pinned};
use crate::home::{DisclosureFingerprint, Fenced};
use crate::{Error, Work};
use std::sync::Arc;
use worth_home::ReleaseFence;
use worth_relational::StandingVerdict;
use worth_relational::{
    AnswerLine, LineSettled, LineStep, ReadView, ReadsToCompare, RecordedReads,
};

impl super::PinnedCore {
    /// What the answers `reads` was given read on this pin, all the way
    /// down. They are the recorded ones wherever its line stands.
    pub(crate) fn rests_on(
        &self,
        reads: &RecordedReads,
        work: &Work,
    ) -> Result<Vec<Arc<RecordedReads>>, Error> {
        if !reads.asked() {
            return Ok(Vec::new());
        }
        let given = engine::given(&self.pinned, work, reads, AGAIN)?;
        given
            .map(|given| given.reads)
            .ok_or(Error::release_unavailable())
    }
}

/// How an answer of the past is settled: by its recipe, on that commit.
const AGAIN: Mode = Mode::Private { answering: false };

pub(super) fn inspect(
    pinned: &Pinned,
    view: &ReadView,
    line: &mut AnswerLine,
    work: &Work,
) -> Result<StandingVerdict, Error> {
    let posture = view.posture()?.into();
    let rel = &pinned.core.rel;
    rel.answer_standing(view, line, work, |step| settle(pinned, posture, work, step))
}

fn settle(
    pinned: &Pinned,
    posture: DisclosureFingerprint,
    work: &Work,
    step: LineStep<'_>,
) -> Result<LineSettled, Error> {
    let LineStep {
        reads,
        at,
        own,
        given,
    } = step;
    if !record::installed(pinned, reads) {
        return Ok(None);
    }
    if let Some(newer) = own {
        let newer = MemoDisclosure {
            posture,
            view: Arc::new(newer),
        };
        let all = ReadsToCompare::All;
        if dependencies::compare(pinned, &newer, reads, &at, &all)? == Compared::Moved {
            return Ok(None);
        }
    }
    if !given {
        return Ok(Some(Vec::new()));
    }
    let then = Arc::new(Pinned::previewed(
        (pinned.core.clone(), pinned.blobs().clone()),
        Fenced { posture, view: at },
        pinned.reader,
        worth_relational::AttemptScope::Rehearsal,
    ));
    let given = engine::given(&then, work, reads, AGAIN);
    let views = then.answer_views()?;
    if pinned.is_attempt() {
        pinned.lend(views)?;
    } else {
        // A refusal tells of the rows that led to it as well.
        let observed: Vec<_> = views.iter().map(Arc::as_ref).collect();
        let fence = ReleaseFence::Views(&observed);
        pinned
            .core
            .release_after(fence, None, || Ok::<_, Error>(()))?;
    }
    Ok(given?.map(|given| given.reads))
}
