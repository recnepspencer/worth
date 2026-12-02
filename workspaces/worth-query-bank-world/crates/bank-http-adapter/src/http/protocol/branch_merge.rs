//! Merging a named ledger branch into the serving ledger.
//!
//! A merge that cannot be decided answers `409` with each conflict's subject and
//! kind. A refusal carries the platform's end-user summary as it renders it: its
//! category, its owner's stable code and its sentence, and nothing else of what
//! the branches hold.
use serde::{Deserialize, Serialize};

use super::{BankHttpCredential, BankHttpDenial, BankHttpEffectControls, BankHttpProtocolVersion};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BankHttpBranchMergeRequest {
    pub protocol: BankHttpProtocolVersion,
    pub request_id: String,
    pub credential: BankHttpCredential,
    pub controls: BankHttpEffectControls,
    /// The branch merged into the serving ledger, by its name.
    pub source: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BankHttpBranchMergeOutcome {
    /// The serving ledger is now at `revision`.
    Merged { request_id: String, revision: u64 },
    /// The serving ledger already holds everything the branch does.
    AlreadyCurrent { request_id: String },
    /// Nothing moved: the merge cannot be decided as it stands.
    Conflicted {
        request_id: String,
        conflicts: Vec<BankHttpMergeConflict>,
    },
    /// The branch operation itself refused. Nothing moved.
    Refused {
        request_id: String,
        refusal: BankHttpBranchRefusal,
    },
    /// The request was not admitted, or its principal not authenticated.
    Denied {
        request_id: Option<String>,
        denial: BankHttpDenial,
    },
    /// The deadline passed before the ledger answered.
    OutcomeUnknown { request_id: String },
}

/// One conflict: its stable kind code, and what it is of.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BankHttpMergeConflict {
    pub kind: String,
    pub subject: BankHttpConflictSubject,
}

/// What a conflict is of, by record kind and column name.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "of", rename_all = "snake_case")]
pub enum BankHttpConflictSubject {
    Field {
        record: Option<String>,
        column: String,
    },
    Relation {
        relation: String,
    },
    RelationField {
        relation: String,
        column: String,
    },
    Record {
        record: Option<String>,
    },
    /// A rule the merged ledger would break: one the Bank declares, or a law
    /// of its schema.
    Rule {
        declared: bool,
    },
    Workflow {
        workflow: String,
    },
    Naming,
    Capability {
        ability: String,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BankHttpBranchRefusal {
    pub category: BankHttpRefusalCategory,
    pub code: Option<String>,
    pub message: String,
    pub retryable: bool,
}

/// The platform's refusal categories, on the wire.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BankHttpRefusalCategory {
    Validation,
    Conflict,
    PermissionDenied,
    SessionExpired,
    NotFound,
    Unsupported,
    Capacity,
    Interrupted,
    Unavailable,
    Storage,
    Internal,
}
