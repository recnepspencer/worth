//! The one platform-owned record schema. Job transitions live in worth-jobs.
use crate::{InlineBytes, Timestamp};
use worth_macros::WorthRecord;

/// One job, as the home keeps it. List it among the program's records.
#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(name = "worth.jobs.run", key(job), access = "owned", governed)]
// v2-guard: plain-data
pub struct JobRun {
    pub job: InlineBytes<32>,
    pub origin: u64,
    pub ordinal: u64,
    pub requester: InlineBytes<16>,
    pub requested_for: Option<u32>,
    pub answer_row: InlineBytes<16>,
    pub subject: InlineBytes<16>,
    pub evidence: InlineBytes<32>,
    pub purpose: u32,
    pub runtime: u64,
    pub until: Timestamp,
    pub progress: u64,
    pub uploads: InlineBytes<65536>,
    pub staged_count: u64,
    pub staged_bytes: u64,
    pub staged_parts: u64,
    pub staged_payload: u64,
    pub destination: u64,
    pub operation: u64,
    /// The digest of the question's column.
    pub question: InlineBytes<32>,
    pub agent: InlineBytes<16>,
    pub grant: Option<InlineBytes<16>>,
    pub target: Option<InlineBytes<17>>,
    /// Each attempt's lease, in microseconds.
    pub lease: u64,
    pub state: u64,
    /// The claim generation of the latest attempt issued a lease.
    pub attempt: u64,
    pub effect: u64,
    /// When the latest attempt's lease expires on the home's clock.
    pub expires_at: Timestamp,
    /// No attempt at or below this generation may land.
    pub fenced: u64,
    /// The digest of the result that landed.
    pub result: Option<InlineBytes<32>>,
    /// Why the answer's check refused the value, in the answer's own type.
    pub refusal: Option<InlineBytes<65536>>,
    /// The intake branch a staged result landed on (retained across landing
    /// and rejection for idempotent worker retries).
    pub intake: Option<u64>,
    /// Where a staged intake stands (`Waiting`, `Landed`, or `Rejected`).
    pub intake_disposition: u64,
    /// The origin merge commit when the staged intake landed.
    pub merge_commit: Option<InlineBytes<32>>,
    /// Exclusive admission cutoff shared by every attempt.
    pub deadline: Option<Timestamp>,
}
