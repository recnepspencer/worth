//! Bind a recipe's recorded observations to the field named by publishes.
//! The field itself is written by the asking action. Inspecting its history
//! never substitutes a currently resident answer: what the recipe read is
//! compared, and what it was given is settled again, at each commit that
//! may have moved it.
use std::sync::Arc;

use worth_home::ReleaseFence;
use worth_query_decl::{Answer, Declares, FieldType, Producer, WorthProducer, WorthRecipe};
use worth_relational::{LineSettled, LineStep, ReadView, ReadsToCompare, RecordedReads};

use super::dependencies::{self, Compared};
use super::engine::{self, Mode};
use super::{asking, record, MemoDisclosure, Pinned, PinnedSnapshot};
use crate::home::{DisclosureFingerprint, Fenced};
use crate::read::JobContext;
use crate::{AnswerLine, Error, StandingVerdict, Work};

/// The answer to one question, with the line its evidence starts.
type Recorded<W> = (
    Answer<<W as WorthProducer>::Output, <W as WorthProducer>::Refusal>,
    AnswerLine,
);

impl<P, S> JobContext<'_, P, S> {
    /// Asks as [`Self::ask`] does, for a complete reading on this commit. The
    /// next action must write [`AnswerLine::evidence_stamp`] to the dedicated
    /// `[u8; 32]` field the recipe `publishes`, on the row the question is
    /// about. This records applicability, not permission to publish a value.
    pub fn record_answer_line<W: WorthRecipe>(
        &self,
        question: &W::Question,
    ) -> Result<Recorded<W>, Error>
    where
        P: Declares<Producer, W>,
    {
        let pinned = &self.head.pinned;
        let recipe = W::PRODUCER.name();
        super::persisted::reusable(W::PRODUCER)?;
        let question = asking::encoded::<W>(question)?;
        let published = (pinned.core.installed.recipes)
            .get(&question.0)?
            .output(question.1.as_bytes())?;
        let (id, field) = published.ok_or(Error::unsupported(
            recipe,
            "a published evidence field is required",
        ))?;
        let layout = pinned.core.lowered.layout(id.table())?;
        let entity = pinned.core.program.entity(layout.name);
        if entity.is_some_and(|entity| entity.answers().is_some()) {
            return Err(Error::unsupported(
                layout.name,
                "only Draft::ask publishes answer evidence",
            ));
        }
        let aspect = layout.aspect_of(field)?;
        if !layout.fields.get(field).is_some_and(|decl| {
            decl.identity().identity_tag() == <[u8; 32]>::IDENTITY.identity_tag()
        }) {
            return Err(Error::unsupported(
                recipe,
                "answer evidence requires a dedicated [u8; 32] stamp field",
            ));
        }
        let settled = engine::answer(pinned, self.work(), &question, Mode::Ask)?;
        if !settled.covered {
            return Err(Error::unsupported(
                recipe,
                "a complete recorded reading is required",
            ));
        }
        let cached = settled.cached;
        let line = pinned.read(|view| {
            Ok(view.record_answer_line(
                (id, aspect),
                cached.reads.clone(),
                cached.deadline_rows.iter().copied(),
            )?)
        })?;
        Ok((asking::decoded::<W>(&cached.value)?, line))
    }
}

impl<P> PinnedSnapshot<P> {
    /// Inspect every relevant step on the evidence line under this pin's
    /// disclosure. A refused walk never installs a partial checked prefix.
    pub fn answer_standing(
        &self,
        line: &mut AnswerLine,
        work: &Work,
    ) -> Result<StandingVerdict, Error> {
        let pinned = self.pinned()?;
        pinned.read(|view| inspect(pinned, view, line, work))
    }

    /// What the answers `reads` was given read on this pin, all the way
    /// down. They are the recorded ones wherever its line stands.
    pub(crate) fn rests_on(&self, reads: &RecordedReads) -> Result<Vec<Arc<RecordedReads>>, Error> {
        if !reads.asked() {
            return Ok(Vec::new());
        }
        let pinned = &self.inner.pinned;
        let work = pinned.core.review_work();
        let given = engine::given(pinned, &work, reads, AGAIN)?;
        given
            .map(|given| given.reads)
            .ok_or(Error::ReleaseUnavailable)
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
