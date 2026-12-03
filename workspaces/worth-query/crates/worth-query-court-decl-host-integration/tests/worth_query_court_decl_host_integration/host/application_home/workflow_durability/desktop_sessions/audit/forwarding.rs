//! Preview and audit use the same Home that registered the workflow.
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use super::*;
use document::schema::Document;
use worth_query_host::facade::{
    audit::{WorthQueryImpactDependency, WorthQueryImpactRole, WorthQueryReferencedByDenial},
    WorthQueryPreviewDiscardDenial,
};

#[test]
fn registered_workflow_home_keeps_what_if_previews_available() {
    let trusted = trusted_now();
    let location = Location::Directory(super::super::super::super::fixture::location());
    let (home, authentication) = open(&location, &trusted);
    let (operator, _) = principals(&home);
    let original_branch = home.active_branch();
    set_retention(&home, &home.session(&operator), 2, 4501);

    let discarded = home
        .fork_preview("discarded what-if", PreviewMode::RelationalOnly)
        .unwrap();
    let scratch = home
        .session(&operator)
        .on_branch(discarded.branch().unwrap());
    set_retention(&home, &scratch, 8, 4502);
    drop(scratch);
    discarded.discard(&home).unwrap();
    assert_eq!(home.active_branch(), original_branch);
    assert_eq!(
        retention_at(&home.session(&operator).pin_snapshot().unwrap()),
        2
    );

    let adopted = home
        .fork_preview("adopted what-if", PreviewMode::RelationalOnly)
        .unwrap();
    let branch = adopted.branch().unwrap();
    let what_if = home.session(&operator).on_branch(branch);
    set_retention(&home, &what_if, 7, 4503);
    assert_eq!(
        retention_at(&home.session(&operator).pin_snapshot().unwrap()),
        2
    );
    drop(what_if);
    assert_eq!(home.adopt_preview(adopted).unwrap(), original_branch);
    assert_eq!(home.active_branch(), branch);
    assert_eq!(
        retention_at(&home.session(&operator).pin_snapshot().unwrap()),
        7
    );
    assert!(matches!(
        home.close_branch(branch),
        Err(WorthQueryPreviewDiscardDenial::ActiveBranchProtected)
    ));

    drop(authentication);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

#[test]
fn entity_impact_and_referenced_by_read_installed_meaning_first() {
    let trusted = trusted_now();
    let (home, _authentication) = open(&Location::MemoryOnly, &trusted);
    let (operator, reviewer) = principals(&home);
    let session = home.session(&operator);
    let impact = session.entity_impact(Document::reference());
    assert_eq!(impact.entity(), "Document");
    assert!(impact
        .incoming()
        .iter()
        .all(|incoming| incoming.edge().to() == "Document"));
    assert!(impact
        .outgoing()
        .iter()
        .all(|edge| edge.from() == "Document"));
    let scoped: Vec<&str> = impact
        .dependencies()
        .iter()
        .filter_map(|dependency| match dependency {
            WorthQueryImpactDependency::Capability {
                capability,
                role: WorthQueryImpactRole::ScopeEntity,
                ..
            } => Some(capability.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        scoped.contains(&"PayloadCapability") && scoped.contains(&"MetadataCapability"),
        "{impact:#?}"
    );

    // The subject read selects its scoped document itself, so it reads no
    // incoming link; it refuses before admission, for any principal.
    for principal in [&operator, &reviewer] {
        let refused = home.session(principal).referenced_by(SubjectInput {
            identity: DOCUMENT_IDENTITY.to_owned(),
        });
        assert!(
            matches!(
                refused,
                Err(WorthQueryReferencedByDenial::NotAnIncomingReference { ref query })
                    if query == "history_subject_read"
            ),
            "{refused:?}"
        );
    }
}
