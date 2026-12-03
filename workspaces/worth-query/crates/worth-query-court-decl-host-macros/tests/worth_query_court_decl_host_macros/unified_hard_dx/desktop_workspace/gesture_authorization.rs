//! Modal operations recheck the governing Home principal and branch.
use std::{path::Path, time::Duration};

use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionTimeController,
    branches::{BranchAbility, BranchAuthorization, BranchDenial, BranchProtection},
    undo::UndoDenial,
    workspace::SessionWorkspaceDenial,
    WorkspaceGestureAdoptDenial, WorthQueryPreviewAdoptDenial,
};
use worth_query_host::Home;

use super::super::{authorization::governs, courts::temp_home_path};
use super::support::{borrowed, config, open, retire, set, DaymarkHome};

fn with_media(case: &str, mut exercise: impl FnMut(Option<&Path>)) {
    let directory = temp_home_path(case);
    exercise(None);
    exercise(Some(&directory));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_fixed_proof_expires_before_begin_and_adoption() {
    with_media("modal-expired-proof", |directory| {
        let time = WorthQueryAdmissionTimeController::new().unwrap();
        time.hold();
        let clock = time.clock();
        let home = open(directory, &clock);
        let proof = borrowed(&home, &clock).current_principal();
        let session = home.session(&proof).into_owned();
        let main = home.active_branch();
        let gesture = session.begin_gesture("edit").unwrap();
        gesture.run(set(1, "DONE")).unwrap();

        time.advance(Duration::from_secs(601)).unwrap();
        assert!(matches!(
            session.begin_gesture("second"),
            Err(SessionWorkspaceDenial::AuthenticationExpired)
        ));
        let (gesture, denial) = gesture.adopt().expect_err("expired proof refuses adoption");
        assert!(matches!(
            denial,
            WorkspaceGestureAdoptDenial::AuthenticationExpired
        ));
        assert_eq!(home.active_branch(), main);
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        drop(session);
        retire(home);
    });
}

#[test]
fn modal_creation_requires_the_branch_and_fork_abilities() {
    use super::super::authorization::governs_scope;
    use worth_query_host::facade::forks::ForkAuthorization;

    let clock = worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system();
    let no_create = Home::open_memory(
        config(&clock).with_branch_authorization(BranchAuthorization::reading(governs())),
    )
    .unwrap();
    let no_fork = Home::open_memory(
        config(&clock).with_fork_authorization(ForkAuthorization::forking(governs_scope(2))),
    )
    .unwrap();
    for home in [&no_create, &no_fork] {
        let operator = borrowed(home, &clock);
        assert!(matches!(
            operator.undo().begin_group("edit"),
            Err(UndoDenial::Unauthorized)
        ));
        let session = operator.into_owned();
        assert!(matches!(
            session.undo().begin_group("edit"),
            Err(UndoDenial::Unauthorized)
        ));
        let result = session.begin_gesture("edit");
        if std::ptr::eq(home, &no_create) {
            assert!(matches!(
                result,
                Err(SessionWorkspaceDenial::Branch(
                    BranchDenial::AbilityNotDeclared(BranchAbility::CreateBranch),
                ))
            ));
        } else {
            assert!(matches!(result, Err(SessionWorkspaceDenial::Fork(_))));
        }
        assert!(session.workspace().unsettled_gestures().unwrap().is_empty());
    }
}

#[test]
fn gesture_creation_does_not_substitute_for_merge_authority() {
    with_media("modal-merge-authority", |directory| {
        let clock = worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system();
        let setup = config(&clock).with_branch_authorization(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .deleting(governs()),
        );
        let home: DaymarkHome = match directory {
            Some(path) => Home::open_directory(path, setup),
            None => Home::open_memory(setup),
        }
        .unwrap();
        let session = borrowed(&home, &clock).into_owned();
        let original = home.active_branch();
        let edit = session.begin_gesture("edit").unwrap();
        edit.run(set(1, "DONE")).unwrap();
        let (edit, denial) = edit.adopt().expect_err("merge ability is absent");
        assert!(
            matches!(
                denial,
                WorkspaceGestureAdoptDenial::Adoption(WorthQueryPreviewAdoptDenial::Authorization(
                    SessionWorkspaceDenial::Branch(BranchDenial::AbilityNotDeclared(
                        BranchAbility::Merge
                    ))
                ))
            ),
            "{denial:?}"
        );
        assert_eq!(home.active_branch(), original);
        edit.cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        drop(session);
        retire(home);
    });
}

#[test]
fn protection_installed_during_a_gesture_refuses_adoption() {
    with_media("modal-protected-parent", |directory| {
        let clock = worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system();
        let home = open(directory, &clock);
        let operator = borrowed(&home, &clock);
        let main = operator.branch();
        let session = operator.clone().into_owned();
        let gesture = session.begin_gesture("edit").unwrap();
        gesture.run(set(1, "DONE")).unwrap();

        operator
            .branches()
            .set_protection(main, BranchProtection::protected().share_workspace())
            .unwrap();
        assert!(matches!(
            session.begin_gesture("second"),
            Err(SessionWorkspaceDenial::SharedBranch)
        ));
        let (gesture, denial) = gesture.adopt().expect_err("shared parent is protected");
        assert!(
            matches!(
                denial,
                WorkspaceGestureAdoptDenial::Adoption(WorthQueryPreviewAdoptDenial::Authorization(
                    SessionWorkspaceDenial::SharedBranch
                ))
            ),
            "{denial:?}"
        );
        assert_eq!(home.active_branch(), main);
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        drop((operator, session));
        retire(home);
    });
}

#[test]
fn seeded_modal_authorization_matches_the_settled_branch() {
    use crate::auth_trace::{seeds, Row};
    let time = WorthQueryAdmissionTimeController::new().unwrap();
    time.hold();
    let clock = time.clock();
    let mut active = None;
    seeds("gesture", |seed, choice| {
        if seed % 32 == 0 {
            if let Some(home) = active.take() {
                retire(home);
            }
            active = Some(open(None, &clock));
        }
        let home = active.as_ref().unwrap();
        let operator = borrowed(home, &clock);
        let principal = operator.current_principal();
        let holder = home.session(&principal).into_owned();
        let before = home.active_branch();
        let gesture = holder.begin_gesture("seeded").unwrap();
        let mut rows = vec![Row {
            took: "Begin",
            accepted: true,
            gesture: true,
            ..Row::default()
        }];
        if choice == 1 {
            time.advance(Duration::from_secs(601)).unwrap();
            rows.push(Row {
                took: "Expire",
                ..Row::default()
            });
        }
        if choice == 2 {
            operator
                .branches()
                .set_protection(before, BranchProtection::protected().share_workspace())
                .unwrap();
            rows.push(Row {
                took: "Configure",
                branch: true,
                fork: true,
                personal: false,
                ..Row::default()
            });
        }
        let adopted = gesture.adopt();
        let accepted = adopted.is_ok();
        assert_eq!(accepted, matches!(choice, 0 | 3));
        assert_eq!(home.active_branch() != before, accepted);
        let inspector = borrowed(home, &clock);
        let gesture = !inspector
            .workspace()
            .unsettled_gestures()
            .unwrap()
            .is_empty();
        rows.push(Row {
            took: "Adopt",
            accepted,
            gesture,
            ..Row::default()
        });
        if let Err((gesture, _)) = adopted {
            gesture
                .cancel()
                .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        }
        if choice == 2 {
            operator
                .branches()
                .set_protection(before, BranchProtection::protected())
                .unwrap();
        }
        rows
    });
    retire(active.unwrap());
}
