use bank_http_adapter::{
    BankHttpAccountActivityPageOutcome, BankHttpAccountSummaryOutcome, BankHttpEffectControls,
    BankHttpEstateDisbursementOutcome, BankHttpEstateNotificationOutcome, BankHttpMutationControls,
    BankHttpMutationOperation, BankHttpMutationOutcome, BankHttpMutationReadControls,
    BankHttpRecoveryInspectionOutcome, BankHttpRecoverySafeRetryOutcome, BankHttpRequestControls,
};
use serde::{Deserialize, Serialize};

mod elevation;
pub use elevation::{
    BankUserNodeElevationApprovalOutcome, BankUserNodeElevationRequestOutcome,
    BankUserNodeElevationRevocationOutcome, BankUserNodeMandatoryReviewOutcome,
};
pub(crate) use elevation::{
    BankUserNodeElevationApprovalRequest, BankUserNodeElevationRequest,
    BankUserNodeElevationRevocationRequest, BankUserNodeMandatoryReviewRequest,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeAccountSummaryRequest {
    pub request_id: String,
    pub controls: BankHttpRequestControls,
    pub account: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeAccountActivityStreamRequest {
    pub request_id: String,
    pub controls: BankHttpRequestControls,
    pub account: String,
    pub source_buffer_capacity: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeAccountActivityPageRequest {
    pub request_id: String,
    pub controls: BankHttpRequestControls,
    pub account: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeAccountActivityResumeRequest {
    pub request_id: String,
    pub controls: BankHttpRequestControls,
    pub account: String,
    pub continuation: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, tag = "command", rename_all = "snake_case")]
pub(crate) enum BankUserNodeMutationRequest {
    Create {
        request_id: String,
        custody_id: String,
        sequence: u64,
        controls: BankHttpMutationControls,
        idempotency_key: String,
        operation: BankHttpMutationOperation,
    },
    Resume {
        request_id: String,
        custody_id: String,
        sequence: u64,
        controls: BankHttpMutationControls,
    },
    Read {
        request_id: String,
        custody_id: String,
        sequence: u64,
        controls: BankHttpMutationReadControls,
        account: String,
    },
    ResumeSource {
        request_id: String,
        custody_id: String,
        sequence: u64,
        controls: BankHttpEffectControls,
    },
    ReleaseCleanup {
        request_id: String,
        custody_id: String,
        sequence: u64,
        controls: BankHttpEffectControls,
    },
    Close {
        request_id: String,
        custody_id: String,
        sequence: u64,
        controls: BankHttpEffectControls,
    },
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeEstateNotificationRequest {
    pub request_id: String,
    pub controls: BankHttpEffectControls,
    pub idempotency_key: String,
    pub estate: String,
    pub notice: String,
    pub subject: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeRecoveryRequest {
    pub request_id: String,
    pub controls: BankHttpEffectControls,
    pub recovery: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BankUserNodeEstateDisbursementRequest {
    pub request_id: String,
    pub controls: BankHttpEffectControls,
    pub idempotency_key: String,
    pub estate: String,
    pub source_account: String,
    pub destination_account: String,
    pub beneficiary: String,
    pub amount_minor_units: i64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BankUserNodeAuthorizationOutcome {
    AuthorizationRequired { authorization_url: String },
    Authenticated,
    Revoked,
    Denied { denial: BankUserNodeDenial },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BankUserNodeDenialKind {
    MalformedRequest,
    AuthorizationAlreadyPending,
    AuthorizationNotPending,
    AuthorizationRejected,
    NoAuthenticatedSession,
    RequestSaturated,
    UpstreamDeadlineExceeded,
    UpstreamUnavailable,
    UpstreamProtocolViolation,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BankUserNodeDenial {
    pub kind: BankUserNodeDenialKind,
}

impl BankUserNodeDenial {
    pub const fn new(kind: BankUserNodeDenialKind) -> Self {
        Self { kind }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub enum BankUserNodeAccountSummaryOutcome {
    Forwarded {
        response: BankHttpAccountSummaryOutcome,
    },
    Denied {
        denial: BankUserNodeDenial,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub enum BankUserNodeAccountActivityPageOutcome {
    Forwarded {
        response: BankHttpAccountActivityPageOutcome,
    },
    Denied {
        denial: BankUserNodeDenial,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub enum BankUserNodeMutationOutcome {
    Forwarded { response: BankHttpMutationOutcome },
    Denied { denial: BankUserNodeDenial },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub enum BankUserNodeEstateNotificationOutcome {
    Forwarded {
        response: BankHttpEstateNotificationOutcome,
    },
    Denied {
        denial: BankUserNodeDenial,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub enum BankUserNodeRecoveryInspectionOutcome {
    Forwarded {
        response: BankHttpRecoveryInspectionOutcome,
    },
    Denied {
        denial: BankUserNodeDenial,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub enum BankUserNodeRecoverySafeRetryOutcome {
    Forwarded {
        response: BankHttpRecoverySafeRetryOutcome,
    },
    Denied {
        denial: BankUserNodeDenial,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "node_outcome", rename_all = "snake_case")]
pub(crate) enum BankUserNodeEstateDisbursementOutcome {
    Forwarded {
        response: BankHttpEstateDisbursementOutcome,
    },
    Denied {
        denial: BankUserNodeDenial,
    },
}
