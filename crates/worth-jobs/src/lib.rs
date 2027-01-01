//! External jobs for WORTH programs. An action asks a question and
//! dispatches it to a typed job in the same commit; the home's effect ledger claims, retries, probes and
//! dead-letters its dispatch; each attempt carries a lease signed by
//! ML-DSA-65 and Ed25519 that binds the home, its recovery epoch, the
//! attempt's claim generation and the job; and the value it returns lands
//! only as the answer to that question, in a fenced commit, while the
//! question still stands at the head it lands on and the job's authority on
//! the home clock. A worker writes nothing else. A remote plugin enters only
//! through [`PluginHost`]: installed from a publisher-signed
//! [`PluginManifest`] with least grants, served only its declared lanes
//! and providers, and severed on every plane by one suspension.
//!
//! ```
//! use std::sync::Arc;
//! use worth_jobs::{Error, JobHost, JobRun, SignedJobLease};
//! use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};
//! use worth_query_decl::{EntityId, Timestamp};
//! use worth_query_host::KmsScope;
//! use worth_query_open::LocalKmsProvider;
//! use worth_value::{MasterKey, SecretBinding};
//! # use worth_query_host::HomeId;
//! # use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
//! worth_program! {
//!     pub struct Desk;
//!     name: "desk",
//!     declare: [JobRun],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new())
//! }
//! # let home_id = HomeId::from_bytes([1; 16]);
//! # let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
//! # let config = HomeConfig::new(home_id, clock, CursorKey::new([7; 32]));
//! # let (home, _) = HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config).open()?;
//! # let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([7; 32]));
//! # let scope = KmsScope::new("desk.jobs")?;
//! let binding = SecretBinding { home: home_id, entity: EntityId::from_le_bytes([0; 16]),
//!     aspect: "desk.lease_key", field: "seeds", scope: &scope };
//! let (signer, _sealed) = worth_sso::HybridSigningKey::create(&kms, binding)?;
//! let jobs = JobHost::open(home, signer)?;
//! // Only a lease this host signed, for this home and epoch, is a token.
//! let forged = SignedJobLease::from_bytes(&[0; 64]);
//! assert!(matches!(jobs.verify(&forged), Err(Error::LeaseRefused)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod admission;
mod admit;
mod basis;
mod blobs;
mod control;
mod dispatch;
mod error;
mod family;
mod family_custody;
mod host;
mod http;
mod inbox;
mod inbox_quarantine;
mod ingress;
mod intake_records;
mod job;
mod job_quarantine;
mod kernel;
mod lease;
mod outbound;
mod plugin;
mod record;
mod serve;
mod staging;
mod supply;
mod uploads;
mod verify;
mod webhook;
mod wire;
mod worker;
pub use worker::{serve, WorkerJob};

pub use admission::admit_direct;
pub use admit::JobAdmission;
pub use blobs::{JobInput, MAX_DOWNLOAD_BYTES};
pub use control::Heartbeat;
pub use dispatch::{JobDispatch, JobDispatcher};
pub use error::Error;
pub use family::{pack_v1, FamilyManifest};
pub use family_custody::{release_parts, require_family, HistoricalChunk, Parts, ReadPin};
pub use host::{JobHost, JobProgram};
pub use http::{
    JobCompletion, JobCompletionReceipt, JobCompletions, JobDownload, JobHeartbeat, COMPLETE_PATH,
    DOWNLOAD_PATH, HEARTBEAT_PATH, MAX_COMPLETION_BODY_BYTES, UPLOAD_PATH,
};
pub use inbox::{
    AppendWebhook, Correlation, ExternalCursor, InboxKey, InboxStatus, RejectReason,
    WebhookDelivery, WebhookInbox, WebhookReply,
};
pub use inbox_quarantine::admit_staged;
pub use ingress::{Dedupe, WebhookConfig, WebhookMount, WebhookReceipt, WorthWebhookIngress};
pub use job::{
    AdmissionMode, FamilyLimits, JobAuthority, JobLimits, JobOptions, JobProgress, StagingPolicy,
    ValueOf, WorthJob, MAX_COMPLETION_BYTES, MAX_JOB_TIMEOUT, MAX_UPLOAD_BYTES,
};
pub use lease::{JobLeaseToken, SignedJobLease};
pub use outbound::{OutboundSigner, OutboundWebhooks, SignedWebhook, EFFECT_HEADER};
pub use plugin::{
    GrantSpec, InstalledPlugin, PluginAdmission, PluginHost, PluginId, PluginManifest,
    PluginManifestSpec, PluginProgram, PluginRecord, PluginSection, PluginSession, PluginState,
    SectionSchema, VerifiedPluginManifest, WebhookRouteSpec,
};
pub use record::{IntakeDisposition, JobId, JobRun, JobStatus};
pub use serve::LeasedJob;
pub use staging::Intakes;
pub use uploads::{JobBlob, PartIdentity};
pub use verify::{
    sign_webhook_request, Ed25519WebhookVerifier, HmacAlg, HmacVerifier, HybridWebhookVerifier,
    SealedSecret, WebhookVerifier,
};
pub use webhook::{ExternalVersion, InboxDelivery, OutOfOrderPolicy, WebhookProgram, WorthWebhook};
pub use wire::{
    EventId, ProviderId, Signature, SignatureVersion, Signatures, WebhookHeaders, DEFAULT_MAX_BODY,
    DEFAULT_REPLAY_WINDOW, MAX_WEBHOOK_BODY,
};
pub use worth_query_decl::lowering::JobAnswered;
pub use worth_query_decl::lowering::{FamilyAnswer, PartLayout};
pub use worth_query_ops::HomeWorkerBuilder;
pub use worth_sso::{HybridSigningKey, MasterKey, SecretBinding, SecretEnvelope};
