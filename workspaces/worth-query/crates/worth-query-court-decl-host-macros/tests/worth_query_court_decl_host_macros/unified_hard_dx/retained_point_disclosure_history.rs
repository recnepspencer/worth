//! Live edits to a grant's S8 view and deny policy while the original truth stays pinned.
use std::time::Duration;

use serde_json::{json, Value};
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_entry::WorthQueryApplicationReadObservation,
    application_installation::ApplicationBuildIdentity, primary_graph::*,
    product::WorthQueryApplicationProductBranchCloseDenial, WorthQueryApplicationHome,
    WorthQueryHomeConfig, WorthQueryHostSession,
};

use super::retained_basis_cursor_disclosure_query::{HiddenOrderProgram, HiddenOrderRuntime};
use super::retained_basis_cursor_disclosure_schema::*;
use super::retained_point_disclosure::{DisableVaultReader, EditGrant, VaultPointRow};
use super::retained_vault_seed::seed_vault;

#[path = "retained_point_read_comparison.rs"]
mod comparison;
use comparison::{compared, Refusal};

type Home = WorthQueryApplicationHome<HiddenSchema, HiddenOrderProgram>;
type Runtime = WorthQueryPrimaryGraphApplicationRuntime<HiddenSchema>;
type Session<'home> = WorthQueryHostSession<'home, HiddenSchema, HiddenOrderProgram>;
type Pin = WorthQueryApplicationReadObservation;

#[test]
fn seeded_point_reads_apply_live_disclosure_and_policy_to_original_truth() {
    let seeds = std::env::var("WORTH_DST_SEEDS")
        .map(|value| value.parse::<u64>().expect("numeric seed count"))
        .unwrap_or(256);
    for seed in 0..seeds {
        exercise(seed);
    }
}

fn exercise(seed: u64) {
    let home = Home::open_memory(
        WorthQueryHomeConfig::new(
            ApplicationBuildIdentity::parse("6b6b6b6b-6b6b-4b6b-8b6b-6b6b6b6b6b6b").unwrap(),
            (HiddenOrderRuntime::new(),),
        )
        .with_initial_state(|_, graph, installed| {
            seed_vault(
                graph,
                installed,
                identity("reader"),
                identity("admin"),
                2,
                1,
            )
        }),
    )
    .expect("open vault");
    let graph = home.primary_graph();
    let name = format!("point-history-{seed}");
    let fork = || {
        graph
            .with_host_advancement(|phase| {
                graph
                    .branches()
                    .fork(graph.current_world())
                    .with_reusable_name(name.clone())
                    .components(|components| {
                        components.fork_relational().reuse_exact_signal_basis()
                    })
                    .create(&phase)
            })
            .unwrap()
            .unwrap()
    };
    let branch = fork();
    let owner = home.session(principal(&home, "admin")).on_branch(branch);
    let reader = home.session(principal(&home, "reader")).on_branch(branch);
    let scope = reader.fresh_scope();
    let pin = graph
        .with_host_advancement(|phase| reader.request(&scope).retain_read(&phase))
        .unwrap()
        .unwrap();
    let mut events = vec![step("Init", 1, 1), step("Pin", 1, 1)];
    check(graph, &reader, Some(&pin), 2, true, 1, &mut events);
    let check_views = |disclosure, visible, head, events: &mut Vec<Value>| {
        for pinned in [seed % 2 == 0, seed % 2 != 0] {
            check(
                graph,
                &reader,
                pinned.then_some(&pin),
                disclosure,
                visible,
                head,
                events,
            );
        }
    };

    let edit = |disclosure, active| {
        owner
            .run(EditGrant {
                grant: "g-v1".into(),
                disclosure,
                active,
            })
            .unwrap();
    };
    let before = owner.undo().cursor().unwrap().head;
    assert_eq!(before.selected_commit(), pin.selected_commit());
    edit(1, 1);
    let after = owner.undo().cursor().unwrap().head;
    assert_ne!(after.selected_commit(), pin.selected_commit());
    let mut restricted = step("CommitDisclosure", 1, 2);
    restricted["argument"] = json!(2);
    events.push(restricted);
    assert_eq!(
        compared(graph, &reader, Some(&pin), 2),
        Err(Refusal::Authority(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::CapabilityAuthorizationMissing,
            )
        ))
    );
    for _ in 0..1 + ((seed ^ (seed >> 2)) % 3) {
        check_views(1, false, 2, &mut events);
        let undone = owner
            .undo()
            .undo(owner.undo().cursor().unwrap().head)
            .unwrap();
        assert_eq!(
            undone.current_head.selected_commit(),
            before.selected_commit()
        );
        events.push(step("Undo", 1, 1));
        check_views(2, true, 1, &mut events);
        let redone = owner.undo().redo(undone.current_head).unwrap();
        assert_eq!(
            redone.current_head.selected_commit(),
            after.selected_commit()
        );
        events.push(step("Redo", 1, 2));
    }
    check_views(1, false, 2, &mut events);

    edit(3, 1);
    events.push(step("RevokePolicy", 1, 2));
    for pinned in [false, true] {
        expect_refused(
            graph,
            &reader,
            pinned.then_some(&pin),
            3,
            "Policy",
            Refusal::Authority(WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::ExplicitDenyRuleMatched,
            )),
            &mut events,
        );
    }

    edit(1, 0);
    events.push(step("RevokeGrant", 1, 2));
    for pinned in [false, true] {
        expect_refused(
            graph,
            &reader,
            pinned.then_some(&pin),
            1,
            "CapabilityAdmission",
            Refusal::Authority(WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::CapabilityAuthorizationMissing,
            )),
            &mut events,
        );
    }

    owner
        .run(DisableVaultReader {
            reader: identity("reader"),
        })
        .unwrap();
    events.push(step("RevokePrincipal", 1, 2));
    for pinned in [false, true] {
        expect_refused(
            graph,
            &reader,
            pinned.then_some(&pin),
            1,
            "PrincipalResolution",
            Refusal::Principal,
            &mut events,
        );
    }

    let retired = graph
        .with_host_advancement(|phase| graph.on_branch(branch).close(&phase))
        .unwrap();
    let Err(WorthQueryApplicationProductBranchCloseDenial::OwnerCleanupPending(pending)) = retired
    else {
        panic!("the exact pin must retain the retired branch: {retired:?}")
    };
    events.push(step("Delete", 1, 2));
    let recreated = fork();
    events.push(step("Recreate", 2, 1));
    let replacement = home
        .session(principal(&home, "reader"))
        .on_branch(recreated);
    let replacement_scope = replacement.fresh_scope();
    let new_pin = graph
        .with_host_advancement(|phase| replacement.request(&replacement_scope).retain_read(&phase))
        .unwrap()
        .unwrap();
    assert_eq!(new_pin.branch_identity(), pin.branch_identity());
    assert_ne!(new_pin.branch_incarnation(), pin.branch_incarnation());
    assert_eq!(
        compared(graph, &replacement, Some(&pin), 2),
        Err(Refusal::RetiredPin)
    );
    let mut event = step("PinnedRead", 2, 1);
    event["denial"] = json!("ForeignBasis");
    events.push(event);
    let (rows, version) = compared(graph, &replacement, None, 2).unwrap();
    assert_eq!(version, new_pin.relational_snapshot_version().as_u64());
    assert_eq!(
        rows,
        [VaultPointRow(WorthQueryApplicationDisclosed::Disclosed(
            "CLASSIFIED-OMEGA-RANK-60".into()
        ))]
    );
    let mut event = step("LiveRead", 2, 1);
    event["selected"] = json!(1);
    event["value"] = json!(7);
    event["secret"] = json!(1);
    events.push(event);
    drop((pin, new_pin));
    graph
        .with_host_advancement(|phase| pending.into_cleanup().retry_in_advancement(&phase))
        .unwrap()
        .unwrap();
    graph
        .with_host_advancement(|phase| graph.on_branch(recreated).close(&phase))
        .unwrap()
        .unwrap();
    write_trace(seed, events);
}

fn expect_refused(
    graph: &Runtime,
    reader: &Session<'_>,
    pin: Option<&Pin>,
    disclosure: u64,
    denial: &str,
    expected: Refusal,
    events: &mut Vec<Value>,
) {
    assert_eq!(compared(graph, reader, pin, disclosure), Err(expected));
    let mut event = step(read_action(pin.is_some()), 1, 2);
    event["denial"] = json!(denial);
    events.push(event);
}

fn identity(name: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(HiddenIssuer, name).unwrap()
}

fn principal(home: &Home, name: &str) -> WorthQueryAuthenticatedExternalPrincipal<HiddenSchema> {
    let clock = WorthQueryAdmissionClock::system();
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(name),
        HiddenAudience,
        HiddenMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock)
    .unwrap()
    .authenticate_local(&scope)
    .unwrap()
}

fn check(
    graph: &Runtime,
    reader: &Session<'_>,
    pin: Option<&Pin>,
    disclosure: u64,
    visible: bool,
    head: u64,
    events: &mut Vec<Value>,
) {
    let (rows, version) =
        compared(graph, reader, pin, disclosure).expect("grant admits the selected view");
    if let Some(pin) = pin {
        assert_eq!(version, pin.relational_snapshot_version().as_u64());
    }
    let [VaultPointRow(value)] = rows.as_slice() else {
        panic!("the selected vault has one item")
    };
    match value {
        WorthQueryApplicationDisclosed::Disclosed(secret) => {
            assert!(visible);
            assert_eq!(secret, "CLASSIFIED-OMEGA-RANK-60");
        }
        WorthQueryApplicationDisclosed::Omitted(_) => assert!(!visible),
    }
    let mut event = step(read_action(pin.is_some()), 1, head);
    event["selected"] = json!(if pin.is_some() { 1 } else { head });
    event["value"] = json!(7);
    event["secret"] = json!(u8::from(visible));
    events.push(event);
}

fn read_action(pinned: bool) -> &'static str {
    if pinned {
        "PinnedRead"
    } else {
        "LiveRead"
    }
}

fn step(took: &str, incarnation: u64, head: u64) -> Value {
    json!({
        "took": took, "argument": 0, "lifecycleIncarnation": incarnation,
        "head": head, "denial": "", "selected": 0, "value": 0, "secret": -1,
    })
}

fn write_trace(seed: u64, states: Vec<Value>) {
    if let Some(directory) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let trace = json!({
            "#meta": {"format": "ITF"},
            "vars": ["took", "argument", "lifecycleIncarnation", "head", "denial", "selected", "value", "secret"],
            "states": states,
        });
        std::fs::write(
            directory.join(format!("disclosed-point-read-{seed}.itf.json")),
            trace.to_string(),
        )
        .expect("write seeded trace");
    }
}
