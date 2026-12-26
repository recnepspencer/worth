//! Why a job was not enqueued, leased or admitted, or a webhook not
//! received, admitted or sent.
use std::fmt;

/// A refusal of this crate. A lease refusal never says more than which
/// fence refused it, so a worker learns nothing of other jobs.
#[derive(Clone, Debug)]
pub enum Error {
    /// The home refused a read or write.
    Home(worth_query_host::Error),
    /// Signing or verifying a lease failed.
    Signing(worth_sso::Error),
    /// A lease, input or output does not encode or decode.
    Codec(worth_value::Error),
    /// The lease is malformed, not signed by this host's key, or names
    /// another home, recovery epoch or job.
    LeaseRefused,
    /// The home's clock reached the lease's expiry.
    LeaseExpired,
    /// The lease names an attempt that is not the job's live one: it was
    /// reclaimed, fenced or reissued.
    StaleAttempt,
    /// The job already ended: completed, refused or dead-lettered.
    JobEnded,
    /// The job's authority no longer stands at admission: its agent or the
    /// principal that delegated to it is deactivated, or the delegated
    /// grant is revoked or out of its window. Nothing landed.
    RefusedAuthority,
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
    /// A job with this input is already enqueued in this home. Put an
    /// identifier in the input to enqueue identical work twice.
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
    /// The inbox holds no delivery under this key.
    UnknownWebhook,
    /// The webhook ingress principal holds a grant outside the inbox: any
    /// grant but its own on `MAIN`, a grant on another branch or on a
    /// target the provider's admission writes. Nothing was mounted.
    IngressOverPrivileged,
    /// Options need a timeout of 1µs to [`MAX_JOB_TIMEOUT`](crate::MAX_JOB_TIMEOUT)
    /// and at least one attempt, and a kind is served once; a staging
    /// policy needs a safe branch prefix and room for an intake, and a
    /// quorum only where the target's protection demands an approver.
    InvalidConfig,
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
}

impl Error {
    /// What a home refusal of the standing a commit relied on tells the
    /// worker: a missing right refuses its authority, a dispatch settled,
    /// parked or withdrawn ended the job, and a lease that lapsed before the
    /// seal expired. Any other refusal is itself.
    pub(crate) fn of_standing(self) -> Self {
        let Self::Home(refused) = self else {
            return self;
        };
        if matches!(refused, worth_query_host::Error::LeaseChanged) {
            Self::LeaseExpired
        } else if refused.closed_effect().is_some() {
            Self::JobEnded
        } else if refused.kind() == worth_query_host::RefusalKind::Authz {
            Self::RefusedAuthority
        } else {
            Self::Home(refused)
        }
    }
}

impl From<worth_query_host::Error> for Error {
    fn from(error: worth_query_host::Error) -> Self {
        Self::Home(error)
    }
}

impl From<Error> for worth_query_host::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::Home(host) => host,
            other @ (Error::Signing(_)
            | Error::Codec(_)
            | Error::LeaseRefused
            | Error::LeaseExpired
            | Error::StaleAttempt
            | Error::JobEnded
            | Error::RefusedAuthority
            | Error::StagingFull
            | Error::StagingOverPrivileged
            | Error::QuorumRequired
            | Error::UnknownIntake
            | Error::JobExists
            | Error::UnknownJob
            | Error::WebhookRefused
            | Error::DeliveryOutsideWindow
            | Error::BodyTooLarge
            | Error::UnknownWebhook
            | Error::IngressOverPrivileged
            | Error::InvalidConfig
            | Error::InvalidProgress
            | Error::ManifestRefused
            | Error::PluginOverPrivileged
            | Error::PluginConflict
            | Error::PluginInactive
            | Error::UnknownPlugin
            | Error::UndeclaredRoute) => Self::EffectHandler {
                reason: other.to_string().into(),
            },
        }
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
        match self {
            Self::Home(error) => write!(f, "the home refused: {error}"),
            Self::Signing(error) => write!(f, "lease signing failed: {error}"),
            Self::Codec(error) => write!(f, "a job message does not decode: {error}"),
            Self::LeaseRefused => f.write_str("the lease is not one this home issued"),
            Self::LeaseExpired => f.write_str("the lease expired; the job will be reissued"),
            Self::StaleAttempt => {
                f.write_str("the lease's attempt was reclaimed; drop this result")
            }
            Self::JobEnded => f.write_str("the job already ended; drop this result"),
            Self::RefusedAuthority => f.write_str(
                "the job's authority no longer stands; its result was refused and nothing landed",
            ),
            Self::StagingFull => {
                f.write_str("every intake branch the policy allows is open; land or reject one")
            }
            Self::StagingOverPrivileged => f.write_str(
                "the staged principal holds a right on the target that escapes its quarantine",
            ),
            Self::QuorumRequired => {
                f.write_str("landing the intake needs an approval by another principal")
            }
            Self::UnknownIntake => f.write_str("no open intake of the policy has that branch"),
            Self::JobExists => f.write_str(
                "a job with this input is already enqueued; add an identifier to the input",
            ),
            Self::UnknownJob => f.write_str("no job by this id or kind is served here"),
            Self::WebhookRefused => f.write_str("the webhook delivery does not verify"),
            Self::DeliveryOutsideWindow => {
                f.write_str("the webhook delivery was sent outside the replay window")
            }
            Self::BodyTooLarge => f.write_str("the payload exceeds its limit"),
            Self::UnknownWebhook => f.write_str("the inbox holds no such delivery"),
            Self::IngressOverPrivileged => f.write_str(
                "the webhook ingress principal holds a grant outside the inbox; nothing was mounted",
            ),
            Self::InvalidProgress => f.write_str("progress must be monotone and at most 10000 basis points"),
            Self::InvalidConfig => f.write_str(
                "a job needs a timeout of 1µs to fifteen minutes and at least one attempt, and a kind is served once",
            ),
            Self::ManifestRefused => f.write_str("the plugin manifest does not verify or validate"),
            Self::PluginOverPrivileged => {
                f.write_str("the plugin manifest grants a right beyond least privilege")
            }
            Self::PluginConflict => {
                f.write_str("another manifest is installed under this plugin id")
            }
            Self::PluginInactive => f.write_str("the plugin is suspended or not yet active"),
            Self::UnknownPlugin => f.write_str("no plugin is installed under this id"),
            Self::UndeclaredRoute => {
                f.write_str("the plugin's manifest does not declare this lane or provider")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Home(error) => Some(error),
            Self::Signing(error) => Some(error),
            Self::Codec(error) => Some(error),
            Self::LeaseRefused
            | Self::LeaseExpired
            | Self::StaleAttempt
            | Self::JobEnded
            | Self::RefusedAuthority
            | Self::StagingFull
            | Self::StagingOverPrivileged
            | Self::QuorumRequired
            | Self::UnknownIntake
            | Self::JobExists
            | Self::UnknownJob
            | Self::WebhookRefused
            | Self::DeliveryOutsideWindow
            | Self::BodyTooLarge
            | Self::UnknownWebhook
            | Self::IngressOverPrivileged
            | Self::InvalidProgress
            | Self::InvalidConfig
            | Self::ManifestRefused
            | Self::PluginOverPrivileged
            | Self::PluginConflict
            | Self::PluginInactive
            | Self::UnknownPlugin
            | Self::UndeclaredRoute => None,
        }
    }
}
