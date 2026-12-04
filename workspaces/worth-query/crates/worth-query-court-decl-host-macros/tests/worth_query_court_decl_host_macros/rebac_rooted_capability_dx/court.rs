//! Live runtime courts for rooted `ApplicationCapabilityResourcePath`
//! (`Grant -> Folder -> Document`) composed with delegation activation,
//! delegation narrowing, and capability revocation.
use std::sync::Arc;

use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_entry::*,
    primary_graph::*,
    runtime::{time::ControlledTime, ExecutionAllocationPolicy::SystemAllocation},
};

use super::inputs::*;
use super::program::{open_memory, open_with_siblings, principal, RootedHome};
use super::schema::*;

fn scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    )
}

fn admit_edit(
    home: &RootedHome,
    clock: &WorthQueryAdmissionClock,
    who: &str,
    doc: &str,
    folder: &str,
) -> bool {
    edit_evidence(home, clock, who, doc, folder).is_some()
}

fn edit_evidence(
    home: &RootedHome,
    clock: &WorthQueryAdmissionClock,
    who: &str,
    doc: &str,
    folder: &str,
) -> Option<impl std::fmt::Debug + PartialEq> {
    let app = home.primary_graph();
    let auth = principal(home, clock, who);
    let sc = scope(clock);
    app.with_application_advancement(&sc, |phase| {
        let selected = app.on_branch(app.current_world()).select(&phase).unwrap();
        let resolved = selected
            .resolve_authenticated_principal(
                &phase,
                &app.installed_schema()
                    .principal_binding(UserBinding::reference())
                    .unwrap(),
                &auth,
                &sc,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .unwrap();
        let cap = app
            .installed_schema()
            .capability(EditDocCapability::reference(), EditDocOp::reference())
            .unwrap();
        selected
            .admit_capability_access(
                &phase,
                &resolved,
                &cap,
                DocInput {
                    doc: doc.to_owned(),
                    folder: folder.to_owned(),
                    elevation: None,
                },
                &sc,
            )
            .ok()
            .map(|admitted| admitted.relational_counters())
    })
    .unwrap()
}

fn run_delegate(
    home: &RootedHome,
    clock: &WorthQueryAdmissionClock,
    who: &str,
    input: DelegateDocInput,
    key: u64,
) -> bool {
    let program = home.runtime();
    let projection = home.retain_invariant_projection_authority();
    let auth = principal(home, clock, who);
    let sc = scope(clock);
    let req = program.request(&auth, &sc);
    let mut cmd = req
        .retain_capability_delegation_in_program(
            program,
            UserBinding::reference(),
            DelegateDocCapability::reference(),
            EditDocCapability::reference(),
            EditDocOp::reference(),
            DelegateDocOp::reference(),
            input,
            key,
            Default::default(),
            move |phase, admission| {
                let projected = projection
                    .project_admitted_operation(
                        phase,
                        &admission,
                        |reader, doc| -> Result<(), String> {
                            reader
                                .require_decision_field(doc, DocumentRow::COL.doc_id)
                                .map_err(|e| format!("{e:?}"))?;
                            Ok(())
                        },
                        SystemAllocation,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                let (res, proj, _) = projected.into_parts();
                res?;
                let reads = program
                    .runtime()
                    .begin_projected_application_read_attempt(
                        phase,
                        admission,
                        proj,
                        SystemAllocation,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                reads
                    .complete_projected_dependencies(phase, SystemAllocation)
                    .map_err(|e| format!("{e:?}"))?
                    .materialize_capability_delegation_program(phase, SystemAllocation)
                    .map_err(|e| format!("{e:?}"))
            },
        )
        .unwrap_or_else(|(_, _, _, d)| panic!("delegation capture refused: {d:?}"));
    loop {
        match cmd.advance(&req) {
            WorthQueryCapabilityCommandAdvance::Progress(next) => cmd = next,
            WorthQueryCapabilityCommandAdvance::Completed(_) => return true,
            WorthQueryCapabilityCommandAdvance::Refused { .. }
            | WorthQueryCapabilityCommandAdvance::Terminal(_) => return false,
        }
    }
}

fn run_revoke(
    home: &RootedHome,
    clock: &WorthQueryAdmissionClock,
    who: &str,
    input: RevokeDocInput,
    key: u64,
) -> bool {
    let program = home.runtime();
    let projection = home.retain_invariant_projection_authority();
    let auth = principal(home, clock, who);
    let sc = scope(clock);
    let target_grant = input.target_grant.clone();
    let req = program.request(&auth, &sc);
    let mut cmd = req
        .retain_capability_revocation_in_program(
            program,
            UserBinding::reference(),
            RevokeDocCapability::reference(),
            RevokeDocOp::reference(),
            input,
            key,
            Default::default(),
            move |phase, admission| {
                let projected = projection
                    .project_admitted_operation(
                        phase,
                        &admission,
                        |reader, _doc| -> Result<(), String> {
                            let grant = reader
                                .resolve_entity(GrantRow::COL.grant_id, target_grant.clone())
                                .map_err(|e| format!("{e:?}"))?;
                            let folders = reader
                                .decision_relations_from(GrantFolder::reference(), &grant)
                                .map_err(|e| format!("{e:?}"))?;
                            let folder = folders
                                .first()
                                .ok_or_else(|| "missing grant folder".to_owned())?
                                .to();
                            reader
                                .require_decision_relation(GrantFolder::reference(), &grant, folder)
                                .map_err(|e| format!("{e:?}"))?;
                            let status = reader
                                .decision_field(&grant, GrantRow::COL.status)
                                .map_err(|e| format!("{e:?}"))?;
                            if status != Some(STATUS_ACTIVE) {
                                return Err("not active".into());
                            }
                            Ok(())
                        },
                        SystemAllocation,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                let (res, proj, _) = projected.into_parts();
                res?;
                let reads = program
                    .runtime()
                    .begin_projected_application_read_attempt(
                        phase,
                        admission,
                        proj,
                        SystemAllocation,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                let grant = reads
                    .resolve_entity(phase, GrantRow::COL.grant_id, target_grant.clone())
                    .map_err(|e| format!("{e:?}"))?;
                reads
                    .complete_projected_dependencies(phase, SystemAllocation)
                    .map_err(|e| format!("{e:?}"))?
                    .materialize_capability_revocation_program(&grant)
                    .map_err(|e| format!("{e:?}"))
            },
        )
        .unwrap_or_else(|(_, _, _, d)| panic!("revocation capture refused: {d:?}"));
    loop {
        match cmd.advance(&req) {
            WorthQueryCapabilityCommandAdvance::Progress(next) => cmd = next,
            WorthQueryCapabilityCommandAdvance::Completed(_) => return true,
            WorthQueryCapabilityCommandAdvance::Refused { .. }
            | WorthQueryCapabilityCommandAdvance::Terminal(_) => return false,
        }
    }
}

#[test]
fn a_rooted_capability_reaches_its_descendants_and_refuses_a_sibling_root() {
    let time = Arc::new(ControlledTime::at_unix_secs(100));
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(time);
    for document in ["D4", "D5"] {
        assert!(admit_edit(&home, &clock, "alice", document, "F1"));
        assert!(!admit_edit(&home, &clock, "alice", document, "F2"));
    }
    assert!(!admit_edit(&home, &clock, "alice", "D6", "F1"));
}

#[test]
fn unrelated_siblings_do_not_change_the_rooted_capability_evidence() {
    let time = || Arc::new(ControlledTime::at_unix_secs(100));
    let clock = WorthQueryAdmissionClock::system();
    let sparse = open_memory(time());
    let populated = open_with_siblings(time(), 8);
    for document in ["D4", "D5"] {
        let evidence = edit_evidence(&sparse, &clock, "alice", document, "F1").unwrap();
        assert_eq!(
            edit_evidence(&populated, &clock, "alice", document, "F1"),
            Some(evidence),
        );
    }
}

#[test]
fn rooted_delegation_activation_narrowing_and_revocation_enforce_folder_root() {
    let time = Arc::new(ControlledTime::at_unix_secs(100));
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(time);

    // Baseline: alice holds rooted G_ROOT on F1 (covering D1 & D2, not D3); bob holds nothing.
    assert!(admit_edit(&home, &clock, "alice", "D1", "F1"));
    assert!(admit_edit(&home, &clock, "alice", "D2", "F1"));
    assert!(!admit_edit(&home, &clock, "alice", "D3", "F2"));
    assert!(!admit_edit(&home, &clock, "alice", "D1", "F2"));
    assert!(!admit_edit(&home, &clock, "bob", "D1", "F1"));

    // Unnarrowed delegation (remaining = 2 == parent remaining) MUST be refused.
    assert!(!run_delegate(
        &home,
        &clock,
        "alice",
        DelegateDocInput {
            doc: "D1".into(),
            folder: "F1".into(),
            parent_grant: "G_ROOT".into(),
            grantee_user_id: 2,
            child_key: "grant-child-bad".into(),
            child_grant_id: "G_CHILD_BAD".into(),
            workflow: "wf-1".into(),
            valid_from: 10,
            valid_until: 900,
            remaining: 2,
        },
        1,
    ));

    // Narrowed delegation activates G_CHILD linked to Folder F1 (NOT Document D1!).
    assert!(
        run_delegate(
            &home,
            &clock,
            "alice",
            DelegateDocInput {
                doc: "D1".into(),
                folder: "F1".into(),
                parent_grant: "G_ROOT".into(),
                grantee_user_id: 2,
                child_key: "grant-child-1".into(),
                child_grant_id: "G_CHILD".into(),
                workflow: "wf-1".into(),
                valid_from: 10,
                valid_until: 900,
                remaining: 1,
            },
            2,
        ),
        "narrowed rooted delegation must commit child grant on Folder F1"
    );

    // Bob now has delegated rooted access to BOTH D1 and D2 under F1, but NOT D3 or mismatched F2.
    assert!(admit_edit(&home, &clock, "bob", "D1", "F1"));
    assert!(admit_edit(&home, &clock, "bob", "D2", "F1"));
    assert!(!admit_edit(&home, &clock, "bob", "D3", "F2"));
    assert!(!admit_edit(&home, &clock, "bob", "D1", "F2"));

    // Live rooted revocation binds F1 via FolderSlot and revokes G_CHILD.
    assert!(
        run_revoke(
            &home,
            &clock,
            "alice",
            RevokeDocInput {
                doc: "D1".into(),
                folder: "F1".into(),
                target_grant: "G_CHILD".into(),
            },
            3,
        ),
        "rooted capability revocation must bind Folder F1 and commit"
    );

    // Bob is immediately refused on D1 & D2; alice's parent G_ROOT remains active.
    assert!(!admit_edit(&home, &clock, "bob", "D1", "F1"));
    assert!(!admit_edit(&home, &clock, "bob", "D2", "F1"));
    assert!(admit_edit(&home, &clock, "alice", "D1", "F1"));
}

#[test]
fn seeded_resource_admission_respects_its_root_and_depth() {
    use crate::auth_trace::{seeds, Row};
    let home = open_memory(Arc::new(ControlledTime::at_unix_secs(100)));
    let clock = WorthQueryAdmissionClock::system();
    seeds("resource", |_, choice| {
        let (root, resource, depth, folder, document, expected) = [
            (0, 4, 2, "F1", "D4", true),
            (0, 6, 3, "F1", "D5", true),
            (1, 6, 3, "F2", "D5", false),
            (0, 5, 2, "F1", "D6", false),
        ][choice];
        let accepted = admit_edit(&home, &clock, "alice", document, folder);
        assert_eq!(accepted, expected);
        vec![Row {
            took: "Capability",
            accepted,
            root,
            resource,
            depth,
            ..Row::default()
        }]
    });
}
