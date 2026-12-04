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
    rooted_contract_over(rooted_resource_path(mode))
}

/// `Grant -GrantFolder-> Folder -Nested*(depth)-> Folder -Contains-> Resource`.
fn nested_resource_path(depth: u32) -> ApplicationCapabilityResourcePath {
    let head = relation::<GrantFolder, Grant, Folder>("GrantFolder", "Grant", "Folder");
    let step = |relation: &str, to: &str, mode| {
        ApplicationAuthorizationTraversal::from_untrusted_parts(
            ARCHIVE_DECODE,
            TraversalParts {
                relation: relation.into(),
                from: "Folder".into(),
                to: to.into(),
                direction: Direction::Forward,
                mode,
            },
        )
    };
    let nested = Mode::Transitive {
        include_self: true,
        max_depth: ApplicationAuthorizationTransitiveDepth::new(depth).unwrap(),
    };
    ApplicationCapabilityResourcePath::from_untrusted_parts(
        ARCHIVE_DECODE,
        head,
        Some(folder_slot()),
        vec![
            step("Nested", "Folder", nested),
            step("FolderContainsResource", "Resource", Mode::Single),
        ],
    )
}

fn rooted_contract_over(resource_path: ApplicationCapabilityResourcePath) -> ErasedContract {
    let target = ApplicationCapabilityTargetDefinition::new(
        ApplicationCapabilityValueBinding::new(field("Action"), encoded(1_u64)).unwrap(),
        resource_path,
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

/// A capability's resource path recursing past the live-walk ceiling over a
/// relation without a closure is refused like an ability path; declaring the
/// closure admits it.
#[test]
fn deep_recursion_in_a_capability_resource_path_needs_a_declared_closure() {
    let nested = |closure: bool| {
        let integrity =
            crate::facade::application_schema::ApplicationRelationIntegrity::same_context_unbounded_retain_dangling();
        let integrity = if closure {
            integrity.recursive("nested_closure", 16, 100_000)
        } else {
            integrity
        };
        let mut members = rooted_members(rooted_contract_over(nested_resource_path(12)));
        members.push(ApplicationSchemaMember::Relation {
            relation: "Nested".into(),
            from: "Folder".into(),
            to: "Folder".into(),
            integrity: integrity.into(),
        });
        build_from_members(members.clone())?;
        crate::application_schema::member_closure::recursive_steps::validate(&members)
    };
    assert!(
        matches!(
            nested(false),
            Err(ApplicationSchemaDeclarationDenial::RecursiveAuthorizationRelationRequiresIndex {
                ref relation,
                ref rule,
                max_depth: 12,
            }) if relation == "Nested" && rule.starts_with("capability `")
        ),
        "{:?}",
        nested(false)
    );
    assert_eq!(nested(true), Ok(()));
}

#[test]
fn a_rooted_resource_extent_refuses_a_universal_step() {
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
