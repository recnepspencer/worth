//! Display-only serialization of merge inspection leaves owned elsewhere.
//!
//! Previews, diffs and conflicts serialize for application UIs and never
//! deserialize: a commit identity, a branch or a persistent name is an input
//! authority, so only its ordinal or name text leaves the platform here.
use serde::Serializer;
use worth_merge_algebra::reconciler::ConcurrentRule;
use worth_merge_algebra::SignedDelta;
use worth_runtime_world::facade::CompositeCommitIdentity;

pub(super) fn signed_delta<S: Serializer>(delta: &SignedDelta, out: S) -> Result<S::Ok, S::Error> {
    out.collect_str(delta)
}

pub(super) fn concurrent_rule<S: Serializer>(
    rule: &ConcurrentRule,
    out: S,
) -> Result<S::Ok, S::Error> {
    out.serialize_str(match rule {
        ConcurrentRule::Conflict => "conflict",
        ConcurrentRule::AddWins => "add_wins",
        ConcurrentRule::RemoveWins => "remove_wins",
    })
}

pub(super) fn commit_ordinals<S: Serializer>(
    commits: &[CompositeCommitIdentity],
    out: S,
) -> Result<S::Ok, S::Error> {
    out.collect_seq(commits.iter().map(CompositeCommitIdentity::ordinal))
}
