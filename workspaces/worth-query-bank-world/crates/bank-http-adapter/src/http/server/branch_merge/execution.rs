//! One merge of a named branch into the serving ledger, as its principal may.
//!
//! The source is resolved by name only once the principal may read branches,
//! so a principal that may not is refused alike whether or not it exists.
use bank_domain::schema::BankSchema;
use bank_server::BankApplication;
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::branches::{
    BranchName, ConflictSubject, MergeConflict, MergeOutcome, PreviewOutcome, RefSpec, ViolatedRule,
};
use worth_query_host::facade::{
    WorthQueryHostSession, WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
};

use super::super::super::protocol::{
    BankHttpBranchMergeOutcome as Outcome, BankHttpBranchRefusal, BankHttpConflictSubject,
    BankHttpMergeConflict, BankHttpRefusalCategory,
};
use super::super::authentication::BankHttpApplicationAuthenticator;
use super::AdmittedBankHttpBranchMerge;

type Session<'home> = WorthQueryHostSession<'home, BankSchema, BankApplication>;

pub(super) async fn execute<A: BankHttpApplicationAuthenticator>(
    application: &A,
    request: AdmittedBankHttpBranchMerge,
    cancellation: WorthQueryCancellationSource,
) -> Outcome {
    let request_id = request.request_id;
    let scope = WorthQueryRequestScope::new(
        Some(request.deadline),
        cancellation.token(),
        application.runtime().request_clock().clone(),
    );
    let principal = match application.authenticate(request.credential, &scope).await {
        Ok(principal) => principal,
        Err(denial) => {
            return Outcome::Denied {
                request_id: Some(request_id),
                denial,
            }
        }
    };
    // The merge's work is held to the request's own deadline and cancellation.
    let session = application
        .runtime()
        .branch_session(&principal)
        .map(|session| {
            session
                .with_deadline(Some(request.deadline))
                .with_cancellation(cancellation.token())
        });
    match session
        .map_err(Stop::from)
        .and_then(|session| merge(&session, &request.source))
    {
        Ok(Some(revision)) => Outcome::Merged {
            request_id,
            revision,
        },
        Ok(None) => Outcome::AlreadyCurrent { request_id },
        Err(Stop::Conflicts(conflicts)) => Outcome::Conflicted {
            request_id,
            conflicts,
        },
        Err(Stop::Refused(refusal)) => Outcome::Refused {
            request_id,
            refusal,
        },
    }
}

enum Stop {
    Conflicts(Vec<BankHttpMergeConflict>),
    Refused(BankHttpBranchRefusal),
}

impl<Refusal: WorthQueryUserFacingRefusal> From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal_of(&refusal))
    }
}

/// Preview the source into the serving ledger and merge exactly what was
/// previewed: the merge refuses if either head moved in between.
fn merge(session: &Session<'_>, source: &BranchName) -> Result<Option<u64>, Stop> {
    let branches = session.branches();
    let into = session.branch();
    let from = branches
        .resolve_ref(&RefSpec::Branch(source.clone()))?
        .branch();
    let preview = match branches.preview_merge(into, from)? {
        PreviewOutcome::AlreadyCurrent => return Ok(None),
        PreviewOutcome::Preview(preview) => preview,
    };
    let Some(review) = preview.review() else {
        return Err(Stop::Conflicts(conflicts(preview.conflicts())));
    };
    match branches.merge(into, from, &review)? {
        MergeOutcome::AlreadyCurrent => Ok(None),
        MergeOutcome::Conflicted(merged) => Err(Stop::Conflicts(conflicts(merged.conflicts()))),
        MergeOutcome::Merged { revision, .. } => Ok(Some(revision.get())),
    }
}

fn conflicts(conflicts: &[MergeConflict]) -> Vec<BankHttpMergeConflict> {
    conflicts
        .iter()
        .map(|conflict| BankHttpMergeConflict {
            kind: conflict.kind().code().to_owned(),
            subject: subject(conflict.subject()),
        })
        .collect()
}

fn subject(subject: &ConflictSubject) -> BankHttpConflictSubject {
    let record = |entity: &worth_query_host::facade::branches::MergedEntity| {
        entity.kind().map(str::to_owned)
    };
    match subject {
        ConflictSubject::Field { entity, column } => BankHttpConflictSubject::Field {
            record: record(entity),
            column: column.field().to_owned(),
        },
        ConflictSubject::Relation { kind, .. } => BankHttpConflictSubject::Relation {
            relation: kind.clone(),
        },
        ConflictSubject::RelationField { kind, column, .. } => {
            BankHttpConflictSubject::RelationField {
                relation: kind.clone(),
                column: column.field().to_owned(),
            }
        }
        ConflictSubject::EntityLifecycle { entity } => BankHttpConflictSubject::Record {
            record: record(entity),
        },
        ConflictSubject::Invariant { rule } => BankHttpConflictSubject::Rule {
            declared: matches!(rule, ViolatedRule::Declared(_)),
        },
        ConflictSubject::Workflow { workflow, .. }
        | ConflictSubject::WorkflowEvidence { workflow, .. } => BankHttpConflictSubject::Workflow {
            workflow: workflow.clone(),
        },
        ConflictSubject::Naming { .. } => BankHttpConflictSubject::Naming,
        ConflictSubject::Capability { ability } => BankHttpConflictSubject::Capability {
            ability: ability.clone(),
        },
    }
}

/// The platform's own end-user summary of a refusal, field for field.
pub(super) fn refusal_of(refusal: &impl WorthQueryUserFacingRefusal) -> BankHttpBranchRefusal {
    let summary = refusal.user_summary();
    BankHttpBranchRefusal {
        category: category(summary.category()),
        code: summary.code().map(str::to_owned),
        message: summary.user_message().to_owned(),
        retryable: summary.retryable(),
    }
}

/// The platform's category, as the wire names it. Exhaustive, so a new
/// category is named here before it can be sent.
const fn category(category: WorthQueryRefusalCategory) -> BankHttpRefusalCategory {
    use BankHttpRefusalCategory as Wire;
    use WorthQueryRefusalCategory as Platform;
    match category {
        Platform::Validation => Wire::Validation,
        Platform::Conflict => Wire::Conflict,
        Platform::PermissionDenied => Wire::PermissionDenied,
        Platform::SessionExpired => Wire::SessionExpired,
        Platform::NotFound => Wire::NotFound,
        Platform::Unsupported => Wire::Unsupported,
        Platform::Capacity => Wire::Capacity,
        Platform::Interrupted => Wire::Interrupted,
        Platform::Unavailable => Wire::Unavailable,
        Platform::Storage => Wire::Storage,
        Platform::Internal => Wire::Internal,
    }
}
