//! The effect that carries a job to its worker: an ordinary inline message
//! of the home effect ledger, committed with the enqueue and claimed,
//! retried, probed and dead-lettered by the ledger like any other.
use std::marker::PhantomData;

use worth_query_decl::{Declares, Effect, Record, WorthAction, Writes};
use worth_query_host::{BranchId, Draft, EffectField, EffectInput, PrincipalId, WorthEffect};
use worth_value::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};

use crate::{Error, JobId, JobOptions, JobRun, WorthJob};

/// The dispatch of one job of kind `J`. The program lists
/// `JobDispatch<J>` in its `effects` for each kind it enqueues.
pub struct JobDispatch<J: WorthJob> {
    job: [u8; 32],
    input: J::Input,
    kind: PhantomData<fn() -> J>,
}

impl<J: WorthJob> JobDispatch<J> {
    pub(crate) fn job(&self) -> JobId {
        JobId::from_bytes(self.job)
    }

    pub(crate) fn input(&self) -> &J::Input {
        &self.input
    }
}

impl<J: WorthJob> WorthBinaryValue for JobDispatch<J> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.jobs.dispatch", 1)
        .__derived_field("job", <[u8; 32]>::FINGERPRINT)
        .__derived_field("input", <J::Input>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize =
        <[u8; 32]>::MIN_WIRE_BYTES.saturating_add(<J::Input>::MIN_WIRE_BYTES);

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.job)?;
        out.write(&self.input)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self {
            job: input.read()?,
            input: input.read()?,
            kind: PhantomData,
        })
    }
}

impl<J: WorthJob> WorthEffect for JobDispatch<J> {
    const DESTINATION: u64 = J::DESTINATION;
    const OPERATION: u64 = J::OPERATION;
}

/// A draft that may enqueue jobs of kind `J`: its program keeps job runs
/// and declares their dispatch, and its action writes them.
#[diagnostic::on_unimplemented(
    message = "this draft cannot enqueue `{J}`",
    note = "list `worth_jobs::JobRun` among the program's records, `JobDispatch<{J}>` among its effects, and declare `writes(worth_jobs::JobRun)` and `effect = external` on the action"
)]
// v2-guard: law-trait
pub trait EnqueuesJob<J: WorthJob> {
    #[doc(hidden)]
    fn origin(&self) -> (BranchId, u64, PrincipalId);
    #[doc(hidden)]
    fn resolve(&mut self, field: EffectField, agent: PrincipalId) -> Result<EffectInput, Error>;
    #[doc(hidden)]
    fn stage(
        &mut self,
        inputs: Vec<EffectInput>,
        run: JobRun,
        dispatch: &JobDispatch<J>,
        max_attempts: u32,
    ) -> Result<(), Error>;
}

impl<P, A, J> EnqueuesJob<J> for Draft<'_, P, A>
where
    J: WorthJob,
    P: Declares<Record, JobRun> + Declares<Effect, JobDispatch<J>>,
    A: WorthAction + Writes<JobRun>,
{
    fn resolve(&mut self, field: EffectField, agent: PrincipalId) -> Result<EffectInput, Error> {
        self.effect_input(field, agent, J::PURPOSE)
            .map_err(|_| Error::LeaseRefused)
    }
    fn origin(&self) -> (BranchId, u64, PrincipalId) {
        let (branch, ordinal) = self.effect_origin();
        (branch, ordinal, self.principal())
    }
    fn stage(
        &mut self,
        inputs: Vec<EffectInput>,
        run: JobRun,
        dispatch: &JobDispatch<J>,
        max_attempts: u32,
    ) -> Result<(), Error> {
        if let Some(existing) = self.record::<JobRun>(&dispatch.job().key()?)? {
            existing.validate_state()?;
            return Err(Error::JobExists);
        }
        self.put_record(run)?;
        Ok(self.send_with_inputs(dispatch, max_attempts, inputs)?)
    }
}

/// Enqueues `input` as a job of kind `J` in `draft`'s own commit: its
/// record lands pending and its dispatch effect lands with it, so the job
/// exists exactly when the action's commit does. The worker never sees a
/// transaction; its result comes back through a fenced admission.
pub fn enqueue<J: WorthJob>(
    draft: &mut impl EnqueuesJob<J>,
    input: &J::Input,
    options: JobOptions,
) -> Result<JobId, Error> {
    enqueue_with_inputs::<J>(draft, input, options, &[])
}

/// Enqueue ordered source fields. Each slot is resolved under the requester
/// and the job audience in this commit. Workers receive job-scoped handles.
pub fn enqueue_with_inputs<J: WorthJob>(
    draft: &mut impl EnqueuesJob<J>,
    input: &J::Input,
    options: JobOptions,
    fields: &[EffectField],
) -> Result<JobId, Error> {
    J::ADMISSION.staging()?;
    if J::MAX_INPUT_BLOBS > EffectInput::LIMIT
        || J::MAX_DOWNLOAD_CHUNK_BYTES > crate::MAX_UPLOAD_BYTES
        || (J::MAX_INPUT_BLOBS > 0 && J::MAX_DOWNLOAD_CHUNK_BYTES == 0)
    {
        return Err(Error::InvalidConfig);
    }
    if fields.len() > J::MAX_INPUT_BLOBS {
        return Err(Error::BodyTooLarge);
    }
    let mut inputs = Vec::with_capacity(fields.len());
    let mut total = 0_u64;
    for &field in fields {
        let source = draft.resolve(field, options.authority.agent())?;
        let size = source.blob().length();
        total = total.checked_add(size).ok_or(Error::BodyTooLarge)?;
        if size > J::MAX_INPUT_BLOB_BYTES || total > J::MAX_INPUT_BYTES {
            return Err(Error::BodyTooLarge);
        }
        inputs.push(source);
    }
    let lease = options.lease_micros()?;
    let encoded = worth_value::encode_column(input)?;
    let origin = draft.origin();
    let job = JobId::of_encoded::<J>(origin.0, encoded.as_bytes()).bind(&inputs);
    let run = JobRun::pending::<J>(job, origin, encoded.as_bytes(), options.authority, lease)?;
    let dispatch = JobDispatch {
        job: job.to_bytes(),
        input: input.clone(),
        kind: PhantomData,
    };
    draft.stage(inputs, run, &dispatch, options.max_attempts)?;
    Ok(job)
}
