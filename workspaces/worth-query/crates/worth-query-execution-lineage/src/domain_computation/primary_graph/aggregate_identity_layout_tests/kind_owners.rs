//! Every kind an installed schema lowers has an owner a merge can ask.
use super::*;
use std::collections::BTreeSet;
use worth_query_execution_layout::facade::schema_layout::PrimaryGraphKindOwner as Owner;
use worth_relational::facade::identity::KindId;

#[test]
fn every_lowered_kind_has_an_owner_and_no_other_kind_has_one() {
    let (layout, registry) = installed::<true>();
    let lowered = registry.authority_snapshot();
    let entities: BTreeSet<_> = lowered
        .entity_kinds
        .iter()
        .map(|kind| {
            let owner = layout.entity_kind_owner(kind.kind_id);
            owner.unwrap_or_else(|| panic!("entity kind {} has no owner", kind.kind_id.0))
        })
        .collect();
    let relations: BTreeSet<_> = lowered
        .relation_kinds
        .iter()
        .map(|kind| {
            let owner = layout.relation_kind_owner(kind.kind_id);
            owner.unwrap_or_else(|| panic!("relation kind {} has no owner", kind.kind_id.0))
        })
        .collect();
    let held = [
        Owner::Application,
        Owner::Workflow,
        Owner::RecomputedIndex,
        Owner::BranchCustody,
    ];
    assert_eq!(entities, BTreeSet::from(held));
    assert_eq!(
        relations,
        BTreeSet::from([Owner::Application, Owner::Workflow, Owner::RecomputedIndex])
    );

    let mut unknown = KindId(u32::MAX);
    while registry.entity_registration(unknown).is_ok()
        || registry.relation_registration(unknown).is_ok()
    {
        unknown = KindId(unknown.0 - 1);
    }
    assert_eq!(layout.entity_kind_owner(unknown), None);
    assert_eq!(layout.relation_kind_owner(unknown), None);
}

#[test]
fn a_kind_is_the_applications_only_where_its_schema_declares_it() {
    let (layout, registry) = installed::<true>();
    let lowered = registry.authority_snapshot();
    for kind in &lowered.entity_kinds {
        assert_eq!(
            layout.is_application_entity_kind(kind.kind_id),
            layout.entity_kind_owner(kind.kind_id) == Some(Owner::Application),
        );
    }
    for kind in &lowered.relation_kinds {
        assert_eq!(
            layout.is_application_relation_kind(kind.kind_id),
            layout.relation_kind_owner(kind.kind_id) == Some(Owner::Application),
        );
    }
}
