//! A materialized ability is admitted only when its single allow path can be
//! materialized exactly; every other shape is refused naming the ability and
//! the requirement it misses.
use crate::application_schema::{
    ApplicationAuthorizationPath, ApplicationAuthorizationPathEffect,
    ApplicationAuthorizationTransitiveDepth, ApplicationAuthorizationTraversal,
    ApplicationAuthorizationTraversalDirection as Direction,
    ApplicationAuthorizationTraversalMode as Mode, ApplicationRelationIntegrity,
    ApplicationSchemaDeclarationDenial, ApplicationSchemaMember,
    WorthQueryPortableApplicationAuthorizationPathParts as PathParts,
    WorthQueryPortableApplicationAuthorizationTraversalParts as TraversalParts,
};
use crate::archive_decode_authority::ARCHIVE_DECODE;

struct Shape {
    step_depth: u32,
    closure_depth: Option<u32>,
    paths: usize,
    index: &'static str,
}

const ADMITTED: Shape = Shape {
    step_depth: 8,
    closure_depth: Some(8),
    paths: 1,
    index: "read_materialized",
};

/// `User -Member-> Folder -Contains*(step_depth)-> Folder`, materialized.
fn members(shape: Shape) -> Vec<ApplicationSchemaMember> {
    let traversal = |relation: &str, from: &str, to: &str, mode| {
        ApplicationAuthorizationTraversal::from_untrusted_parts(
            ARCHIVE_DECODE,
            TraversalParts {
                relation: relation.into(),
                from: from.into(),
                to: to.into(),
                direction: Direction::Forward,
                mode,
            },
        )
    };
    let path = ApplicationAuthorizationPath::from_untrusted_parts(
        ARCHIVE_DECODE,
        PathParts {
            effect: ApplicationAuthorizationPathEffect::Allow,
            principal_entity: "User".into(),
            scope_entity: "Folder".into(),
            traversals: vec![
                traversal("Member", "User", "Folder", Mode::Single),
                traversal(
                    "Contains",
                    "Folder",
                    "Folder",
                    Mode::Transitive {
                        include_self: true,
                        max_depth: ApplicationAuthorizationTransitiveDepth::new(shape.step_depth)
                            .unwrap(),
                    },
                ),
            ],
            predicates: Vec::new(),
            field_constraints: Vec::new(),
        },
    );
    let integrity = ApplicationRelationIntegrity::same_context_unbounded_retain_dangling();
    let contains = match shape.closure_depth {
        Some(depth) => integrity.recursive("folder_closure", depth, 100_000),
        None => integrity,
    };
    vec![
        ApplicationSchemaMember::Relation {
            relation: "Contains".into(),
            from: "Folder".into(),
            to: "Folder".into(),
            integrity: contains.into(),
        },
        ApplicationSchemaMember::AbilityPolicy {
            ability: "ReadFolder".into(),
            scope_entity: "Folder".into(),
            policy: "FolderPolicy".into(),
            paths: vec![path; shape.paths],
        },
        ApplicationSchemaMember::AbilityMaterialization {
            ability: "ReadFolder".into(),
            index: shape.index.into(),
            max_pairs: 1_000_000,
        },
    ]
}

fn reason(shape: Shape) -> Option<&'static str> {
    match super::materialized_abilities::validate(&members(shape)) {
        Ok(()) => None,
        Err(ApplicationSchemaDeclarationDenial::InvalidAbilityMaterialization {
            ability,
            reason,
        }) => {
            assert_eq!(ability, "ReadFolder");
            Some(reason)
        }
        Err(other) => panic!("unexpected denial {other:?}"),
    }
}

#[test]
fn a_single_path_over_a_covering_closure_is_admitted() {
    assert_eq!(reason(ADMITTED), None);
}

#[test]
fn every_unmaterializable_shape_is_refused_with_its_reason() {
    assert_eq!(
        reason(Shape {
            closure_depth: None,
            ..ADMITTED
        }),
        Some("a transitive step recurses over a relation without a closure")
    );
    assert_eq!(
        reason(Shape {
            step_depth: 4,
            ..ADMITTED
        }),
        Some("a transitive step is shallower than its relation's closure")
    );
    assert_eq!(
        reason(Shape {
            paths: 2,
            ..ADMITTED
        }),
        Some("the ability's policy must have exactly one path")
    );
    assert_eq!(
        reason(Shape {
            index: "folder_closure",
            ..ADMITTED
        }),
        Some("the index name is already declared by another closure or ability")
    );
    assert_eq!(
        reason(Shape {
            index: "no spaces",
            ..ADMITTED
        }),
        Some("the index name must be ASCII letters, digits, `_`, `-` or `.`")
    );
    let message = ApplicationSchemaDeclarationDenial::InvalidAbilityMaterialization {
        ability: "ReadFolder".into(),
        reason: "the path must allow",
    }
    .to_string();
    assert!(
        message.contains("ability `ReadFolder` cannot be fully materialized"),
        "{message}"
    );
}

#[test]
fn a_path_past_the_step_ceiling_is_refused_by_name() {
    let mut members = members(ADMITTED);
    let ApplicationSchemaMember::AbilityPolicy { paths, .. } = &mut members[1] else {
        unreachable!("the policy member")
    };
    let single = paths[0].traversals()[0].clone();
    paths[0] = ApplicationAuthorizationPath::from_untrusted_parts(
        ARCHIVE_DECODE,
        PathParts {
            effect: ApplicationAuthorizationPathEffect::Allow,
            principal_entity: "User".into(),
            scope_entity: "Folder".into(),
            traversals: vec![
                single;
                super::materialized_abilities::MATERIALIZED_ABILITY_MAXIMUM_STEPS + 1
            ],
            predicates: Vec::new(),
            field_constraints: Vec::new(),
        },
    );
    assert_eq!(
        super::materialized_abilities::validate(&members),
        Err(
            ApplicationSchemaDeclarationDenial::InvalidAbilityMaterialization {
                ability: "ReadFolder".into(),
                reason: "the path must take at most 16 steps",
            }
        )
    );
}
