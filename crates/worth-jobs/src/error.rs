//! Why a job was not dispatched, leased or admitted, or a webhook not
//! received, admitted or sent.
use std::fmt;

use http::StatusCode;

/// A refusal of this crate. A lease refusal never says more than which
/// fence refused it, so a worker learns nothing of other jobs.
#[derive(Clone, Debug)]
pub enum Error {
    /// The home refused a read or write.
    Home(worth_query_host::Error),
    /// Signing or verifying a lease failed.
    Signing(worth_sso::Error),
    /// A lease, question or value does not encode or decode.
    Codec(worth_value::Error),
    /// The lease is malformed, not signed by this host's key, or names
    /// another home, recovery epoch or job; or the agent a question was
    /// dispatched to may not read a file it hands over.
    LeaseRefused,
    /// The home's clock reached the lease's expiry.
    LeaseExpired,
    /// The lease names an attempt that is not the job's live one: it was
    /// reclaimed, fenced or reissued.
    StaleAttempt,
    /// The job already ended: completed, refused or dead-lettered, or its
    /// question no longer stands.
    JobEnded,
    /// The answer's check refused the value, and the job ended with it. The
    /// requester reads why from [`JobHost::refusal`](crate::JobHost::refusal).
    AnswerRefused,
    /// As many intake branches as the staging policy allows stand open;
    /// nothing was admitted. Land or reject one, then retry: a webhook
    /// stays accepted and its admission is retried by the effect ledger.
    StagingFull,
    /// A staged principal holds, itself or through a group, a right on
    /// the target that writes it, merges into it, approves for it, protects it
    /// or breaks glass on it. Nothing was admitted or mounted.
    StagingOverPrivileged,
    /// The staging policy requires a quorum and no principal other than
    /// the lander approved the intake's plan; nothing moved.
    QuorumRequired,
    /// No open intake of the policy has this branch.
    UnknownIntake,
    /// The same asked question has already been dispatched.
    JobExists,
    /// No job with this id, or no handler for its kind.
    UnknownJob,
    /// A webhook delivery's headers are missing or malformed, or no
    /// signature it carries verifies over its exact bytes. Every such
    /// refusal reads alike.
    WebhookRefused,
    /// A verified delivery's send time lies outside the provider's replay
    /// window of the home clock, too old or too far ahead.
    DeliveryOutsideWindow,
    /// A delivery's body exceeds the provider's limit.
    BodyTooLarge,
    /// The signed logical family or an individual payload is too large.
    FamilyTooLarge,
    /// The packed directory, promised coordinates or custody set disagree.
    PartsMismatch,
    /// A required family member has been released or cannot be verified.
    PartUnavailable,
    /// The inbox holds no delivery under this key.
    UnknownWebhook,
    /// The webhook ingress principal holds a grant outside the inbox: any
    /// grant but its own on `MAIN`, a grant on another branch or on a
    /// target the provider's admission writes. Nothing was mounted.
    IngressOverPrivileged,
    /// Options need a timeout of 1µs to [`MAX_JOB_TIMEOUT`](crate::MAX_JOB_TIMEOUT)
    /// and at least one attempt. Any deadline must be in the future. A kind
    /// is served once. A staging policy needs a safe branch prefix, room for
    /// an intake and a quorum only where the target's protection demands
    /// an approver.
    InvalidConfig,
    /// The local assignment receiver has closed.
    WorkerClosed,
    /// The report regresses or exceeds 100 percent.
    InvalidProgress,
    /// A plugin manifest is malformed, not signed by the trust root, or
    /// declares an unsafe id, provider or staging policy, a duplicate lane,
    /// provider or grant target, or an empty grant. Every refusal of its
    /// signature or encoding reads alike.
    ManifestRefused,
    /// A plugin manifest grants a right that administers a branch, merges,
    /// approves, forks, protects, breaks glass or deletes, or, for a staged
    /// plugin, commits or writes on `MAIN`. Nothing was installed.
    PluginOverPrivileged,
    /// Another manifest is installed, or being installed, under this id.
    PluginConflict,
    /// The plugin is suspended, or not yet active; a suspended plugin is
    /// never installed again.
    PluginInactive,
    /// No plugin is installed under this id.
    UnknownPlugin,
    /// The plugin's manifest does not declare this job lane or webhook
    /// provider, with this purpose, admission and principal.
    UndeclaredRoute,
    /// A stored job, plugin or inbox record holds an unknown or corrupt state.
    Corrupt,
}

/// Message and HTTP refusal statuses for one [`Error`] variant, kept in a
/// single table across display, webhook ingress and worker endpoints.
pub(crate) struct ErrorSpec {
    pub(crate) message: &'static str,
    pub(crate) webhook: StatusCode,
    pub(crate) worker: StatusCode,
}

impl ErrorSpec {
    const fn new(message: &'static str, webhook: StatusCode, worker: StatusCode) -> Self {
        Self {
            message,
            webhook,
            worker,
        }
    }
}

impl Error {
    #[rustfmt::skip]
    pub(crate) const fn spec(&self) -> ErrorSpec {
        use StatusCode as S;
        match self {
            Self::Home(_) => ErrorSpec::new("the home refused", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::Signing(_) => ErrorSpec::new("lease signing failed", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::Codec(_) => ErrorSpec::new("a job message does not decode", S::SERVICE_UNAVAILABLE, S::BAD_REQUEST),
            Self::LeaseRefused => ErrorSpec::new("the lease is not one this home issued", S::SERVICE_UNAVAILABLE, S::UNAUTHORIZED),
            Self::LeaseExpired => ErrorSpec::new("the lease expired; the job may be reissued", S::SERVICE_UNAVAILABLE, S::CONFLICT),
            Self::StaleAttempt => ErrorSpec::new("the lease's attempt was reclaimed; drop this result", S::SERVICE_UNAVAILABLE, S::CONFLICT),
            Self::JobEnded => ErrorSpec::new("the job already ended; drop this result", S::SERVICE_UNAVAILABLE, S::CONFLICT),
            Self::AnswerRefused => ErrorSpec::new("the answer's check refused this value; the job ended", S::SERVICE_UNAVAILABLE, S::UNPROCESSABLE_ENTITY),
            Self::StagingFull => ErrorSpec::new("every intake branch the policy allows is open; land or reject one", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::StagingOverPrivileged => ErrorSpec::new("the staged principal holds a right on the target that escapes its quarantine", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::QuorumRequired => ErrorSpec::new("landing the intake needs an approval by another principal", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::UnknownIntake => ErrorSpec::new("no open intake of the policy has that branch", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::JobExists => ErrorSpec::new("this question already has a job", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::UnknownJob => ErrorSpec::new("no job by this id or kind is served here", S::SERVICE_UNAVAILABLE, S::NOT_FOUND),
            Self::WebhookRefused => ErrorSpec::new("the webhook delivery does not verify", S::UNAUTHORIZED, S::SERVICE_UNAVAILABLE),
            Self::DeliveryOutsideWindow => ErrorSpec::new("the webhook delivery was sent outside the replay window", S::BAD_REQUEST, S::SERVICE_UNAVAILABLE),
            Self::FamilyTooLarge => ErrorSpec::new("the output family exceeds its limits", S::PAYLOAD_TOO_LARGE, S::PAYLOAD_TOO_LARGE),
            Self::PartsMismatch => ErrorSpec::new("the output parts do not match", S::BAD_REQUEST, S::BAD_REQUEST),
            Self::PartUnavailable => ErrorSpec::new("a required output is unavailable", S::SERVICE_UNAVAILABLE, S::CONFLICT),
            Self::BodyTooLarge => ErrorSpec::new("the payload exceeds its limit", S::PAYLOAD_TOO_LARGE, S::PAYLOAD_TOO_LARGE),
            Self::UnknownWebhook => ErrorSpec::new("the inbox holds no such delivery", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::IngressOverPrivileged => ErrorSpec::new("the webhook ingress principal holds a grant outside the inbox; nothing was mounted", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::InvalidProgress => ErrorSpec::new("progress must be monotone and at most 10000 basis points", S::SERVICE_UNAVAILABLE, S::BAD_REQUEST),
            Self::WorkerClosed => ErrorSpec::new("the worker stopped accepting assignments. Restart the receiver", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::InvalidConfig => ErrorSpec::new("a job needs a timeout of 1µs to fifteen minutes, at least one attempt and a future deadline if supplied. A kind is served once", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::ManifestRefused => ErrorSpec::new("the plugin manifest does not verify or validate", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::PluginOverPrivileged => ErrorSpec::new("the plugin manifest grants a right beyond least privilege", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::PluginConflict => ErrorSpec::new("another manifest is installed under this plugin id", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::PluginInactive => ErrorSpec::new("the plugin is suspended or not yet active", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::UnknownPlugin => ErrorSpec::new("no plugin is installed under this id", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::UndeclaredRoute => ErrorSpec::new("the plugin's manifest does not declare this lane or provider", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
            Self::Corrupt => ErrorSpec::new("a stored job, plugin or inbox record holds an unknown state", S::SERVICE_UNAVAILABLE, S::SERVICE_UNAVAILABLE),
        }
    }
}

impl Error {
    /// Whether a home refusal says the question or an authority behind the
    /// job no longer stands, rather than that the home could not decide.
    pub(crate) fn withdrawn(&self) -> bool {
        use worth_query_ops::OpsErrorExt;
        let Self::Home(error) = self else {
            return false;
        };
        error.closed_effect().is_some()
            || error.kind() == worth_query_host::RefusalKind::Authz
            || error.code() == "HOST_ANSWER_CLOSED"
            || error.not_found().is_some()
    }

    /// Why a question could not be handed to the agent it was sent to. The
    /// asker is told only that it could not be: neither which of the agent's
    /// rights is missing, nor which file it may not read.
    pub(crate) fn undelivered(error: worth_query_host::Error) -> Self {
        use worth_query_host::RefusalKind as Kind;
        if matches!(error.kind(), Kind::Authz | Kind::NotFound) {
            return Self::LeaseRefused;
        }
        Self::Home(error)
    }

    /// Neither loss of authority nor retirement identifies the cause to
    /// the worker. Preserve execution stops and unrelated storage failures.
    pub(crate) fn worker_refusal(self) -> Self {
        if self.withdrawn() {
            return Self::JobEnded;
        }
        if let Self::Home(error) = &self {
            if error.code() == "REL_LEASE_CHANGED" {
                return Self::LeaseExpired;
            }
            if error.code() == "HOST_ANSWER_REFUSED" {
                return Self::AnswerRefused;
            }
        }
        self
    }
}

impl From<worth_query_host::Error> for Error {
    fn from(error: worth_query_host::Error) -> Self {
        Self::Home(error)
    }
}

impl From<Error> for worth_query_host::Error {
    fn from(error: Error) -> Self {
        if let Error::Home(host) = error {
            return host;
        }
        Self::effect_handler(error.to_string())
    }
}

impl From<worth_query_decl::Error> for Error {
    fn from(error: worth_query_decl::Error) -> Self {
        Self::Home(error.into())
    }
}

impl From<worth_sso::Error> for Error {
    fn from(error: worth_sso::Error) -> Self {
        Self::Signing(error)
    }
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Codec(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.spec().message;
        if let Self::Home(error) = self {
            return write!(f, "{message}: {error}");
        }
        if let Self::Signing(error) = self {
            return write!(f, "{message}: {error}");
        }
        if let Self::Codec(error) = self {
            return write!(f, "{message}: {error}");
        }
        f.write_str(message)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Home(error) = self {
            return Some(error);
        }
        if let Self::Signing(error) = self {
            return Some(error);
        }
        if let Self::Codec(error) = self {
            return Some(error);
        }
        None
    }
}
