//! Cold self edges need equal endpoints and a relation that admits self edges.
use super::validate_links;
use crate::application_schema::{
    ApplicationOperationBodyCreation as Creation, ApplicationOperationBodyCreationLink as Link,
    ApplicationOperationBodyCreationLinkDirection as Direction,
    ApplicationOperationBodyCreationLinkPosture as Posture,
    ApplicationOperationBodyCreationLinkSource as Source, ApplicationOperationBodyProgram as Body,
    ApplicationRelationIntegrity as Integrity, ApplicationSchemaDeclarationDenial as Denial,
    ApplicationSchemaMember as Member,
};
use crate::archive_decode_authority::ARCHIVE_DECODE;
fn self_edge(from: &str) -> Body {
    let link = Link {
        relation: "Watches".into(),
        from: from.into(),
        to: "Project".into(),
        key: "watch-self".into(),
        direction: Direction::SelfEdge,
        posture: Posture::Append,
        source: Source::Scope,
    };
    let creation =
        Creation::from_untrusted(ARCHIVE_DECODE, "Project".into(), "project".into(), vec![])
            .with_untrusted_links(vec![link]);
    Body::from_untrusted_in_scope(
        ARCHIVE_DECODE,
        "Workspace".into(),
        vec![],
        Some(creation),
        vec![],
    )
}
fn members(from: &str, integrity: Integrity) -> Vec<Member> {
    let link = self_edge(from).creation().unwrap().links()[0].program_target();
    vec![
        Member::Relation {
            relation: "Watches".into(),
            from: from.into(),
            to: "Project".into(),
            integrity: integrity.into(),
        },
        Member::OperationProgram {
            operation: "NewProject".into(),
            target: link,
        },
    ]
}
#[test]
fn cold_self_edge_requires_a_self_edge_relation_and_equal_endpoints() {
    let admitting = Integrity::same_context_unbounded_retain_dangling();
    let refusing = Integrity::same_context_no_self_edges_unbounded_retain_dangling();
    let refused = Err(Denial::program_body_dependency("NewProject"));
    assert_eq!(
        validate_links(
            "NewProject",
            &self_edge("Project"),
            &members("Project", admitting)
        ),
        Ok(())
    );
    // Fully declared, but the relation itself forbids self edges.
    assert_eq!(
        validate_links(
            "NewProject",
            &self_edge("Project"),
            &members("Project", refusing)
        ),
        refused
    );
    // A forged self edge naming a different source endpoint is not a self edge.
    assert_eq!(
        validate_links(
            "NewProject",
            &self_edge("Workspace"),
            &members("Workspace", admitting)
        ),
        refused
    );
}

#[test]
fn cold_principal_link_must_match_the_declared_direction() {
    use crate::application_operation::{
        ApplicationMutationDescription, ApplicationMutationDescriptionParts,
        ApplicationMutationScopeDescription, ApplicationMutationScopeResolutionMode,
        ApplicationWorkflowExecutionRequirements,
    };
    use crate::application_schema::ApplicationFieldBindingLocus;
    use crate::portable_identity::WorthQueryPortableTypeIdentity;
    use worth_foundational::facade::ScalarAspectType;

    let link = Link {
        relation: "OpenedProject".into(),
        from: "Principal".into(),
        to: "Project".into(),
        key: "opener".into(),
        direction: Direction::FromScope,
        posture: Posture::Append,
        source: Source::Principal {
            mutation_binding: "creator".into(),
            principal_binding: "actor".into(),
            identity: ApplicationFieldBindingLocus::new("Principal", "Facts", "Id"),
        },
    };
    let identity = WorthQueryPortableTypeIdentity::declared;
    let mut members = vec![
        Member::Relation {
            relation: link.relation.clone(),
            from: link.from.clone(),
            to: link.to.clone(),
            integrity: Integrity::same_context_unbounded_retain_dangling().into(),
        },
        Member::OperationProgram {
            operation: "NewProject".into(),
            target: link.program_target(),
        },
        Member::ApplicationMutation {
            description: ApplicationMutationDescription::from_untrusted_parts(
                ARCHIVE_DECODE,
                ApplicationMutationDescriptionParts {
                    binding_identity: identity("creator"),
                    operation: "NewProject".into(),
                    input_identity: identity("input"),
                    result_identity: identity("result"),
                    denial_identity: identity("denial"),
                    scope: ApplicationMutationScopeDescription {
                        entity: "Workspace".into(),
                        aspect: "Facts".into(),
                        field: "Id".into(),
                        resolution: ApplicationMutationScopeResolutionMode::InputField,
                    },
                    output_roles: vec![],
                    output_role_families: vec![],
                    workflow_execution_requirements:
                        ApplicationWorkflowExecutionRequirements::not_applicable(),
                    inspection_disclosure: None,
                },
            ),
        },
        Member::PrincipalBinding {
            binding: "actor".into(),
            global_source: None,
            mapping_entity: "Mapping".into(),
            identity_aspect: "Facts".into(),
            identity_field: "Identity".into(),
            status_aspect: "Facts".into(),
            status_field: "Status".into(),
            target_relation: "MappingPrincipal".into(),
            principal_entity: "Principal".into(),
            principal_identity_aspect: "Facts".into(),
            principal_identity_field: "Id".into(),
            principal_identity_scalar_family: ScalarAspectType::UInt64,
            principal_identity_value_type: "u64".into(),
        },
    ];
    members.extend(
        link.source_reads()
            .into_iter()
            .map(|target| Member::OperationDecisionRead {
                operation: "NewProject".into(),
                target,
            }),
    );
    let body = |link| {
        let creation =
            Creation::from_untrusted(ARCHIVE_DECODE, "Project".into(), "project".into(), vec![])
                .with_untrusted_links(vec![link]);
        Body::from_untrusted_in_scope(
            ARCHIVE_DECODE,
            "Workspace".into(),
            vec![],
            Some(creation),
            vec![],
        )
    };
    assert_eq!(
        validate_links("NewProject", &body(link.clone()), &members),
        Ok(())
    );
    let reversed = Link {
        direction: Direction::ToScope,
        ..link
    };
    assert_eq!(
        validate_links("NewProject", &body(reversed), &members),
        Err(Denial::program_body_dependency("NewProject"))
    );
}
