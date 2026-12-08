//! Canonical binary encoding for [`super::WorthQueryConflictReviewPacket`].
use worth_merge_algebra::reconciler::ConcurrentRule;
use worth_merge_algebra::Sign;
use worth_relational::facade::identity::RelationId;
use worth_runtime_world::facade::CompositeCommitIdentity;

use super::super::change::WorthQuerySemanticChange;
use super::super::conflict::{
    WorthQueryConflictSubject, WorthQueryMergeConflict, WorthQueryViolatedRule,
};
use super::super::explained::{
    WorthQueryAppliedPolicy, WorthQueryConflictValues, WorthQueryCounterTerms,
    WorthQueryEvidenceConflict, WorthQueryMemberDecision, WorthQueryMergeDecision,
    WorthQueryRecordValues,
};
use super::super::review::WorthQueryMergeReview;
use super::super::review_packet::Canonical;
use super::{CONFLICT_PACKET_DOMAIN, WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION};
use crate::domain_computation::primary_graph::workflow::merge::{
    WorkflowDivergence, WorkflowEvidenceCause, WorkflowMergeSide,
};

pub(super) fn encode_packet(
    review: &WorthQueryMergeReview,
    bases: &[CompositeCommitIdentity],
    changes: &[WorthQuerySemanticChange],
    conflicts: &[WorthQueryMergeConflict],
) -> Vec<u8> {
    let mut out = Canonical(Vec::new(), None);
    out.bytes(CONFLICT_PACKET_DOMAIN);
    out.bytes(&WORTH_QUERY_CONFLICT_REVIEW_PACKET_VERSION.to_le_bytes());
    for (branch, commit) in review.canonical_heads() {
        out.u64(branch);
        out.bytes(commit);
    }
    out.count(bases.len());
    bases.iter().for_each(|base| out.u64(base.ordinal()));

    let mut encoded_changes: Vec<Vec<u8>> = changes
        .iter()
        .map(|change| {
            let mut one = Canonical(Vec::new(), None);
            one.change(change);
            one.0
        })
        .collect();
    encoded_changes.sort_unstable();
    out.count(encoded_changes.len());
    encoded_changes.iter().for_each(|entry| out.bytes(entry));

    let mut encoded_conflicts: Vec<Vec<u8>> = conflicts
        .iter()
        .map(|conflict| {
            let mut one = Canonical(Vec::new(), None);
            encode_conflict(&mut one, conflict);
            one.0
        })
        .collect();
    encoded_conflicts.sort_unstable();
    out.count(encoded_conflicts.len());
    encoded_conflicts.iter().for_each(|entry| out.bytes(entry));
    out.0
}

fn encode_conflict(out: &mut Canonical<'_>, conflict: &WorthQueryMergeConflict) {
    out.bytes(conflict.kind().code().as_bytes());
    encode_subject(out, conflict.subject());
    out.tag(u8::from(conflict.bases_disagree()));
    match conflict.values() {
        None => out.tag(0),
        Some(values) => {
            out.tag(1);
            encode_values(out, values);
        }
    }
}

fn encode_relation_id(out: &mut Canonical<'_>, id: Option<RelationId>) {
    out.tag(u8::from(id.is_some()));
    if let Some(id) = id {
        out.u64(u64::from(id.partition_id.0));
        out.u64(id.local_slot_value());
        out.u64(u64::from(id.generation_value()));
    }
}

fn encode_subject(out: &mut Canonical<'_>, subject: &WorthQueryConflictSubject) {
    out.bytes(subject.code().as_bytes());
    match subject {
        WorthQueryConflictSubject::Field { entity, column } => {
            out.tag(0);
            out.entity(entity);
            out.column(column);
        }
        WorthQueryConflictSubject::Relation {
            relation,
            kind,
            from,
            to,
        } => {
            out.tag(1);
            encode_relation_id(out, *relation);
            out.bytes(kind.as_bytes());
            out.entity(from);
            out.entity(to);
        }
        WorthQueryConflictSubject::RelationField {
            relation,
            kind,
            from,
            to,
            column,
        } => {
            out.tag(2);
            encode_relation_id(out, *relation);
            out.bytes(kind.as_bytes());
            out.entity(from);
            out.entity(to);
            out.column(column);
        }
        WorthQueryConflictSubject::EntityLifecycle { entity } => {
            out.tag(3);
            out.entity(entity);
        }
        WorthQueryConflictSubject::Invariant { rule } => {
            out.tag(4);
            match rule {
                WorthQueryViolatedRule::Declared(id) => {
                    out.tag(0);
                    out.bytes(id.rule_id.as_str().as_bytes());
                    out.u64(u64::from(id.semantic_version.major));
                    out.u64(u64::from(id.semantic_version.minor));
                }
                WorthQueryViolatedRule::Schema => out.tag(1),
                WorthQueryViolatedRule::AcyclicityViolation => out.tag(2),
            }
        }
        WorthQueryConflictSubject::Workflow { workflow, subject } => {
            out.tag(5);
            out.bytes(workflow.as_bytes());
            out.tag(u8::from(subject.is_some()));
            if let Some(entity) = subject {
                out.entity(entity);
            }
        }
        WorthQueryConflictSubject::WorkflowEvidence {
            workflow,
            subject,
            read,
            column,
        } => {
            out.tag(6);
            out.bytes(workflow.as_bytes());
            out.tag(u8::from(subject.is_some()));
            if let Some(entity) = subject {
                out.entity(entity);
            }
            out.entity(read);
            out.tag(u8::from(column.is_some()));
            if let Some(column) = column {
                out.column(column);
            }
        }
        WorthQueryConflictSubject::Naming { name } => {
            out.tag(7);
            out.name_key(*name);
        }
        WorthQueryConflictSubject::Capability { ability } => {
            out.tag(8);
            out.bytes(ability.as_bytes());
        }
    }
}

fn encode_values(out: &mut Canonical<'_>, values: &WorthQueryConflictValues) {
    match values {
        WorthQueryConflictValues::Field(decision) => {
            out.tag(0);
            encode_decision(out, decision);
        }
        WorthQueryConflictValues::Member(member) => {
            out.tag(1);
            encode_member(out, member);
        }
        WorthQueryConflictValues::Record {
            bases,
            target,
            source,
        } => {
            out.tag(2);
            out.count(bases.len());
            for base in bases {
                encode_record_opt(out, base.as_ref());
            }
            encode_record_opt(out, target.as_ref());
            encode_record_opt(out, source.as_ref());
        }
        WorthQueryConflictValues::WorkflowEvidence(evidence) => {
            out.tag(3);
            encode_evidence(out, evidence);
        }
        WorthQueryConflictValues::WorkflowDiverged(divergence) => {
            out.tag(4);
            out.tag(match divergence {
                WorkflowDivergence::BothProgressed => 0,
                WorkflowDivergence::SubjectRemoved => 1,
                WorkflowDivergence::SubjectRemapped => 2,
                WorkflowDivergence::PlaceTaken => 3,
            });
        }
    }
}

fn encode_policy(out: &mut Canonical<'_>, policy: WorthQueryAppliedPolicy) {
    match policy {
        WorthQueryAppliedPolicy::FailOnConflict => out.tag(0),
        WorthQueryAppliedPolicy::MonotonicCounter => out.tag(1),
        WorthQueryAppliedPolicy::Custom(id) => {
            out.tag(2);
            out.bytes(id.name.as_bytes());
            out.u64(u64::from(id.version));
        }
        WorthQueryAppliedPolicy::UnionOnlySet => out.tag(3),
        WorthQueryAppliedPolicy::TombstonedSet(rule) => {
            out.tag(4);
            out.tag(match rule {
                ConcurrentRule::Conflict => 0,
                ConcurrentRule::AddWins => 1,
                ConcurrentRule::RemoveWins => 2,
            });
        }
    }
}

fn encode_decision(out: &mut Canonical<'_>, decision: &WorthQueryMergeDecision) {
    encode_policy(out, decision.policy());
    if let Some(secret) = decision.secret() {
        encode_secret_sides(out, secret);
        out.tag(0);
        return;
    }
    out.count(decision.bases().len());
    for base in decision.bases() {
        out.value(base.as_ref());
    }
    out.value(decision.target());
    out.value(decision.source());
    match decision.counter() {
        None => out.tag(0),
        Some(counter) => {
            out.tag(1);
            encode_counter_terms(out, counter);
        }
    }
}

fn encode_counter_terms(out: &mut Canonical<'_>, terms: &WorthQueryCounterTerms) {
    for side in [&terms.target, &terms.source] {
        out.count(side.len());
        for term in side {
            out.tag(match term.weight.sign {
                Sign::Positive => 0,
                Sign::Negative => 1,
            });
            out.bytes(&term.weight.magnitude.to_le_bytes());
            out.tag(u8::from(term.shared));
        }
    }
}

fn encode_member(out: &mut Canonical<'_>, member: &WorthQueryMemberDecision) {
    encode_policy(out, member.policy);
    out.tag(u8::from(member.base));
    out.tag(u8::from(member.target));
    out.tag(u8::from(member.source));
}

fn encode_record_opt(out: &mut Canonical<'_>, record: Option<&WorthQueryRecordValues>) {
    match record {
        None => out.tag(0),
        Some(record) => {
            out.tag(1);
            let ordinary = record.iter().map(|(column, value)| {
                let mut one = Canonical(Vec::new(), None);
                one.column(column);
                one.value(Some(value));
                one.0
            });
            let secrets = record.secrets().iter().map(|(column, summary)| {
                let mut one = Canonical(Vec::new(), None);
                one.column(column);
                one.secret(summary.as_ref());
                one.0
            });
            let mut fields: Vec<Vec<u8>> = ordinary.chain(secrets).collect();
            fields.sort_unstable();
            out.count(fields.len());
            fields.iter().for_each(|field| out.bytes(field));
        }
    }
}

fn encode_evidence(out: &mut Canonical<'_>, evidence: &WorthQueryEvidenceConflict) {
    out.tag(match evidence.cause {
        WorkflowEvidenceCause::ReadChanged => 0,
        WorkflowEvidenceCause::ReadFell => 1,
        WorkflowEvidenceCause::ReadRemapped => 2,
        WorkflowEvidenceCause::ApproverChanged => 3,
        WorkflowEvidenceCause::GrantChanged => 4,
        WorkflowEvidenceCause::ApprovedRecordRemoved => 5,
    });
    out.tag(match evidence.held_on {
        WorkflowMergeSide::Target => 0,
        WorkflowMergeSide::Source => 1,
    });
    if let Some(secret) = &evidence.secret {
        encode_secret_sides(out, secret);
        return;
    }
    out.count(evidence.bases.len());
    for base in &evidence.bases {
        out.value(base.as_ref());
    }
    out.value(evidence.target.as_ref());
    out.value(evidence.source.as_ref());
}

fn encode_secret_sides(
    out: &mut Canonical<'_>,
    secret: &super::super::explained::WorthQuerySecretSides,
) {
    out.count(secret.bases.len());
    for base in &secret.bases {
        out.secret(base.as_ref());
    }
    out.secret(secret.target.as_ref());
    out.secret(secret.source.as_ref());
}
