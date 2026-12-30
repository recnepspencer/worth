//! The effect that carries an asked question to its worker: an ordinary
//! inline message of the home effect ledger, committed with the ask and
//! claimed, retried, probed and dead-lettered by the ledger like any other.
use std::marker::PhantomData;

use worth_query_decl::{Declares, Effect, Entity, QuestionOf, Record, WorthAction, WorthProgram};
use worth_query_host::{Asked, Draft, WorthEffect};
use worth_value::{
    decode_admitted, ColumnReader, ColumnWriter, DecodeBudget, InlineBytes, TypeFingerprint,
    WorthBinaryValue,
};

use crate::record::Origin;
use crate::record::PERMIT;
use crate::{Error, JobId, JobOptions, JobRun, WorthJob};

/// The dispatch of one job of kind `J`. The program lists
/// `JobDispatch<J>` in its `effects` for each kind it dispatches.
pub struct JobDispatch<J: WorthJob> {
    job: [u8; 32],
    /// The question's output column, exactly as the ask recorded it.
    question: InlineBytes,
    kind: PhantomData<fn() -> J>,
}

impl<J: WorthJob> JobDispatch<J> {
    pub(crate) fn job(&self) -> JobId {
        JobId::from_bytes(self.job)
    }

    pub(crate) fn asked(&self) -> &[u8] {
        self.question.as_bytes()
    }

    pub(crate) fn question(&self) -> Result<QuestionOf<J::Answer>, Error> {
        Ok(decode_admitted(self.asked(), DecodeBudget::STORED)?)
    }
}

impl<J: WorthJob> WorthBinaryValue for JobDispatch<J> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.jobs.dispatch", 2)
        .__derived_field("job", <[u8; 32]>::FINGERPRINT)
        .__derived_field("question", <QuestionOf<J::Answer>>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize =
        <[u8; 32]>::MIN_WIRE_BYTES.saturating_add(InlineBytes::MIN_WIRE_BYTES);

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.job)?;
        out.write(&self.question)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self {
            job: input.read()?,
            question: input.read()?,
            kind: PhantomData,
        })
    }
}

impl<J: WorthJob> WorthEffect for JobDispatch<J> {
    const DESTINATION: u64 = J::DESTINATION;
    const OPERATION: u64 = J::OPERATION;
}

/// A draft that may dispatch jobs of kind `J`: its program keeps job runs
/// and declares their dispatch. Its action declares `effect = external`.
#[diagnostic::on_unimplemented(
    message = "this draft cannot dispatch `{J}`",
    note = "list `worth_jobs::JobRun` among the program's records and `JobDispatch<{J}>` among its effects, and declare `effect = external` on the action"
)]
// v2-guard: law-trait
pub trait DispatchesJob<J: WorthJob> {
    #[doc(hidden)]
    fn dispatch(&mut self, asked: &Asked<J::Answer>, options: JobOptions) -> Result<JobId, Error>;
}

impl<P, W, J> DispatchesJob<J> for Draft<'_, P, W>
where
    J: WorthJob,
    P: WorthProgram
        + Declares<Record, JobRun>
        + Declares<Effect, JobDispatch<J>>
        + Declares<Entity, J::Answer>,
    W: WorthAction,
{
    fn dispatch(&mut self, asked: &Asked<J::Answer>, options: JobOptions) -> Result<JobId, Error> {
        J::ADMISSION.staging()?;
        let attempt = crate::JobLimits::of::<P, J>()?.attempt(options)?;
        let agent = options.authority.agent();
        let inputs = (self.asked_inputs(asked, agent, J::PURPOSE)).map_err(Error::undelivered)?;
        let (branch, ordinal) = self.effect_origin();
        let row = asked.row().id();
        let job = JobId::for_row::<J>(branch, row);
        if let Some(existing) = self.platform_record::<JobRun>(&PERMIT, &job.key()?)? {
            existing.validate_state()?;
            return Err(Error::JobExists);
        }
        let origin = Origin {
            branch,
            ordinal,
            requester: self.principal(),
            requested_for: self.purpose(),
            row,
        };
        let question = asked.question().clone();
        let run =
            JobRun::pending::<J>(job, origin, question.as_bytes(), options.authority, attempt)?;
        self.put_platform_record(&PERMIT, run)?;
        let message = JobDispatch::<J> {
            job: job.to_bytes(),
            question,
            kind: PhantomData,
        };
        self.send_with_inputs(&message, options.max_attempts, inputs)?;
        Ok(job)
    }
}

/// Sends the question `draft` just asked to a worker of kind `J`, in the
/// commit that asks it, so the job exists exactly when the question does.
/// The worker is given the question's output and nothing else; every blob it
/// holds is handed over under the job's own lease, once both the asker and
/// the job's agent may read it. Asking again is another row and another job.
pub fn dispatch<J: WorthJob>(
    draft: &mut impl DispatchesJob<J>,
    asked: &Asked<J::Answer>,
    options: JobOptions,
) -> Result<JobId, Error> {
    draft.dispatch(asked, options)
}
