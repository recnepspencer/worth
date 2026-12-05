use super::*;
use crate::application_schema::{
    canonical_identity::{canonical_identity, ApplicationSchemaCanonicalHeader},
    schema_member::decision_read_comparisons::{self, Owner, Workload},
    ApplicationOperationDecisionReadTarget,
};
use std::time::Instant;
use worth_foundational::facade::canonical_basis_sequence_material;

#[test]
fn derived_closure_preserves_first_occurrences_with_subquadratic_growth() {
    let small = check_closure(512);
    let large = check_closure(5_120);
    assert!(
        small > 0 && large <= 40 * small,
        "tenfold closure growth took {small} -> {large} member comparisons"
    );
}

fn check_closure(width: usize) -> u64 {
    let identity = ApplicationSchemaContributionIdentity::new("worth.query.tests.derived-closure");
    let canonical = (0..width).map(field_member).collect::<Vec<_>>();
    let order = (0..width).rev().collect::<Vec<_>>();
    let (authored, derived) = order.split_at(width / 2);
    let authored = authored
        .iter()
        .map(|&index| canonical[index].clone())
        .collect();
    let mut contribution =
        AuthoredApplicationSchemaContribution::new(identity.clone(), authored, Vec::new());
    // Each derived member appears twice, and the second batch revisits every authored member.
    let batch = derived
        .iter()
        .flat_map(|&index| [canonical[index].clone(), canonical[index].clone()])
        .collect::<Vec<_>>();
    let workload = Workload::start();
    let start = Instant::now();
    {
        let _owner = decision_read_comparisons::enter(Owner::Contribution);
        contribution.extend_closure(&identity, &batch);
        contribution.extend_closure(&identity, &canonical);
    }
    let elapsed = start.elapsed();
    let comparisons = workload.snapshot().contribution;
    eprintln!("{width} fields: {comparisons} member comparisons in {elapsed:?}");
    assert_eq!(contribution.members.len(), width);
    for (&index, actual) in order.iter().zip(&contribution.members) {
        assert_eq!(actual.as_ref(), &canonical[index]);
    }

    let actual = lower_authored_contributions(vec![contribution], &canonical).unwrap();
    let expected = [
        ApplicationSchemaContributionProvenance::from_canonical_parts(
            identity,
            (0..width as u32).collect(),
        ),
    ];
    assert_eq!(
        canonical_bytes(&canonical, &actual),
        canonical_bytes(&canonical, &expected)
    );
    comparisons
}

fn field_member(index: usize) -> ApplicationSchemaMember {
    ApplicationSchemaMember::OperationDecisionRead {
        operation: "Read".into(),
        target: ApplicationOperationDecisionReadTarget::Field {
            entity: "Record".into(),
            aspect: "Data".into(),
            field: format!("field-{index:05}"),
        },
    }
}

fn canonical_bytes(
    members: &[ApplicationSchemaMember],
    contributions: &[ApplicationSchemaContributionProvenance],
) -> String {
    let identity = canonical_identity(
        ApplicationSchemaCanonicalHeader {
            owner: "worth.query.tests",
            name: "DerivedClosure",
            major: 1,
            minor: 0,
        },
        members,
        contributions,
    );
    canonical_basis_sequence_material(identity.canonical_basis().payload())
}
