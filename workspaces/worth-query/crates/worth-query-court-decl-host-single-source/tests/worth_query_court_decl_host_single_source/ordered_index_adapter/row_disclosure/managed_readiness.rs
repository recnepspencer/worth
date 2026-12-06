//! Maintained Source authorization and readiness through the public query entry.
use super::*;
use crate::ordered_index_adapter::ranked_titles::RankedSourceInput;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestQueryDenial;

const HIDDEN_ROWS: &[(u64, &str, i64, i64)] = &[
    (
        20,
        "filler filler filler filler filler filler filler filler",
        10,
        20,
    ),
    (21, "short unrelated title", 10, 20),
];

#[test]
fn row_ability_admits_parent_while_direct_source_read_remains_refused() {
    let home = Home::open_memory(audience_config(false, &[], Configuration::default())).unwrap();
    warm_index(&home);
    let scope = request_scope();
    let installed = home.runtime().installed_schema();
    let reader = home.session(authenticate_ungranted_reviewer(installed, &scope));
    let source = || RankedSourceInput {
        workspace: "main".into(),
    };
    assert_source_read_denied(reader.query(source()).unwrap_err());
    let operator = home.session(authenticate_operator(installed, &scope));
    assert_eq!(keys(&operator.query(source()).unwrap()), [1, 8, 9]);
    assert_eq!(
        keys(&reader.query(SearchDisclosedTasks::term()).unwrap()),
        [1]
    );
}

#[test]
fn row_disclosed_parent_can_attach_a_ready_native_index() {
    let emissions = Arc::new(AtomicUsize::new(0));
    let configuration = Configuration {
        ranked_emissions: Some(Arc::clone(&emissions)),
        ..Configuration::default()
    };
    let home = Home::open_memory(audience_config(true, &[], configuration)).unwrap();
    warm_index(&home);
    let scope = request_scope();
    let reader = home.session(authenticate_reviewer(
        home.runtime().installed_schema(),
        &scope,
    ));
    let index = reader
        .request(&scope)
        .query(SearchDisclosedTasks::term())
        .ensure_index_ready::<RankedTitles>()
        .unwrap();
    assert_eq!(index.lifecycle(), WorthQueryManagedIndexLifecycle::Ready);
    let before = emissions.load(Ordering::Relaxed);
    assert!(before > 0, "the installed provider emitted Source postings");
    assert_eq!(
        keys(&reader.query(SearchDisclosedTasks::term()).unwrap()),
        [8]
    );
    assert_eq!(
        emissions.load(Ordering::Relaxed),
        before,
        "a ready Source reuses its postings"
    );
    let request = reader.request(&scope);
    for denial in [
        request
            .query(SearchDisclosedTasks::term())
            .rebuild_index(&index)
            .unwrap_err(),
        request
            .query(SearchDisclosedTasks::term())
            .evict_index(&index)
            .unwrap_err(),
    ] {
        assert!(matches!(denial,
            WorthQueryApplicationRequestQueryDenial::ManagedIndex(cause)
            if matches!(cause.cause(), WorthQueryManagedIndexDenialCause::Refused(WorthQueryManagedIndexRefusal::UnsupportedMode))
        ));
    }
    assert_eq!(index.lifecycle(), WorthQueryManagedIndexLifecycle::Ready);
}

#[test]
fn memory_home_ranks_only_disclosed_rows_with_maintained_readiness() {
    let base = Home::open_memory(audience_config(false, &[], Configuration::default())).unwrap();
    let hidden = Home::open_memory(audience_config(
        false,
        HIDDEN_ROWS,
        Configuration::default(),
    ))
    .unwrap();
    assert_paired_reads(&base, &hidden);
}

#[test]
fn directory_home_ranks_only_disclosed_rows_with_maintained_readiness() {
    let open = |label, rows| {
        let location = std::env::temp_dir().join(format!(
            "worth-ready-row-audience-{}-{label}",
            std::process::id()
        ));
        std::fs::create_dir(&location).unwrap();
        let directory = super::super::ranked_disclosure_court::RankedSourceDirectory(location);
        let config = audience_config(false, rows, Configuration::default());
        let home = Home::open_directory(&directory.0, config).unwrap();
        (directory, home)
    };
    let (_base_root, base) = open("base", &[]);
    let (_hidden_root, hidden) = open("hidden", HIDDEN_ROWS);
    assert_paired_reads(&base, &hidden);
    let lease = super::super::home_lease();
    for home in [base, hidden] {
        home.close(&worth_execution::ExecutionRequest::leased(&lease))
            .unwrap()
            .reclaim();
    }
}

fn assert_paired_reads(base: &Home, hidden: &Home) {
    let scope = request_scope();
    let probe = || SearchDisclosedTasks::top_three("filler");
    let reader = |home: &Home| authenticate_reviewer(home.runtime().installed_schema(), &scope);
    let base_reader = base.session(reader(base));
    let hidden_reader = hidden.session(reader(hidden));
    for reader in [&base_reader, &hidden_reader] {
        let handle = reader
            .request(&scope)
            .query(probe())
            .ensure_index_ready::<RankedTitles>()
            .unwrap();
        assert_eq!(handle.lifecycle(), WorthQueryManagedIndexLifecycle::Ready);
        assert_source_read_denied(
            reader
                .query(RankedSourceInput {
                    workspace: "main".into(),
                })
                .unwrap_err(),
        );
    }
    let base_pin = base_reader.pin_snapshot().unwrap();
    let hidden_pin = hidden_reader.pin_snapshot().unwrap();
    let answer = base_reader.query_result(probe()).unwrap();
    assert_eq!(keys(answer.rows()), [9, 8]);
    for observed in [
        hidden_reader.query_result(probe()).unwrap(),
        base_pin.query_result(probe()).unwrap(),
        hidden_pin.query_result(probe()).unwrap(),
    ] {
        assert_eq!(observed.rows(), answer.rows());
        assert_eq!(observed.receipt(), answer.receipt());
        assert!(observed.observed_sources().is_empty());
        assert!(observed.result_set_observation().is_none());
    }

    for home in [base, hidden] {
        let operator = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        operator
            .run_with_key(
                SetTaskVisibility {
                    workspace: "audience-a".into(),
                    key: 9,
                    disclosed: false,
                },
                &201,
            )
            .unwrap();
    }
    let answer = base_reader.query_result(probe()).unwrap();
    assert_eq!(keys(answer.rows()), [8]);
    for observed in [
        hidden_reader.query_result(probe()).unwrap(),
        base_pin.query_result(probe()).unwrap(),
        hidden_pin.query_result(probe()).unwrap(),
    ] {
        assert_eq!(observed.rows(), answer.rows());
        assert_eq!(observed.receipt(), answer.receipt());
    }
}

fn assert_source_read_denied(denial: WorthQueryApplicationRequestQueryDenial) {
    let WorthQueryApplicationRequestQueryDenial::Admission(cause) = denial else {
        panic!("expected direct Source READ admission denial, got {denial:?}");
    };
    assert_eq!(
        cause.kind(),
        WorthQueryApplicationQueryAdmissionDenialKind::Authorization(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                WorthQueryOperationAuthorizationRefusalKind::PermissionDenied,
            ),
        ),
    );
}

fn warm_index(home: &Home) {
    let scope = request_scope();
    let operator = home.session(authenticate_operator(
        home.runtime().installed_schema(),
        &scope,
    ));
    let index = operator
        .request(&scope)
        .query(FindRankedTitles {
            workspace: "main".into(),
            term: "term".into(),
        })
        .ensure_index_ready::<RankedTitles>()
        .unwrap();
    assert_eq!(index.lifecycle(), WorthQueryManagedIndexLifecycle::Ready);
}
