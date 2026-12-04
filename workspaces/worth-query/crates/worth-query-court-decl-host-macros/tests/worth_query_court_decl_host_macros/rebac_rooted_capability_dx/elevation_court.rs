//! Live runtime court for context-rooted governed emergency elevation:
//! request, self-approval refusal, conflicted-approver refusal, independent
//! approval, and descendant-pinned active use.
use std::convert::Infallible;
use std::sync::Arc;

use worth_query_host::facade::{
    admission::authenticated_principal::*, application_entry::*, primary_graph::*,
    runtime::time::ControlledTime,
};

use super::inputs::*;
use super::program::{open_memory, principal, RootedHome};
use super::schema::*;

fn scope(clock: &WorthQueryAdmissionClock) -> WorthQueryRequestScope {
    WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    )
}

fn admit_emerg(
    home: &RootedHome,
    clock: &WorthQueryAdmissionClock,
    who: &str,
    approved: Option<&WorthQueryApprovedElevation>,
    doc: &str,
    folder: &str,
    elev_id: Option<&str>,
) -> bool {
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
            .capability(EmergDocCapability::reference(), EmergDocOp::reference())
            .unwrap();
        let input = DocInput {
            doc: doc.to_owned(),
            folder: folder.to_owned(),
            elevation: elev_id.map(str::to_owned),
        };
        match approved {
            Some(approved) => selected
                .admit_approved_elevation_access(&phase, approved, &resolved, &cap, input, &sc)
                .is_ok(),
            None => selected
                .admit_capability_access(&phase, &resolved, &cap, input, &sc)
                .is_ok(),
        }
    })
    .unwrap()
}

fn read_elev_facts(
    reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<
        '_,
        '_,
        RootedSchema,
        ApproveElevOp,
    >,
) {
    let e = reader
        .resolve_entity(ElevationRow::COL.elevation_id, "E1".to_owned())
        .unwrap();
    let r = reader
        .resolve_entity(ReviewRow::COL.review_id, "R1".to_owned())
        .unwrap();
    reader
        .require_decision_field(&e, ElevationRow::COL.elevation_id)
        .unwrap();
    reader
        .require_decision_field(&e, ElevationRow::COL.reason)
        .unwrap();
    reader
        .require_decision_field(&e, ElevationRow::COL.elev_status)
        .unwrap();
    reader
        .require_decision_field(&e, ElevationRow::COL.not_before)
        .unwrap();
    reader
        .require_decision_field(&e, ElevationRow::COL.not_after)
        .unwrap();
    reader
        .require_decision_field(&r, ReviewRow::COL.review_id)
        .unwrap();
    reader
        .require_decision_field(&r, ReviewRow::COL.review_kind)
        .unwrap();
    reader
        .require_decision_field(&r, ReviewRow::COL.review_status)
        .unwrap();
    reader
        .decision_relations_to(ElevationRequester::reference(), &e)
        .unwrap();
    reader
        .decision_relations_to(ElevationApprover::reference(), &e)
        .unwrap();
    reader
        .decision_relations_from(ElevationGrant::reference(), &e)
        .unwrap();
    reader
        .decision_relations_from(ElevationDoc::reference(), &e)
        .unwrap();
    reader
        .decision_relations_from(ElevationReview::reference(), &e)
        .unwrap();
    reader
        .decision_relations_from(ReviewDoc::reference(), &r)
        .unwrap();
    reader
        .decision_relations_to(Reviewer::reference(), &r)
        .unwrap();
}

#[test]
fn rooted_emergency_elevation_request_approval_conflict_and_descendant_pinning() {
    let time = Arc::new(ControlledTime::at_unix_secs(100));
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(time);
    let program = home.runtime();
    let projection = home.retain_invariant_projection_authority();
    let sc = scope(&clock);

    // Without an approved elevation, alice cannot admit EmergDocCapability on D1.
    assert!(!admit_emerg(&home, &clock, "alice", None, "D1", "F1", None));

    // Alice requests elevation on descendant D1 under root Folder F1.
    let alice = principal(&home, &clock, "alice");
    let req_out = program
        .request(&alice, &sc)
        .execute_elevation_request_in_program(
            program,
            UserBinding::reference(),
            ReqElevCapability::reference(),
            ReqElevOp::reference(),
            ReqElevInput {
                doc: "D1".into(),
                folder: "F1".into(),
                grant: "G_EMERG".into(),
                elevation_key: "elev-key-1".into(),
                elevation_id: "E1".into(),
                review_key: "rev-key-1".into(),
                review_id: "R1".into(),
                reason: "incident-614".into(),
                duration_secs: 60,
            },
            &10_u64,
            Default::default(),
            &projection,
            |reader, doc| {
                reader
                    .require_decision_field(doc, DocumentRow::COL.doc_id)
                    .unwrap();
                Ok::<_, Infallible>(())
            },
        )
        .expect("rooted elevation request must commit");
    let WorthQueryElevationRequestOutcome::Requested(requested) = req_out else {
        panic!("expected Requested outcome, got {req_out:?}");
    };

    let approve_in = ApproveElevInput {
        doc: "D1".into(),
        folder: "F1".into(),
        elevation_id: "E1".into(),
    };

    // Self-approval by alice MUST be refused (rooted distinct_actor path).
    let (_, requested) = program
        .request(&alice, &sc)
        .execute_elevation_approval_in_program(
            program,
            UserBinding::reference(),
            ApproveElevCapability::reference(),
            ApproveElevOp::reference(),
            requested,
            approve_in.clone(),
            &11_u64,
            Default::default(),
            &projection,
            |reader, _| {
                read_elev_facts(reader);
                Ok::<_, Infallible>(())
            },
        )
        .expect_err("self-approval must be refused")
        .into_parts();
    let requested = requested.expect("refused self-approval retains requested elevation");

    // Approval by conflicted principal (ConflictDoc -> D1) MUST be refused.
    let conflicted = principal(&home, &clock, "conflicted");
    let (_, requested) = program
        .request(&conflicted, &sc)
        .execute_elevation_approval_in_program(
            program,
            UserBinding::reference(),
            ApproveElevCapability::reference(),
            ApproveElevOp::reference(),
            requested,
            approve_in.clone(),
            &12_u64,
            Default::default(),
            &projection,
            |reader, _| {
                read_elev_facts(reader);
                Ok::<_, Infallible>(())
            },
        )
        .expect_err("conflicted approver must be refused")
        .into_parts();
    let requested = requested.expect("refused conflicted approval retains requested elevation");

    // Approval by independent approver succeeds!
    let approver = principal(&home, &clock, "approver");
    let app_out = program
        .request(&approver, &sc)
        .execute_elevation_approval_in_program(
            program,
            UserBinding::reference(),
            ApproveElevCapability::reference(),
            ApproveElevOp::reference(),
            requested,
            approve_in,
            &13_u64,
            Default::default(),
            &projection,
            |reader, _| {
                read_elev_facts(reader);
                Ok::<_, Infallible>(())
            },
        )
        .unwrap_or_else(|f| panic!("independent rooted approval failed: {:?}", f.into_parts().0));
    let WorthQueryElevationApprovalOutcome::Approved(approved) = app_out else {
        panic!("expected Approved outcome, got {app_out:?}");
    };

    // Alice can now exercise EmergDocCapability on descendant D1 under root F1!
    assert!(admit_emerg(
        &home,
        &clock,
        "alice",
        Some(&approved),
        "D1",
        "F1",
        Some("E1")
    ));
    // ElevationDoc pins E1 to descendant D1: sibling D2 in the same Folder F1 MUST be refused!
    assert!(!admit_emerg(
        &home,
        &clock,
        "alice",
        Some(&approved),
        "D2",
        "F1",
        Some("E1")
    ));
    // Mismatched root Folder F2 MUST be refused!
    assert!(!admit_emerg(
        &home,
        &clock,
        "alice",
        Some(&approved),
        "D1",
        "F2",
        Some("E1")
    ));
}
