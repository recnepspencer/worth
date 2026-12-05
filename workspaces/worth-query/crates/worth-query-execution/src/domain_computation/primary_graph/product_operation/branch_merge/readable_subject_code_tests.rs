//! Each conflict subject has its own stable wire code.
use std::collections::BTreeSet;

use worth_foundational::facade::{
    AggregateIdentity, AspectFieldLocator, AspectKey, CanonicalFieldPath, FieldKey,
    LocatorAuthority,
};
use worth_relational::facade::lineage::PersistentNameKey;

use super::super::conflict::{
    WorthQueryConflictSubject as Subject, WorthQueryMergedColumn, WorthQueryMergedEntity,
    WorthQueryViolatedRule,
};

fn entity() -> WorthQueryMergedEntity {
    WorthQueryMergedEntity {
        kind: None,
        key: None,
        identity: None,
    }
}

fn column() -> WorthQueryMergedColumn {
    WorthQueryMergedColumn {
        locator: AspectFieldLocator::new(
            LocatorAuthority::Planned,
            AspectKey::new("aspect").expect("aspect key"),
            CanonicalFieldPath::single(FieldKey::new("field").expect("field key")),
        ),
        aspect: String::new(),
        aspect_path: None,
        field: String::new(),
    }
}

/// One subject of every variant. The match has no wildcard arm, so a variant
/// added without a code here does not compile.
fn every_subject() -> Vec<Subject> {
    let subjects = vec![
        Subject::Field {
            entity: entity(),
            column: column(),
        },
        Subject::Relation {
            relation: None,
            kind: String::new(),
            from: entity(),
            to: entity(),
        },
        Subject::RelationField {
            relation: None,
            kind: String::new(),
            from: entity(),
            to: entity(),
            column: column(),
        },
        Subject::EntityLifecycle { entity: entity() },
        Subject::Invariant {
            rule: WorthQueryViolatedRule::Schema,
        },
        Subject::Workflow {
            workflow: String::new(),
            subject: None,
        },
        Subject::WorkflowEvidence {
            workflow: String::new(),
            subject: None,
            read: entity(),
            column: None,
        },
        Subject::Naming {
            name: PersistentNameKey::Group(AggregateIdentity::from_bytes([0; 32])),
        },
        Subject::Capability {
            ability: String::new(),
        },
    ];
    for subject in &subjects {
        match subject {
            Subject::Field { .. }
            | Subject::Relation { .. }
            | Subject::RelationField { .. }
            | Subject::EntityLifecycle { .. }
            | Subject::Invariant { .. }
            | Subject::Workflow { .. }
            | Subject::WorkflowEvidence { .. }
            | Subject::Naming { .. }
            | Subject::Capability { .. } => {}
        }
    }
    subjects
}

#[test]
fn every_conflict_subject_has_a_distinct_snake_case_code() {
    let codes: Vec<_> = every_subject().iter().map(Subject::code).collect();
    assert_eq!(
        codes,
        [
            "field",
            "relation",
            "relation_field",
            "entity_lifecycle",
            "invariant",
            "workflow",
            "workflow_evidence",
            "naming",
            "capability",
        ]
    );
    assert_eq!(codes.iter().collect::<BTreeSet<_>>().len(), codes.len());
}
