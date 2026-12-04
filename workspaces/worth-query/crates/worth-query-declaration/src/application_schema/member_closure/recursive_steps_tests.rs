//! Deep recursion over a relation without a declared closure is refused at
//! schema validation, naming the relation and the rule with the fix; the
//! same rule over a declared closure installs, and shallow recursion keeps
//! walking live.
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

/// `User -Member-> Folder -Contains*(depth)-> Folder`, scoped to Folder.
fn members(depth: u32, closure: bool) -> Vec<ApplicationSchemaMember> {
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
                        max_depth: ApplicationAuthorizationTransitiveDepth::new(depth).unwrap(),
                    },
                ),
            ],
            predicates: Vec::new(),
            field_constraints: Vec::new(),
        },
    );
    let integrity = ApplicationRelationIntegrity::same_context_unbounded_retain_dangling();
    let contains = if closure {
        integrity.recursive("folder_closure", 16, 100_000)
    } else {
        integrity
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
            paths: vec![path],
        },
    ]
}

#[test]
fn deep_recursion_over_an_undeclared_relation_is_refused_with_the_fix() {
    let refused = super::recursive_steps::validate(&members(12, false))
        .expect_err("twelve hops need a declared closure");
    assert_eq!(
        refused,
        ApplicationSchemaDeclarationDenial::RecursiveAuthorizationRelationRequiresIndex {
            relation: "Contains".into(),
            rule: "ability `ReadFolder`".into(),
            max_depth: 12,
        }
    );
    let message = refused.to_string();
    assert!(
        message.contains("recursive(index = \"Contains_closure\", max_depth = 12"),
        "the diagnostic suggests the declaration: {message}"
    );
}

#[test]
fn a_declared_closure_admits_deep_recursion_and_shallow_recursion_walks_live() {
    assert_eq!(super::recursive_steps::validate(&members(12, true)), Ok(()));
    assert_eq!(super::recursive_steps::validate(&members(8, false)), Ok(()));
}

#[test]
fn a_closure_on_a_relation_between_two_kinds_is_invalid() {
    let closure = ApplicationRelationIntegrity::same_context_unbounded_retain_dangling()
        .recursive("member_closure", 4, 10);
    let record: crate::application_schema::ApplicationRelationIntegrityRecord = closure.into();
    let recursion = record.recursive.expect("declared");
    assert!(recursion.is_valid("Folder", "Folder"));
    assert!(!recursion.is_valid("User", "Folder"));
}
