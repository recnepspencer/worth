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
    BranchName, MergeOutcome, MergePreview, MergePreviewConflict, PreviewOutcome, RefSpec,
};
use worth_query_host::facade::{
    WorthQueryHostSession, WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
};

use super::super::super::protocol::{
    BankHttpBranchMergeOutcome as Outcome, BankHttpBranchRefusal, BankHttpMergeConflict,
    BankHttpMergeReviewPacket, BankHttpRefusalCategory,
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
        Err(Stop::Conflicts {
            conflicts,
            review_packet,
        }) => Outcome::Conflicted {
            request_id,
            conflicts,
            review_packet,
        },
        Err(Stop::Refused(refusal)) => Outcome::Refused {
            request_id,
            refusal,
        },
    }
}

enum Stop {
    Conflicts {
        conflicts: Vec<BankHttpMergeConflict>,
        review_packet: BankHttpMergeReviewPacket,
    },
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
        return Err(conflicted(&preview));
    };
    match branches.merge(into, from, review)? {
        MergeOutcome::AlreadyCurrent => Ok(None),
        MergeOutcome::Conflicted(merged) => Err(conflicted(&merged)),
        MergeOutcome::Merged { revision, .. } => Ok(Some(revision.get())),
    }
}

fn conflicted(preview: &MergePreview) -> Stop {
    let packet = preview.conflict_review_packet();
    Stop::Conflicts {
        conflicts: conflicts(preview.conflicts()),
        review_packet: BankHttpMergeReviewPacket {
            version: packet
                .as_ref()
                .map(|packet| packet.version_tag().to_owned()),
            digest: packet.as_ref().map(|packet| packet.digest().to_string()),
            review: preview.review().map(ToString::to_string),
            merge_bases: preview
                .bases()
                .iter()
                .map(|commit| commit.ordinal())
                .collect(),
            preview: serde_json::to_value(preview)
                .expect("platform merge previews serialize for display"),
        },
    }
}

fn conflicts(conflicts: &[MergePreviewConflict]) -> Vec<BankHttpMergeConflict> {
    conflicts
        .iter()
        .map(|conflict| BankHttpMergeConflict {
            kind: conflict.kind().code().to_owned(),
            subject: conflict.subject().code().to_owned(),
            subject_detail: serde_json::to_value(conflict.subject())
                .expect("platform conflict subjects serialize for display"),
        })
        .collect()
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
