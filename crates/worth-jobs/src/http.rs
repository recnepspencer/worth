//! `POST /jobs/complete`: a remote worker's result, admitted exactly as
//! [`JobHost::complete_job`] admits a local one. The body is a
//! [`JobCompletion`]; the lease names the job's kind, which picks the
//! admission mounted for it.
use std::collections::BTreeMap;
use std::sync::Arc;

use bytes::Bytes;
use http::{Method, Response, StatusCode};
use worth_http::WorthHttpRouter;
use worth_query_decl::{Action, Declares, Effect, Entity, WorthBinaryValue, WorthProgram, Writes};
use worth_query_host::{CancellationToken, Draft};
use worth_value::{decode_admitted, DecodeBudget, InlineBytes};

use crate::{
    Error, JobAdmission, JobDispatch, JobHost, JobLeaseToken, JobProgram, JobRun, SignedJobLease,
    WorthJob,
};

/// POST a binary [`JobDownload`]. A successful reply is the raw range.
pub const DOWNLOAD_PATH: &str = "/jobs/input";

/// A range in one declared input, authorized solely by the signed lease.
// v2-guard: plain-data
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.download")]
pub struct JobDownload {
    pub lease: InlineBytes,
    pub input: crate::JobInput,
    pub offset: u64,
    pub length: u64,
}

/// Upload format: big-endian u16 lease length, signed lease, raw bytes.
/// Returns an encoded [`crate::JobBlob`].
pub const UPLOAD_PATH: &str = "/jobs/blob";
/// POST a [`JobHeartbeat`]. The reply is the replacement signed lease,
/// or an empty 200 when cancelling or after acknowledgement.
pub const HEARTBEAT_PATH: &str = "/jobs/heartbeat";
const MAX_LEASE_BYTES: usize = 8192;

/// A heartbeat, or acknowledgement once the worker has stopped.
#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.jobs.heartbeat")]
#[repr(u8)]
pub enum JobHeartbeat {
    /// Renew the lease and optionally report monotone progress.
    Progress {
        lease: InlineBytes,
        progress: Option<crate::JobProgress>,
    } = 0,
    /// Acknowledge cancellation once the worker has stopped.
    CancelAck { lease: InlineBytes } = 1,
}

/// Where completions are posted.
pub const COMPLETE_PATH: &str = "/jobs/complete";

/// Column tag and the two length prefixes, plus the largest signed lease.
const COMPLETION_OVERHEAD: usize =
    size_of::<u64>() + JobCompletion::MIN_WIRE_BYTES + MAX_LEASE_BYTES;
/// Largest framed request, including the signed lease and encoded output.
pub const MAX_COMPLETION_BODY_BYTES: usize = crate::MAX_COMPLETION_BYTES + COMPLETION_OVERHEAD;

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

type Downloader<P> =
    fn(&JobHost<P>, &JobLeaseToken, JobDownload, &CancellationToken) -> Result<Bytes, Error>;

struct Lane<P> {
    download: Downloader<P>,
    complete: Box<Completer<P>>,
    limits: crate::JobLimits,
    chunk: usize,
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
        self,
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
        self.register::<J>(false, Box::new(completer))
    }

    /// Serve typed packed results through the same lease and admission as local workers.
    pub fn family<J: crate::FamilyJob>(self) -> Result<Self, Error>
    where
        P: Declares<Action, J::Admit>
            + Declares<Effect, JobDispatch<J>>
            + Declares<Entity, J::Answer>
            + Declares<Entity, <J::Answer as crate::FamilyAnswer>::Part>,
        J::Admit:
            Writes<JobRun> + Writes<J::Answer> + Writes<<J::Answer as crate::FamilyAnswer>::Part>,
    {
        self.host.require_admissible::<J>()?;
        self.register::<J>(true, Box::new(JobHost::complete_packed::<J>))
    }

    fn register<J: WorthJob>(
        mut self,
        packed: bool,
        completer: Box<Completer<P>>,
    ) -> Result<Self, Error> {
        let limits = crate::JobLimits::of::<J>()?;
        if !crate::kernel::completion_mode(true, limits.family.is_some(), packed) {
            return Err(Error::InvalidConfig);
        }
        let kind = (J::DESTINATION, J::OPERATION);
        if self
            .kinds
            .insert(
                kind,
                Lane {
                    complete: completer,
                    download: |host, token, request, stop| {
                        let (bytes, _) = host.download_range::<J>(
                            token,
                            request.input,
                            request.offset,
                            request.length,
                            Some(stop),
                        )?;
                        Ok(Bytes::from(bytes))
                    },
                    limits,
                    chunk: J::MAX_BLOB_CHUNK_BYTES,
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
        if body.len() > MAX_COMPLETION_BODY_BYTES {
            return Err(Error::BodyTooLarge);
        }
        let completion = decode_admitted::<JobCompletion>(body, DecodeBudget::STORED)?;
        if completion.output.len() > crate::MAX_COMPLETION_BYTES
            || completion.lease.len() > MAX_LEASE_BYTES
        {
            return Err(Error::BodyTooLarge);
        }
        let lease = SignedJobLease::from_bytes(completion.lease.as_bytes());
        let token = self.host.verify(&lease)?;
        let completer = self.kinds.get(&token.kind()).ok_or(Error::LeaseRefused)?;
        if completion.output.len() > completer.limits.max_completion_bytes {
            return Err(Error::BodyTooLarge);
        }
        (completer.complete)(&self.host, token, completion.output.as_bytes())
    }

    fn download(&self, body: &[u8], stop: &CancellationToken) -> Result<Bytes, Error> {
        let request = decode_admitted::<JobDownload>(body, DecodeBudget::STORED)?;
        let token = self
            .host
            .verify(&SignedJobLease::from_bytes(request.lease.as_bytes()))?;
        let lane = self.kinds.get(&token.kind()).ok_or(Error::LeaseRefused)?;
        (lane.download)(&self.host, &token, request, stop)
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
        let (blob, _) =
            self.host
                .stage_bytes(&token, bytes, lane.limits, lane.chunk, Some(stop))?;
        Ok(Bytes::from(worth_value::encode_column(&blob)?.into_vec()))
    }

    fn heartbeat(&self, body: &[u8]) -> Result<Bytes, Error> {
        let request = decode_admitted::<JobHeartbeat>(body, DecodeBudget::STORED)?;
        let (lease, progress, cancel_ack) = match request {
            JobHeartbeat::Progress { lease, progress } => (lease, progress, false),
            JobHeartbeat::CancelAck { lease } => (lease, None, true),
        };
        let token = self
            .host
            .verify(&SignedJobLease::from_bytes(lease.as_bytes()))?;
        if !self.kinds.contains_key(&token.kind()) {
            return Err(Error::LeaseRefused);
        }
        if cancel_ack {
            self.host.acknowledge_cancel(&token)?;
            return Ok(Bytes::new());
        }
        match self.host.heartbeat(&token, progress)? {
            crate::Heartbeat::Renewed(lease) => Ok(Bytes::copy_from_slice(lease.as_bytes())),
            crate::Heartbeat::Cancelling => Ok(Bytes::new()),
        }
    }

    fn mount_upload(self: &Arc<Self>, router: &mut WorthHttpRouter<P>) -> Result<(), Error> {
        let max = self.kinds.values().map(|l| l.chunk).max().unwrap_or(0);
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
    /// Use `router.required_body_bytes()` for the HTTP admission budget
    /// after mounting. The route includes framing in addition to the output.
    pub fn mount(self, router: &mut WorthHttpRouter<P>) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        let completions = Arc::new(self);
        completions.mount_upload(router)?;
        let downloads = completions.clone();
        router
            .async_protocol_route(
                Method::POST,
                DOWNLOAD_PATH,
                MAX_LEASE_BYTES + 128,
                move |_, body, _, stop| Ok(worker_reply(downloads.download(&body, stop))),
            )
            .map_err(|_| Error::InvalidConfig)?;
        let control = completions.clone();
        router
            .async_protocol_route(
                Method::POST,
                HEARTBEAT_PATH,
                MAX_LEASE_BYTES + 128,
                move |_, body, _, _| Ok(worker_reply(control.heartbeat(&body))),
            )
            .map_err(|_| Error::InvalidConfig)?;
        let body_limit = completions
            .kinds
            .values()
            .map(|lane| lane.limits.max_completion_bytes)
            .max()
            .unwrap_or(0)
            + COMPLETION_OVERHEAD;
        let handler = move |_: &http::request::Parts, body: Bytes, _, _: &_| {
            Ok(reply(completions.complete(&body)))
        };
        router
            .async_protocol_route(Method::POST, COMPLETE_PATH, body_limit, handler)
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
        Err(error) => (error.spec().worker, Bytes::new()),
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response
}
