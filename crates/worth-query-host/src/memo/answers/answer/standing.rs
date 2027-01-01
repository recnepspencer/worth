use super::{
    asking, column_of, corrupt, decode_evolved, encode_column, engine, inspect, CurrentStanding,
    Declares, DecodeBudget, Entity, EntityRef, Error, FamilyAnswer, Observation, Producer,
    RawBytes, ReadHead, Reply, Standing, StandingVerdict, Work, WorthAnswer,
};
use worth_id::CommitId;
use worth_query_decl::lowering::WorthProducer;

/// The unique newest disclosed ask with a supplied value still standing.
// v2-guard: plain-data
pub struct StandingAnswer<A: WorthAnswer> {
    pub row: EntityRef<A>,
    pub value: A::Value,
    pub asked_on: CommitId,
}

impl<P> ReadHead<P> {
    /// A newer disclosed ask supersedes the previous one even while open.
    /// Hidden asks do not participate in the choice.
    pub fn current_answer<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Option<StandingAnswer<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        self.recorded_current::<A>(subject)
            .map(|(answer, _, _)| answer)
    }

    /// Runs the declared question and everything it asks, on this pin alone.
    /// A kept answer never stands in for an observation the branch records.
    pub(crate) fn observe_question<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Observation, Error>
    where
        P: Declares<Entity, A::Subject> + Declares<Producer, A::Question>,
    {
        let pinned = &self.inner.pinned;
        let recipe = A::Question::PRODUCER.name();
        let question = asking::encoded::<A::Question>(&subject)?;
        let work = pinned.core.review_work();
        let (settled, below) = engine::observed(pinned, &work, &question)?;
        if !settled.covered {
            return Err(Error::unsupported(
                recipe,
                "a complete recorded reading is required",
            ));
        }
        let cached = settled.cached;
        let output = match asking::decoded::<A::Question>(&cached.value)? {
            Reply::Answered(output) => output,
            Reply::Declined(_) => {
                return Err(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::QuestionDeclined { recipe },
                ))
            }
        };
        let question = if A::ENTITY.awaits_answer() {
            let column = encode_column(&output)?;
            let blobs = column.blobs().to_vec();
            (RawBytes::try_new(column.into_vec())?, blobs)
        } else {
            (RawBytes::from_array(&[]), Vec::new())
        };
        let value = A::supplied(output).map(|value| column_of(&value));
        Ok(Observation {
            reads: cached.reads.clone(),
            below,
            deadlines: cached.deadline_sources.clone(),
            witnesses: cached.witnesses.clone(),
            question,
            value: value.transpose()?,
        })
    }

    /// Read a declared answer. Unknown, undisclosed and foreign lines
    /// all yield `None`. The question itself never runs again. An answer it
    /// was given is settled again where the branch may have moved it.
    pub fn standing<A: WorthAnswer>(&self, row: EntityRef<A>) -> Result<Option<Standing<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        self.standing_with_work(row, &self.pinned()?.core.review_work())
    }

    pub(crate) fn standing_with_work<A: WorthAnswer>(
        &self,
        row: EntityRef<A>,
        work: &Work,
    ) -> Result<Option<Standing<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            let Some(found) = inspect(pinned, view, row.id(), work)? else {
                return Ok(None);
            };
            if found.verdict == StandingVerdict::Current
                && let Some(end) = found.line.deadline()
            {
                view.observe_deadline(end)?;
            }
            let value = worth_query_runtime::asking_value(&found.asking)
                .map(|value| decode_evolved::<A::Value>(value.as_bytes(), DecodeBudget::STORED))
                .transpose()?;
            Ok(match (found.verdict, value) {
                (StandingVerdict::ForeignLine, _) => None,
                (StandingVerdict::Expired, _) => Some(Standing::Expired {
                    at: found.line.deadline().ok_or_else(corrupt)?,
                }),
                (StandingVerdict::Retired, historical) => Some(Standing::Retired { historical }),
                (StandingVerdict::Current, None) => Some(Standing::Open),
                (StandingVerdict::Current, Some(value)) => Some(Standing::Current {
                    value,
                    asked_on: CommitId::from_bytes(found.line.evidence_stamp()),
                }),
            })
        })
    }

    pub(crate) fn standing_detail<A: WorthAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<CurrentStanding<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        let pinned = self.pinned()?;
        let work = pinned.core.review_work();
        pinned.read(|view| {
            let Some(found) = inspect(pinned, view, row.id(), &work)? else {
                return Ok(None);
            };
            if found.verdict != StandingVerdict::Current {
                return Ok(None);
            }
            let Some(raw) = worth_query_runtime::asking_value(&found.asking) else {
                return Ok(None);
            };
            let value = decode_evolved::<A::Value>(raw.as_bytes(), DecodeBudget::STORED)?;
            Ok(Some(CurrentStanding {
                value,
                line: Box::new(found.line),
                reads: found.reads,
            }))
        })
    }

    /// Whether the answer owning a family stands, and the directory its
    /// value came with. `None` for a row this reader may not see whole, or
    /// one still waiting for its value.
    pub(crate) fn answer_family_inner<A: FamilyAnswer>(
        &self,
        row: EntityRef<A>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, A>,
    {
        let pinned = self.pinned()?;
        pinned.read(|view| {
            let found = inspect(pinned, view, row.id(), &pinned.core.review_work())?;
            Ok(found
                .filter(|found| worth_query_runtime::asking_value(&found.asking).is_some())
                .map(|found| {
                    let current = found.verdict == StandingVerdict::Current;
                    (
                        current,
                        worth_query_runtime::asking_into_family(found.asking),
                    )
                }))
        })
    }
}

type Lookup<A> = (
    Option<StandingAnswer<A>>,
    worth_relational::RecordedReads,
    Option<worth_value::Timestamp>,
);

fn current<A: WorthAnswer>(
    pin: &super::super::Pinned,
    subject: EntityRef<A::Subject>,
    work: &Work,
) -> Result<Lookup<A>, Error> {
    use worth_relational::{ReadSession, RecordedRead};
    let table = A::ENTITY.table();
    let subject = subject.id();
    pin.core.lowered.layout(table)?.admit_row_type::<A>()?;
    pin.read(|view| {
        let mut session = ReadSession::default();
        let winner = super::latest(pin, view, subject, table)?;
        session.observe(RecordedRead::Witness {
            subject,
            table,
            selected: winner.is_some(),
        });
        let reads = session.finish();
        let Some((row, mut opened)) = winner else {
            return Ok((None, reads, None));
        };
        if super::inspect_onward(pin, view, &mut opened.line, work)? != StandingVerdict::Current {
            return Ok((None, reads, None));
        }
        if let Some(end) = opened.line.deadline() {
            view.observe_deadline(end)?;
        }
        let Some(raw) = worth_query_runtime::asking_value(&opened.asking) else {
            return Ok((None, reads, None));
        };
        Ok((
            Some(StandingAnswer {
                row: EntityRef::new(row)?,
                value: decode_evolved::<A::Value>(raw.as_bytes(), DecodeBudget::STORED)?,
                asked_on: CommitId::from_bytes(opened.line.evidence_stamp()),
            }),
            reads,
            opened.line.deadline(),
        ))
    })
}

impl<P> ReadHead<P> {
    pub(crate) fn recorded_current<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Lookup<A>, Error> {
        let pin = self.pinned()?;
        current::<A>(pin, subject, &pin.core.review_work())
    }
}

impl<P, W> super::super::Reads<'_, P, W> {
    /// The same lookup as on a pin, with the reverse prefix in the memo
    /// even if no row qualified. A time-limited line must be checked afresh.
    pub fn current_answer<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Option<StandingAnswer<A>>, Error>
    where
        P: Declares<Entity, A> + Declares<Producer, A::Question>,
    {
        self.inner.current::<A>(subject)
    }
}

impl super::super::Recording<'_> {
    pub(in crate::read::answers) fn current<A: WorthAnswer>(
        &self,
        subject: EntityRef<A::Subject>,
    ) -> Result<Option<StandingAnswer<A>>, Error> {
        let inner = self;
        inner.call.read(|| {
            inner.admit(A::ROW_NAME)?;
            let pin = inner.snapshot.pinned()?;
            let result = current::<A>(pin, subject, inner.call.work);
            let mut evidence = inner.call.evidence.borrow_mut();
            let (answer, reads, deadline) = result.inspect_err(|_| evidence.incomplete = true)?;
            if pin.records() && !evidence.incomplete {
                evidence.session.include(&reads);
                evidence.incomplete = deadline.is_some();
                evidence.account(pin);
            }
            Ok(answer)
        })
    }
}
