//! A Home describes its installed schema, storage and a principal's branch
//! abilities through read-only diagnostics, in a deterministic order.
use worth_query_host::facade::branches::{ConcurrentRule, CustomPolicyLaws};
use worth_query_host::facade::diagnostics::{
    BranchCapabilitySummary, EntityDescriptor, FieldDescriptor, FieldMergePolicySummary as Field,
    RelationDescriptor, RelationMergePolicySummary as Relation, SchemaCatalog,
};

use super::*;

fn entity<'c>(catalog: &'c SchemaCatalog, name: &str) -> &'c EntityDescriptor {
    let found = catalog.entities.iter().find(|entity| entity.name == name);
    found.unwrap_or_else(|| panic!("{name} is catalogued: {catalog:#?}"))
}

fn field<'e>(fields: &'e [FieldDescriptor], name: &str) -> &'e FieldDescriptor {
    let found = fields.iter().find(|field| field.name == name);
    found.unwrap_or_else(|| panic!("{name} is catalogued: {fields:#?}"))
}

fn relation<'c>(catalog: &'c SchemaCatalog, name: &str) -> &'c RelationDescriptor {
    let found = catalog
        .relations
        .iter()
        .find(|relation| relation.name == name);
    found.unwrap_or_else(|| panic!("{name} is catalogued: {catalog:#?}"))
}

fn assert_sorted<T: Ord + std::fmt::Debug>(names: &[T]) {
    assert!(
        names.windows(2).all(|pair| pair[0] <= pair[1]),
        "{names:#?}"
    );
}

#[test]
fn the_schema_catalog_names_every_declared_law_policy_and_contract_in_order() {
    in_memory(|room| {
        let catalog = room.home.diagnostics().schema_catalog();
        assert_eq!(catalog, room.home.diagnostics().schema_catalog());
        let entities: Vec<_> = catalog.entities.iter().map(|entity| &entity.name).collect();
        assert_sorted(&entities);
        assert_sorted(
            &catalog
                .relations
                .iter()
                .map(|r| &r.name)
                .collect::<Vec<_>>(),
        );

        let item = entity(&catalog, "Item");
        assert!(field(&item.fields, "Sku").unique && field(&item.fields, "Barcode").unique);
        assert!(!field(&item.fields, "Title").unique);
        assert_eq!(
            field(&item.fields, "OnHand").merge_policy,
            Field::MonotonicCounter
        );
        assert_eq!(
            field(&item.fields, "Title").merge_policy,
            Field::FailOnConflict
        );
        let longer = Field::Custom {
            name: "longer-notes",
            version: 1,
            laws: CustomPolicyLaws::Symmetric,
        };
        assert_eq!(field(&item.fields, "Notes").merge_policy, longer);

        let tombstoned = Relation::TombstonedDelta {
            concurrent_rule: ConcurrentRule::Conflict,
        };
        assert_eq!(relation(&catalog, "Labelled").merge_policy, tombstoned);
        assert_eq!(
            relation(&catalog, "Restricted").merge_policy,
            Relation::UnionOnly
        );
        let pinned = relation(&catalog, "Pinned");
        assert_eq!(pinned.merge_policy, Relation::FailOnConflict);
        assert_eq!(
            (pinned.from_entity.as_str(), pinned.to_entity.as_str()),
            ("Item", "Label")
        );
        let weight = field(&pinned.payload_fields, "Weight");
        assert_eq!(weight.merge_policy, Field::MonotonicCounter);

        let invariants: Vec<_> = catalog.invariants.iter().map(|rule| &rule.name).collect();
        assert_eq!(
            invariants,
            [
                "branch-merge-item-ledger",
                "branch-merge-non-negative-stock"
            ]
        );
        let edit = catalog
            .operations
            .iter()
            .find(|operation| operation.links_relations.iter().any(|r| r == "Pinned"))
            .unwrap_or_else(|| panic!("the stock edit is catalogued: {catalog:#?}"));
        assert!(edit.principal_only, "{edit:#?}");
        assert!(edit
            .write_fields
            .iter()
            .any(|written| written.contains("OnHand")));
        assert_eq!(edit.creates_entities, ["Component", "Item", "Movement"]);

        let authorization = &catalog.authorization;
        assert!(
            !authorization.ability_policies.is_empty(),
            "{authorization:#?}"
        );
        assert_eq!(
            authorization.principal_bindings.len(),
            1,
            "{authorization:#?}"
        );
        assert_sorted(&authorization.ability_policies);
    });
}

#[test]
fn storage_health_names_the_directory_and_media_only_of_a_directory_home() {
    on_each_medium("storage-health", |room| {
        room.edit(room.main(), "bolt", Edit::Receive(1));
        let health = room
            .home
            .diagnostics()
            .storage_health()
            .expect("storage health");
        assert_eq!(health.directory_path, room.path, "{health:#?}");
        assert_eq!(
            room.home.diagnostics().directory_path(),
            room.path.as_deref()
        );
        match (&room.path, health.media) {
            (Some(_), Some(media)) => assert!(media.completed_bytes() > 0, "{media:?}"),
            (None, None) => {}
            (path, media) => panic!("media follows the medium: {path:?} {media:?}"),
        }
        let retained = &health.retained;
        assert!(retained.current_roots > 0, "{retained:#?}");
        assert!(
            retained.unique_current_root_authoritative_bytes
                <= retained.logical_current_root_authoritative_bytes,
            "{retained:#?}"
        );
        assert_eq!(health.active_frontier_pins, 0);
    });
}

#[test]
fn branch_capabilities_answer_each_ability_without_refusing_a_principal_who_has_none() {
    in_memory(|room| {
        let owner = room
            .session()
            .branches()
            .capabilities()
            .expect("the owner asks");
        let all = BranchCapabilitySummary {
            branch_authorization_configured: true,
            read_branches: true,
            create_branch: true,
            delete_branch: true,
            tag_frontier: true,
            merge: true,
            administer_branch_protection: true,
        };
        assert_eq!(owner, all);
        let counsel = room.session_of("counsel").branches().capabilities();
        let none = BranchCapabilitySummary {
            branch_authorization_configured: true,
            read_branches: false,
            create_branch: false,
            delete_branch: false,
            tag_frontier: false,
            merge: false,
            administer_branch_protection: false,
        };
        assert_eq!(counsel.expect("counsel asks"), none);
    });
}
