//! `POST /jobs/complete`: a remote worker's result, admitted exactly as
//! [`JobHost::complete_job`] admits a local one. The body is a
//! [`JobCompletion`]; the lease names the job's kind, which picks the
//! admission mounted for it.
use std::collections::BTreeMap;
use std::sync::Arc;

use bytes::Bytes;
use http::{Method, Response, StatusCode};
use worth_http::WorthHttpRouter;
use worth_query_decl::{Action, Declares, Effect, WorthBinaryValue, WorthProgram, Writes};
use worth_query_host::{CancellationToken, Draft};
use worth_value::{decode_admitted, DecodeBudget, InlineBytes};

use crate::{
    Error, JobAdmission, JobDispatch, JobHost, JobLeaseToken, JobProgram, JobRun, SignedJobLease,
    WorthJob,
};

/// Upload format: big-endian u16 lease length, signed lease, raw bytes.
/// Returns an encoded [`crate::JobBlob`].
pub const UPLOAD_PATH: &str = "/jobs/blob";
/// POST a [`JobHeartbeat`]. The reply is the replacement signed lease,
/// or an empty 200 when cancelling or after acknowledgement.
pub const HEARTBEAT_PATH: &str = "/jobs/heartbeat";
const MAX_LEASE_BYTES: usize = 8192;

/// A heartbeat, or acknowledgement once the worker has stopped.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.heartbeat")]
pub struct JobHeartbeat {
    pub lease: InlineBytes,
    pub progress: Option<crate::JobProgress>,
    pub acknowledge_cancel: bool,
}

/// Where completions are posted.
pub const COMPLETE_PATH: &str = "/jobs/complete";

use crate::MAX_COMPLETION_BYTES;

/// A worker's result: the lease it was given and its encoded output.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.completion")]
pub struct JobCompletion {
    pub lease: InlineBytes,
    pub output: InlineBytes,
}

/// What a landed completion answers; `replayed` when the same result of
/// the same attempt had already landed.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.completion_receipt")]
pub struct JobCompletionReceipt {
    pub job: [u8; 32],
    pub origin: u64,
    pub intake: Option<u64>,
    pub attempt: u64,
    pub replayed: bool,
}

type Completer<P> =
    dyn Fn(&JobHost<P>, JobLeaseToken, &[u8]) -> Result<JobAdmission, Error> + Send + Sync;

struct Lane<P> {
    complete: Box<Completer<P>>,
    limits: crate::job::UploadLimits,
}

/// The admissions one completion route serves, one per job kind.
pub struct JobCompletions<P> {
    host: JobHost<P>,
    kinds: BTreeMap<(u64, u64), Lane<P>>,
}

impl<P: JobProgram> JobHost<P> {
    /// A completion route with no kind mounted yet.
    pub fn completions(&self) -> JobCompletions<P> {
        JobCompletions {
            host: self.clone(),
            kinds: BTreeMap::new(),
        }
    }
}

impl<P: JobProgram> JobCompletions<P> {
    /// Admits completions of kind `J` through `admit`. Refused for a kind
    /// mounted twice or whose staging policy is invalid. The signed origin
    /// determines which protection applies when the result arrives.
    pub fn kind<J: WorthJob>(
        mut self,
        admit: impl Fn(&mut Draft<'_, P, J::Admit>, &J::Output, &crate::JobBlobs) -> Result<(), Error>
            + Send
            + Sync
            + 'static,
    ) -> Result<Self, Error>
    where
        P: Declares<Action, J::Admit> + Declares<Effect, JobDispatch<J>>,
        J::Admit: Writes<JobRun>,
    {
        self.host.require_admissible::<J>()?;
        let completer = move |host: &JobHost<P>, token, output: &[u8]| {
            let output = decode_admitted::<J::Output>(output, DecodeBudget::STORED)?;
            host.complete_job::<J>(token, &output, |d, o, b| admit(d, o, b))
        };
        let kind = (J::DESTINATION, J::OPERATION);
        if self
            .kinds
            .insert(
                kind,
                Lane {
                    complete: Box::new(completer),
                    limits: crate::job::UploadLimits::of::<J>()?,
                },
            )
            .is_some()
        {
            return Err(Error::InvalidConfig);
        }
        Ok(self)
    }

    /// Admits one completion body.
    pub fn complete(&self, body: &[u8]) -> Result<JobAdmission, Error> {
        if body.len() > MAX_COMPLETION_BYTES {
            return Err(Error::BodyTooLarge);
        }
        let completion = decode_admitted::<JobCompletion>(body, DecodeBudget::STORED)?;
        let lease = SignedJobLease::from_bytes(completion.lease.as_bytes());
        let token = self.host.verify(&lease)?;
        let completer = self.kinds.get(&token.kind()).ok_or(Error::LeaseRefused)?;
        (completer.complete)(&self.host, token, completion.output.as_bytes())
    }

    fn upload(&self, body: &[u8], stop: &CancellationToken) -> Result<Bytes, Error> {
        let [a, b, rest @ ..] = body else {
            return Err(Error::LeaseRefused);
        };
        let len = usize::from(u16::from_be_bytes([*a, *b]));
        if len > MAX_LEASE_BYTES {
            return Err(Error::LeaseRefused);
        }
        let (lease, bytes) = rest.split_at_checked(len).ok_or(Error::LeaseRefused)?;
        let token = self.host.verify(&SignedJobLease::from_bytes(lease))?;
        let lane = self.kinds.get(&token.kind()).ok_or(Error::LeaseRefused)?;
        let (blob, _) = self
            .host
            .stage_bytes(&token, bytes, lane.limits, Some(stop))?;
        Ok(Bytes::from(worth_value::encode_column(&blob)?.into_vec()))
    }

    fn heartbeat(&self, body: &[u8]) -> Result<Bytes, Error> {
        let request = decode_admitted::<JobHeartbeat>(body, DecodeBudget::STORED)?;
        let token = self
            .host
            .verify(&SignedJobLease::from_bytes(request.lease.as_bytes()))?;
        if !self.kinds.contains_key(&token.kind()) {
            return Err(Error::LeaseRefused);
        }
        if request.acknowledge_cancel {
            self.host.acknowledge_cancel(&token)?;
            return Ok(Bytes::new());
        }
        match self.host.heartbeat(&token, request.progress)? {
            crate::Heartbeat::Renewed(lease) => Ok(Bytes::copy_from_slice(lease.as_bytes())),
            crate::Heartbeat::Cancelling => Ok(Bytes::new()),
        }
    }

    fn mount_upload(self: &Arc<Self>, router: &mut WorthHttpRouter<P>) -> Result<(), Error> {
        let max = self
            .kinds
            .values()
            .map(|l| l.limits.chunk)
            .max()
            .unwrap_or(0);
        if max > 0 {
            let uploads = self.clone();
            router
                .async_protocol_route(
                    Method::POST,
                    UPLOAD_PATH,
                    max + MAX_LEASE_BYTES + 2,
                    move |_, body, _, stop| Ok(worker_reply(uploads.upload(&body, stop))),
                )
                .map_err(|_| Error::InvalidConfig)?;
        }
        Ok(())
    }

    /// Serve completion, binary upload and heartbeat off the reactor.
    /// Set the HTTP server body limit to accommodate the largest upload
    /// plus 8194 bytes for framing. Completion keeps its own 1 MiB cap.
    pub fn mount(self, router: &mut WorthHttpRouter<P>) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        let completions = Arc::new(self);
        completions.mount_upload(router)?;
        let control = completions.clone();
        router
            .async_protocol_route(
                Method::POST,
                HEARTBEAT_PATH,
                MAX_LEASE_BYTES + 128,
                move |_, body, _, _| Ok(worker_reply(control.heartbeat(&body))),
            )
            .map_err(|_| Error::InvalidConfig)?;
        let handler = move |_: &http::request::Parts, body: Bytes, _, _: &_| {
            Ok(reply(completions.complete(&body)))
        };
        router
            .async_protocol_route(Method::POST, COMPLETE_PATH, MAX_COMPLETION_BYTES, handler)
            .map_err(|_| Error::InvalidConfig)
    }
}

/// The answer to one completion: the receipt, or a status naming why it
/// did not land. A lease that does not verify reads alike whatever is
/// wrong with it.
fn reply(admitted: Result<JobAdmission, Error>) -> Response<Bytes> {
    worker_reply(admitted.and_then(|admission| {
        let receipt = JobCompletionReceipt {
            job: admission.job.to_bytes(),
            origin: admission.origin.get(),
            intake: admission.intake.map(|branch| branch.get()),
            attempt: admission.attempt,
            replayed: admission.stamp.is_none(),
        };
        Ok(Bytes::from(
            worth_value::encode_column(&receipt)?.into_vec(),
        ))
    }))
}

fn worker_reply(answer: Result<Bytes, Error>) -> Response<Bytes> {
    let (status, body) = match answer {
        Ok(bytes) => (StatusCode::OK, bytes),
        Err(error) => (refusal(&error), Bytes::new()),
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response
}

fn refusal(error: &Error) -> StatusCode {
    match error {
        Error::BodyTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        Error::Codec(_) | Error::InvalidProgress => StatusCode::BAD_REQUEST,
        Error::LeaseRefused => StatusCode::UNAUTHORIZED,
        Error::RefusedAuthority => StatusCode::FORBIDDEN,
        Error::LeaseExpired | Error::StaleAttempt | Error::JobEnded => StatusCode::CONFLICT,
        Error::UnknownJob => StatusCode::NOT_FOUND,
        Error::Home(_)
        | Error::Signing(_)
        | Error::StagingFull
        | Error::StagingOverPrivileged
        | Error::QuorumRequired
        | Error::UnknownIntake
        | Error::JobExists
        | Error::WebhookRefused
        | Error::DeliveryOutsideWindow
        | Error::UnknownWebhook
        | Error::IngressOverPrivileged
        | Error::InvalidConfig
        | Error::ManifestRefused
        | Error::PluginOverPrivileged
        | Error::PluginConflict
        | Error::PluginInactive
        | Error::UnknownPlugin
        | Error::UndeclaredRoute => StatusCode::SERVICE_UNAVAILABLE,
    }
}
