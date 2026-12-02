//! Primary-version equivalence at immutable authority capture and readmission.
use super::*;
use crate::config::data::{CascadeDeletePolicy, CrossContextPolicy};
use crate::identity::data::KindId;
use crate::schema::data::{
    EntityKindRegistration, RelationKindRegistration, SchemaId, SchemaVersionId,
};

fn registry(bases: &[(&str, u32)]) -> RelationalSchemaRegistry {
    bases.iter().enumerate().fold(
        RelationalSchemaRegistry::new(),
        |registry, (i, (schema, version))| {
            registry
                .register_entity_kind(EntityKindRegistration {
                    kind_id: KindId(i as u32 + 1),
                    kind_name: format!("entity-{i}"),
                    schema_id: SchemaId((*schema).into()),
                    schema_version_id: SchemaVersionId(*version),
                    aspect_contract_declarations: Default::default(),
                })
                .unwrap()
        },
    )
}

fn with_relation(
    registry: RelationalSchemaRegistry,
    schema: &str,
    version: u32,
) -> RelationalSchemaRegistry {
    registry
        .register_relation_kind(RelationKindRegistration {
            kind_id: KindId(100),
            kind_name: "relation".into(),
            schema_id: SchemaId(schema.into()),
            schema_version_id: SchemaVersionId(version),
            cross_context_policy: CrossContextPolicy::AllowExplicit,
            cascade_delete_policy: CascadeDeletePolicy::CascadeDeleteRelations,
            aspect_contract_declarations: Default::default(),
            relation_integrity: Default::default(),
        })
        .unwrap()
}

#[test]
fn primary_version_matches_full_projection_across_registry_shapes_and_rebinding() {
    let semantics =
        crate::schema::data::runtime_descriptor_semantics_policy().current_write_version();
    let mut previous = None;
    for registry in [
        registry(&[]),
        registry(&[("one", 7)]),
        registry(&[("one", 7), ("one", 7)]),
        registry(&[("one", 7), ("two", 9)]),
        registry(&[("one", 7), ("one", 9)]),
        registry(&[("one", 8), ("one", 8)]),
        with_relation(registry(&[]), "one", 7),
        with_relation(registry(&[("one", 7)]), "one", 7),
        with_relation(registry(&[("one", 7)]), "two", 7),
        with_relation(registry(&[("one", 7)]), "one", 9),
    ] {
        let expected = registry.authority_snapshot();
        let version = expected
            .primary_schema_version_id
            .unwrap_or(SchemaVersionId(0));
        let root = RelationalBranchRootSchemaAuthority::capture(
            1,
            &registry,
            &expected,
            semantics,
            previous.as_deref(),
        )
        .unwrap();
        assert_eq!(root.schema_version(), version, "registry: {registry:?}");
        assert_eq!(root.authority_digest(), registry.authority_digest_bytes());
        assert_eq!(registry.primary_schema_version_id(), version);
        let restored = RelationalBranchRootSchemaAuthority::readmit_exact(
            2,
            registry,
            root.retained_aspect_contracts().to_vec(),
            &expected,
            semantics,
            crate::schema::SchemaCompilationControl::Configuration,
        )
        .expect("configuration compilation cannot refuse")
        .unwrap();
        assert_eq!(restored.schema_version(), version);
        assert_eq!(restored.authority_digest(), root.authority_digest());
        previous = Some(root);
    }
}

fn relation_policy(policy: CrossContextPolicy) -> RelationalSchemaRegistry {
    registry(&[("one", 7)])
        .register_relation_kind(RelationKindRegistration {
            kind_id: KindId(100),
            kind_name: "relation".into(),
            schema_id: SchemaId("one".into()),
            schema_version_id: SchemaVersionId(7),
            cross_context_policy: policy,
            cascade_delete_policy: CascadeDeletePolicy::CascadeDeleteRelations,
            aspect_contract_declarations: Default::default(),
            relation_integrity: Default::default(),
        })
        .unwrap()
}

#[test]
fn executable_meaning_ignores_only_each_kind_schema_basis() {
    let matches = crate::branch::root::schema_meaning::registry_meaning_matches;
    let source = with_relation(registry(&[("one", 7), ("one", 7)]), "one", 7);
    let rebased = with_relation(registry(&[("two", 9), ("three", 1)]), "two", 9);
    assert!(matches(&source, &rebased) && matches(&rebased, &source));
    assert!(!matches(
        &source,
        &with_relation(registry(&[("one", 7)]), "one", 7)
    ));
    assert!(!matches(&source, &registry(&[("one", 7), ("one", 7)])));
    assert!(!matches(
        &relation_policy(CrossContextPolicy::AllowExplicit),
        &relation_policy(CrossContextPolicy::Forbid)
    ));
}

#[test]
fn executable_meaning_comparison_allocates_nothing() {
    let output = worth_harness::facade::process_deadline::output(
        std::process::Command::new(std::env::current_exe().unwrap())
            .arg(
                concat!(
                    module_path!(),
                    "::isolated_meaning_comparison_allocation_probe"
                )
                .split_once("::")
                .unwrap()
                .1,
            )
            .arg("--exact")
            .arg("--test-threads=1")
            .env("WORTH_SCHEMA_MEANING_ALLOCATION_PROBE", "1"),
    )
    .expect("isolated schema meaning allocation probe starts");
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && report.contains("1 passed"),
        "{report}"
    );
}

#[test]
fn isolated_meaning_comparison_allocation_probe() {
    if std::env::var_os("WORTH_SCHEMA_MEANING_ALLOCATION_PROBE").is_none() {
        return;
    }
    let allocator = &stats_alloc::INSTRUMENTED_SYSTEM;
    let control = stats_alloc::Region::new(allocator);
    drop(std::hint::black_box(Box::new(7_u64)));
    assert_eq!(
        control.change().allocations,
        1,
        "the counting allocator is installed"
    );
    let source = with_relation(registry(&[("one", 7), ("one", 7)]), "one", 7);
    let rebased = with_relation(registry(&[("two", 9), ("three", 1)]), "two", 9);
    let region = stats_alloc::Region::new(allocator);
    assert!(crate::branch::root::schema_meaning::registry_meaning_matches(&source, &rebased));
    assert_eq!(region.change().allocations, 0);
}
