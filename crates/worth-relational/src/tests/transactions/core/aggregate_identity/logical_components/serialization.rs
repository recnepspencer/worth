//! The positional schema authority and the checkpoint schema image keep
//! every required slot, including empty preceding tails.
use super::checkpoint::configured_runtime;
use super::fixtures::*;
use crate::durability::data::DurableBranchRootSchemaImage;
use serde::de::IgnoredAny;
use worth_relational_durability::internal_port::durability::data::checkpoint_images::DurableCheckpointFieldsFixturePort as _;

#[test]
fn required_content_authority_keeps_exact_shape_and_positional_empty_tails() {
    let host = crate::test_execution_policy::serial_request();
    let execution = &ExecutionRequest::serial(&host);
    for domain_only in [false, true] {
        let mut registry = RelationIntegritySchemaFixture::default().build_registry();
        if domain_only {
            let (schema, version) = {
                let carrier = registry.entity_registration(KindId(1)).unwrap();
                (carrier.schema_id.clone(), carrier.schema_version_id)
            };
            registry = registry
                .register_projected_member_domains(vec![ProjectedMemberDomainParts {
                    identity: ProjectedMemberDomainIdentity {
                        schema,
                        version,
                        name: "Uses".into(),
                    },
                    carrier: KindId(1),
                    cases: CASES.iter().map(|case| (*case).to_owned()).collect(),
                }])
                .unwrap();
        }
        let authority = registry.authority_snapshot();
        assert!(authority.derived_relations.is_empty());
        let compact = rmp_serde::to_vec(&authority).unwrap();
        let fields: Vec<IgnoredAny> = rmp_serde::from_slice(&compact).unwrap();
        assert_eq!(
            fields.len(),
            9,
            "every positional authority slot is written"
        );
        let (_, _, _, _, derived, domains, content, schemes, bindings): (
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            Vec<DerivedRelationDefinitionParts>,
            Vec<ProjectedMemberDomainParts>,
            crate::content::RelationalContentSchemaSnapshot,
            Vec<IgnoredAny>,
            Vec<IgnoredAny>,
        ) = rmp_serde::from_slice(&compact).unwrap();
        assert!(derived.is_empty() && schemes.is_empty() && bindings.is_empty());
        assert_eq!(domains, authority.projected_member_domains);
        assert_eq!(domains.is_empty(), !domain_only);
        assert_eq!(
            content,
            crate::content::RelationalContentSchemaSnapshot::default()
        );
        for bytes in [compact, rmp_serde::to_vec_named(&authority).unwrap()] {
            assert_eq!(
                rmp_serde::from_slice::<SchemaAuthoritySnapshot>(&bytes).unwrap(),
                authority
            );
        }
        assert_eq!(
            serde_json::from_slice::<SchemaAuthoritySnapshot>(
                &serde_json::to_vec(&authority).unwrap()
            )
            .unwrap(),
            authority
        );

        let runtime = configured_runtime(registry);
        commit(
            execution,
            &runtime,
            WorkerIntentBatch::new("serialized-authority").push(entity(1, 0)),
        );
        let checkpoint = runtime
            .durability_authority()
            .checkpoint(execution)
            .unwrap();
        let image = &checkpoint.branch_root_schema_images_for_test()[0];
        let compact = rmp_serde::to_vec(image).unwrap();
        let fields: Vec<IgnoredAny> = rmp_serde::from_slice(&compact).unwrap();
        assert_eq!(fields.len(), 10);
        let (_, _, _, _, _, _, _, derived, domains, content): (
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            IgnoredAny,
            Vec<DerivedRelationDefinitionParts>,
            Vec<ProjectedMemberDomainParts>,
            crate::content::RelationalContentSchemaSnapshot,
        ) = rmp_serde::from_slice(&compact).unwrap();
        assert!(derived.is_empty());
        assert_eq!(domains, authority.projected_member_domains);
        assert_eq!(
            content,
            crate::content::RelationalContentSchemaSnapshot::default()
        );
        for bytes in [compact, rmp_serde::to_vec_named(image).unwrap()] {
            let decoded: DurableBranchRootSchemaImage = rmp_serde::from_slice(&bytes).unwrap();
            assert_eq!(&decoded, image);
            assert_eq!(
                decoded.readmit_registry().unwrap().0.authority_snapshot(),
                authority
            );
        }
        let decoded: DurableBranchRootSchemaImage =
            serde_json::from_slice(&serde_json::to_vec(image).unwrap()).unwrap();
        assert_eq!(
            decoded.readmit_registry().unwrap().0.authority_snapshot(),
            authority
        );
    }
}
