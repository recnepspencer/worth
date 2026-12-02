//! Rooted capability resource paths compose with delegation, delegation
//! activation, emergency elevation, and capability revocation, and transitive
//! ReBAC depth/self-relation laws enforce finite bounds at declaration time.
use super::*;
use crate::application_capability::{
    ApplicationCapabilityContextEntitySlotBinding, ApplicationCapabilityDelegationDepth,
    ApplicationCapabilityResourcePath,
};
use crate::application_schema::{
    ApplicationAuthorizationPath, ApplicationAuthorizationPathEffect,
    ApplicationAuthorizationTransitiveDepth, ApplicationAuthorizationTraversal,
    ApplicationAuthorizationTraversalDirection as Direction,
    ApplicationAuthorizationTraversalMode as Mode,
    WorthQueryPortableApplicationAuthorizationPathParts as PathParts,
    WorthQueryPortableApplicationAuthorizationTraversalParts as TraversalParts,
};
use crate::archive_decode_authority::ARCHIVE_DECODE;

struct Folder;
struct GrantFolder;
struct FolderSlot;

fn folder_slot() -> ApplicationCapabilityContextEntitySlotBinding {
    ApplicationCapabilityContextEntitySlotBinding::from_reference(
        ApplicationCapabilityContextEntitySlotRef::<Schema, Context, FolderSlot, Folder>::from_schema_identifiers(
            ApplicationCapabilityContextRef::<Schema, Context>::from_schema_identifier("Context"),
            "FolderSlot",
            ApplicationEntityRef::<Schema, Folder>::from_schema_identifier("Folder"),
        ),
    )
}

fn rooted_allow_clause() -> ApplicationCapabilityGraphClause {
    let path = ApplicationAuthorizationPath::from_untrusted_parts(
        ARCHIVE_DECODE,
        PathParts {
            effect: ApplicationAuthorizationPathEffect::Allow,
            principal_entity: "Principal".into(),
            scope_entity: "Resource".into(),
            traversals: vec![
                ApplicationAuthorizationTraversal::from_untrusted_parts(
                    ARCHIVE_DECODE,
                    TraversalParts {
                        relation: "Grantee".into(),
                        from: "Principal".into(),
                        to: "Grant".into(),
                        direction: Direction::Forward,
                        mode: Mode::Single,
                    },
                ),
                ApplicationAuthorizationTraversal::from_untrusted_parts(
                    ARCHIVE_DECODE,
                    TraversalParts {
                        relation: "GrantFolder".into(),
                        from: "Grant".into(),
                        to: "Folder".into(),
                        direction: Direction::Forward,
                        mode: Mode::Single,
                    },
                ),
                ApplicationAuthorizationTraversal::from_untrusted_parts(
                    ARCHIVE_DECODE,
                    TraversalParts {
                        relation: "FolderContainsResource".into(),
                        from: "Folder".into(),
                        to: "Resource".into(),
                        direction: Direction::Forward,
                        mode: Mode::Single,
                    },
                ),
            ],
            predicates: Vec::new(),
            field_constraints: Vec::new(),
        },
    );
    let anchor = ApplicationCapabilityPathContextAnchor::after_forward(
        ApplicationRelationRef::<Schema, GrantFolder, Grant, Folder>::from_schema_identifiers(
            "GrantFolder",
            "Grant",
            "Folder",
            crate::facade::application_schema::ApplicationRelationIntegrity::same_context_unbounded_retain_dangling(),
        ),
        ApplicationCapabilityContextEntitySlotRef::<Schema, Context, FolderSlot, Folder>::from_schema_identifiers(
            ApplicationCapabilityContextRef::<Schema, Context>::from_schema_identifier("Context"),
            "FolderSlot",
            ApplicationEntityRef::<Schema, Folder>::from_schema_identifier("Folder"),
        ),
    );
    ApplicationCapabilityGraphClause::new(path).anchored([anchor])
}

fn rooted_resource_path(mode: Mode) -> ApplicationCapabilityResourcePath {
    let head = relation::<GrantFolder, Grant, Folder>("GrantFolder", "Grant", "Folder");
    let step = ApplicationAuthorizationTraversal::from_untrusted_parts(
        ARCHIVE_DECODE,
        TraversalParts {
            relation: "FolderContainsResource".into(),
            from: "Folder".into(),
            to: "Resource".into(),
            direction: Direction::Forward,
            mode,
        },
    );
    ApplicationCapabilityResourcePath::from_untrusted_parts(
        ARCHIVE_DECODE,
        head,
        Some(folder_slot()),
        vec![step],
    )
}

fn rooted_delegable_contract(mode: Mode) -> ErasedContract {
    let target = ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(field("Action"), encoded(1_u64)).unwrap(),
        rooted_resource_path(mode),
        ApplicationCapabilityRelationDimension::not_applicable(),
        ApplicationCapabilityFieldDimension::bound(field("Field")).unwrap(),
        ApplicationCapabilityValueBinding::new(field("Purpose"), encoded(1_u64)).unwrap(),
    );
    let currentness = ApplicationCapabilityCurrentnessDefinition::new(
        ApplicationCapabilityValueBinding::new(field("Status"), encoded(1_u64)).unwrap(),
        ApplicationCapabilityWorkflowDefinition::new(
            binding("Workflow"),
            resource_binding("ResourceWorkflow"),
        ),
        ApplicationCapabilityValidityDefinition::new(
            ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
            binding("ValidFrom"),
            binding("ValidThrough"),
        ),
    );
    let composition = ApplicationCapabilityComposition::new(
        ApplicationCapabilityDecisionComposition::new(
            ApplicationCapabilityAllowRule::new(ApplicationCapabilityGraphRule::any([
                rooted_allow_clause(),
            ])),
            ApplicationCapabilityDenyRule::not_applicable(),
            ApplicationCapabilityConflictRule::not_applicable(),
        ),
        ApplicationCapabilityActorComposition::new(
            ApplicationCapabilitySeparationOfDutyRule::not_applicable(),
            ApplicationCapabilityDistinctActorRule::not_applicable(),
            crate::application_capability::ApplicationCapabilityRecordedActorRule::not_applicable(),
        ),
        ApplicationCapabilityPropagationComposition::new(
            ApplicationCapabilityDelegationRule::narrow_all_dimensions(
                ApplicationCapabilityDelegationDepth::new(2).unwrap(),
            ),
            ApplicationCapabilityDisclosureRule::permit([
                ApplicationCapabilityScopeGuard::requiring([
                    ApplicationCapabilityAcceptedValues::one_of(field("Field"), [encoded(1_u64)])
                        .unwrap(),
                ]),
            ]),
        ),
    );
    ApplicationCapabilityContractBuilder::new(
        ApplicationCapabilityRef::<Schema, Capability>::from_test_declaration(
            "Capability",
            crate::portable_identity::WorthQueryPortableTypeIdentity::declared("Capability"),
        ),
        ApplicationOperationRef::<Schema, Operation, ()>::from_declaration(),
        ApplicationEntityRef::<Schema, Grant>::from_schema_identifier("Grant"),
    )
    .target(target)
    .constraints(ApplicationCapabilityConstraintDefinition::new(
        ApplicationCapabilityFieldDimension::bound(field("Amount")).unwrap(),
        ApplicationCapabilityCardinalityDimension::One,
        currentness,
        ApplicationCapabilityContextRef::<Schema, Context>::from_schema_identifier("Context"),
    ))
    .delegation(delegation_definition())
    .composition(composition)
    .elevation(ApplicationCapabilityElevationRule::not_applicable())
    .build()
    .erased()
    .clone()
}

fn rooted_members(contract: ErasedContract) -> Vec<ApplicationSchemaMember> {
    let mut all = members(contract);
    all.push(ApplicationSchemaMember::Entity {
        entity: "Folder".to_owned(),
    });
    all.push(relation_member("GrantFolder", "Grant", "Folder"));
    all.push(relation_member(
        "FolderContainsResource",
        "Folder",
        "Resource",
    ));
    all.push(
        ApplicationSchemaMember::ApplicationCapabilityContextEntitySlot {
            context: "Context".to_owned(),
            context_type: crate::portable_identity::WorthQueryPortableTypeIdentity::declared(
                "Context",
            ),
            slot: "FolderSlot".to_owned(),
            slot_type: crate::portable_identity::WorthQueryPortableTypeIdentity::declared(
                "FolderSlot",
            ),
            entity: "Folder".to_owned(),
        },
    );
    all
}

#[test]
fn rooted_resource_path_installs_with_delegation_narrowing() {
    let contract = rooted_delegable_contract(Mode::Single);
    assert_eq!(build_from_members(rooted_members(contract)), Ok(()));
}

#[test]
fn rooted_resource_path_rejects_non_single_traversal_step() {
    let contract = rooted_delegable_contract(Mode::All);
    assert_eq!(
        build_from_members(rooted_members(contract)),
        Err(ApplicationSchemaDeclarationDenial::InvalidApplicationCapability)
    );
}

#[test]
fn transitive_depth_bounds_and_self_relation_closure_are_enforced() {
    assert_eq!(ApplicationAuthorizationTransitiveDepth::new(0), None);
    assert_eq!(
        ApplicationAuthorizationTransitiveDepth::new(
            ApplicationAuthorizationTransitiveDepth::PLATFORM_MAXIMUM + 1
        ),
        None
    );
    let max = ApplicationAuthorizationTransitiveDepth::new(
        ApplicationAuthorizationTransitiveDepth::PLATFORM_MAXIMUM,
    )
    .expect("platform maximum is valid");
    assert_eq!(max.maximum(), 64);

    // A transitive step over a non-self relation (Principal -> Resource) must be refused by schema closure.
    let bad_path = ApplicationAuthorizationPath::from_untrusted_parts(
        ARCHIVE_DECODE,
        PathParts {
            effect: ApplicationAuthorizationPathEffect::Allow,
            principal_entity: "Principal".into(),
            scope_entity: "Resource".into(),
            traversals: vec![ApplicationAuthorizationTraversal::from_untrusted_parts(
                ARCHIVE_DECODE,
                TraversalParts {
                    relation: "PrincipalResource".into(),
                    from: "Principal".into(),
                    to: "Resource".into(),
                    direction: Direction::Forward,
                    mode: Mode::Transitive {
                        include_self: true,
                        max_depth: ApplicationAuthorizationTransitiveDepth::new(4).unwrap(),
                    },
                },
            )],
            predicates: Vec::new(),
            field_constraints: Vec::new(),
        },
    );
    assert!(bad_path.uses_extended_traversals());
    let members = vec![
        ApplicationSchemaMember::Entity {
            entity: "Principal".into(),
        },
        ApplicationSchemaMember::Entity {
            entity: "Resource".into(),
        },
        relation_member("PrincipalResource", "Principal", "Resource"),
        ApplicationSchemaMember::Ability {
            ability: "Read".into(),
            scope_entity: "Resource".into(),
        },
        ApplicationSchemaMember::Policy {
            policy: "ReadPolicy".into(),
        },
        ApplicationSchemaMember::AbilityPolicy {
            ability: "Read".into(),
            scope_entity: "Resource".into(),
            policy: "ReadPolicy".into(),
            paths: vec![bad_path],
        },
    ];
    let err = crate::application_schema::member_closure::validate_member_closure(&members)
        .expect_err("non-self transitive step must fail schema closure");
    assert!(matches!(
        err,
        ApplicationSchemaDeclarationDenial::InvalidAbilityPolicy
    ));
}
