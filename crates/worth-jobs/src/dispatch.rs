//! The effect that carries an asked question to its worker: an ordinary
//! inline message of the home effect ledger, committed with the ask and
//! claimed, retried, probed and dead-lettered by the ledger like any other.
use crate::record::{RunControl, RunState};
use std::marker::PhantomData;

use worth_query_decl::lowering::WorthEffect;
use worth_query_decl::lowering::{Declares, Effect, Entity, QuestionOf, WorthAction};
use worth_query_host::{Asked, Draft};
use worth_query_ops::{OpsDraftAdvancedExt, OpsDraftExt};
use worth_value::{
    decode_admitted, ColumnReader, ColumnWriter, DecodeBudget, RawBytes, TypeFingerprint,
    WorthBinaryValue,
};

use crate::record::Origin;

use crate::{Error, JobId, JobOptions, JobRun, WorthJob};

/// The dispatch of one job of kind `J`. The program lists
/// `JobDispatch<J>` in its `effects` for each kind it dispatches.
pub struct JobDispatch<J: WorthJob> {
    job: [u8; 32],
    /// The question's output column, exactly as the ask recorded it.
    question: RawBytes,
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
        <[u8; 32]>::MIN_WIRE_BYTES.saturating_add(RawBytes::MIN_WIRE_BYTES);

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

impl<J: WorthJob> worth_query_decl::__macro::WorthDeclaration for JobDispatch<J> {
    type Kind = worth_query_decl::lowering::Effect;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Effect(
            worth_query_decl::lowering::EffectDecl::of::<Self>(),
        );
}

impl<P: crate::JobProgram> crate::JobHost<P> {
    /// Dispatch the question in the asking commit, under this home's ledger grant.
    pub fn dispatch<J: WorthJob>(
        &self,
        draft: &mut Draft<'_, P, impl WorthAction>,
        asked: &Asked<J::Answer>,
        options: JobOptions,
    ) -> Result<JobId, Error>
    where
        P: Declares<Effect, JobDispatch<J>> + Declares<Entity, J::Answer>,
    {
        J::ADMISSION.staging()?;
        let attempt = crate::JobLimits::of::<P, J>()?.attempt(options)?;
        let agent = options.authority.agent();
        let inputs = (draft.asked_inputs(asked, agent, J::PURPOSE)).map_err(Error::undelivered)?;
        let (branch, ordinal) = draft.effect_origin();
        let row = asked.row().id();
        let job = JobId::for_row::<J>(branch, row);
        if let Some(existing) = draft.platform_record::<JobRun>(&self.0.grant, &job.key()?)? {
            existing.validate_state()?;
            return Err(Error::JobExists);
        }
        let origin = Origin {
            branch,
            ordinal,
            requester: draft.principal(),
            requested_for: draft.purpose(),
            row,
        };
        let question = asked.question().clone();
        let run =
            JobRun::pending::<J>(job, origin, question.as_bytes(), options.authority, attempt)?;
        draft.put_platform_record(&self.0.grant, run)?;
        let message = JobDispatch::<J> {
            job: job.to_bytes(),
            question,
            kind: PhantomData,
        };
        draft.send_with_inputs(&message, options.max_attempts, inputs)?;
        Ok(job)
    }
}
