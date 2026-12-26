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
use worth_query_host::Draft;
use worth_value::{decode_admitted, DecodeBudget, InlineBytes};

use crate::{
    Error, JobAdmission, JobDispatch, JobHost, JobLeaseToken, JobProgram, JobRun, SignedJobLease,
    WorthJob,
};

/// Where completions are posted.
pub const COMPLETE_PATH: &str = "/jobs/complete";

/// The largest completion body the route reads.
pub const MAX_COMPLETION_BYTES: usize = 1 << 20;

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

/// The admissions one completion route serves, one per job kind.
pub struct JobCompletions<P> {
    host: JobHost<P>,
    kinds: BTreeMap<(u64, u64), Box<Completer<P>>>,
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
        admit: impl Fn(&mut Draft<'_, P, J::Admit>, &J::Output) -> Result<(), Error>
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
            host.complete_job::<J>(token, &output, |d, o| admit(d, o))
        };
        let kind = (J::DESTINATION, J::OPERATION);
        if self.kinds.insert(kind, Box::new(completer)).is_some() {
            return Err(Error::InvalidConfig);
        }
        Ok(self)
    }

    /// Admits one completion body.
    pub fn complete(&self, body: &[u8]) -> Result<JobAdmission, Error> {
        let completion = decode_admitted::<JobCompletion>(body, DecodeBudget::STORED)?;
        let lease = SignedJobLease::from_bytes(completion.lease.as_bytes());
        let token = self.host.verify(&lease)?;
        let completer = self.kinds.get(&token.kind()).ok_or(Error::LeaseRefused)?;
        completer(&self.host, token, completion.output.as_bytes())
    }

    /// Serves `POST /jobs/complete` on `router`, off the reactor.
    pub fn mount(self, router: &mut WorthHttpRouter<P>) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        let completions = Arc::new(self);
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
    let (status, body) = match admitted {
        Ok(admission) => {
            let receipt = JobCompletionReceipt {
                job: admission.job.to_bytes(),
                origin: admission.origin.get(),
                intake: admission.intake.map(|branch| branch.get()),
                attempt: admission.attempt,
                replayed: admission.stamp.is_none(),
            };
            match worth_value::encode_column(&receipt) {
                Ok(bytes) => (StatusCode::OK, Bytes::from(bytes.into_vec())),
                Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Bytes::new()),
            }
        }
        Err(error) => (refusal(&error), Bytes::new()),
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response
}

fn refusal(error: &Error) -> StatusCode {
    match error {
        Error::Codec(_) => StatusCode::BAD_REQUEST,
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
        | Error::BodyTooLarge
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
