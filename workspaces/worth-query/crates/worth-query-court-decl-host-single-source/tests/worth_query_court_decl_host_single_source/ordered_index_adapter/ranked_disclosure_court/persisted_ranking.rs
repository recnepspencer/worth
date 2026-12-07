//! First ranked read through real Directory media, with and without cache damage.
use super::*;

mod chunked_postings;
mod directory_damage;
pub(in crate::ordered_index_adapter) mod provider;
use crate::ordered_index_adapter::{seed_workspace, Configuration};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};
use worth_query_host::facade::{
    application_installation::ApplicationBuildIdentity, WorthQueryHomeConfig,
};

const SEED: &[(u64, &str, i64, i64)] = &[
    (1, "term", 10, 20),
    (2, "term term term", 10, 20),
    (3, "long unrelated filler", 10, 20),
];

#[test]
fn directory_ranked_reopen_uses_postings_and_rebuilds_if_a_posting_body_is_damaged() {
    let corpus = SEED
        .iter()
        .map(|&(key, title, _, _)| (key, title))
        .collect::<Vec<_>>();
    let expected = authorized_winner(&corpus);
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    for damage in [false, true] {
        let location = std::env::temp_dir().join(format!(
            "worth-ranked-pages-{}-{damage}",
            std::process::id()
        ));
        std::fs::create_dir(&location).unwrap();
        let directory = RankedSourceDirectory(location);
        let emissions = Arc::new(AtomicUsize::new(0));
        let damage_flag = Arc::new(AtomicBool::new(false));
        let home = open(&directory.0, true, &emissions, &damage_flag);
        {
            let scope = request_scope();
            let session = home.session(authenticate_operator(
                home.runtime().installed_schema(),
                &scope,
            ));
            let request = session.request(&scope);
            rebuild_ranking(&request);
            assert_eq!(winners(&request, "term"), expected);
        }
        assert!(emissions.swap(0, Ordering::Relaxed) >= SEED.len());
        damage_flag.store(damage, Ordering::Relaxed);
        home.checkpoint(&execution).unwrap();
        assert!(!damage_flag.load(Ordering::Relaxed));
        // Closing may checkpoint again. Keep the fixture's damage at the same posting byte.
        damage_flag.store(damage, Ordering::Relaxed);
        home.close(&execution).unwrap().reclaim();
        damage_flag.store(false, Ordering::Relaxed);
        let clock = worth_execution::MonotonicClock::system();
        let reopen_started = clock.now();
        let reopened = open(&directory.0, false, &emissions, &damage_flag);
        let reopen_time = clock.now().duration_since(reopen_started);
        assert_eq!(emissions.load(Ordering::Relaxed), 0);
        let read_started = clock.now();
        let before = reopened.storage().relational_cold_reads().unwrap();
        {
            let scope = request_scope();
            let session = reopened.session(authenticate_operator(
                reopened.runtime().installed_schema(),
                &scope,
            ));
            assert_eq!(winners(&session.request(&scope), "term"), expected);
        }
        assert_eq!(
            emissions.load(Ordering::Relaxed),
            if damage { SEED.len() } else { 0 },
        );
        let after = reopened.storage().relational_cold_reads().unwrap();
        let member_reads = after.member_reads - before.member_reads;
        let region_reads = after.region_member_reads - before.region_member_reads;
        if !damage {
            assert_eq!(member_reads, 2, "native index catalog and managed postings");
            assert_eq!(region_reads, 0);
        }
        eprintln!(
            "{} documents, damage {damage}, Directory open {:?}, first rank {:?}, physical members {}, region pages {}",
            SEED.len(), reopen_time, clock.now().duration_since(read_started),
            member_reads,
            region_reads,
        );
        reopened.close(&execution).unwrap().reclaim();
    }
}

#[test]
fn directory_checkpoint_preserves_unopened_postings_for_an_exact_read() {
    let location = std::env::temp_dir().join(format!("worth-cold-postings-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let emissions = Arc::new(AtomicUsize::new(0));
    let damage = Arc::new(AtomicBool::new(false));
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    let home = open(&directory.0, true, &emissions, &damage);
    {
        let scope = request_scope();
        let session = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        rebuild_ranking(&session.request(&scope));
    }
    home.checkpoint(&execution).unwrap();
    home.close(&execution).unwrap().reclaim();

    emissions.store(0, Ordering::Relaxed);
    let cold = open(&directory.0, false, &emissions, &damage);
    cold.checkpoint(&execution).unwrap();
    cold.close(&execution).unwrap().reclaim();
    assert_eq!(emissions.load(Ordering::Relaxed), 0);

    let reopened = open(&directory.0, false, &emissions, &damage);
    let before = reopened.storage().relational_cold_reads().unwrap();
    {
        let scope = request_scope();
        let session = reopened.session(authenticate_operator(
            reopened.runtime().installed_schema(),
            &scope,
        ));
        assert_eq!(winners(&session.request(&scope), "posting:term"), [1, 2]);
    }
    let after = reopened.storage().relational_cold_reads().unwrap();
    assert_eq!(emissions.load(Ordering::Relaxed), 0);
    assert_eq!(after.member_reads - before.member_reads, 2);
    assert_eq!(after.region_member_reads - before.region_member_reads, 0);
    reopened.close(&execution).unwrap().reclaim();
}

#[test]
fn directory_reopens_an_empty_ranked_source_from_its_checkpoint() {
    let location = std::env::temp_dir().join(format!("worth-empty-ranking-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let emissions = Arc::new(AtomicUsize::new(0));
    let damage = Arc::new(AtomicBool::new(false));
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    let home = open(&directory.0, true, &emissions, &damage);
    {
        let scope = request_scope();
        let session = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        let request = session.request(&scope);
        rebuild_ranking(&request);
        for &(key, _, _, _) in SEED {
            session
                .run_with_key(
                    SetTaskVisibility {
                        workspace: "main".into(),
                        key,
                        disclosed: false,
                    },
                    &(100 + key),
                )
                .unwrap();
        }
        assert!(winners(&request, "term").is_empty());
    }
    home.checkpoint(&execution).unwrap();
    home.close(&execution).unwrap().reclaim();

    emissions.store(0, Ordering::Relaxed);
    let reopened = open(&directory.0, false, &emissions, &damage);
    let before = reopened.storage().relational_cold_reads().unwrap();
    {
        let scope = request_scope();
        let session = reopened.session(authenticate_operator(
            reopened.runtime().installed_schema(),
            &scope,
        ));
        assert!(winners(&session.request(&scope), "term").is_empty());
    }
    let after = reopened.storage().relational_cold_reads().unwrap();
    assert_eq!(emissions.load(Ordering::Relaxed), 0);
    assert_eq!(after.region_member_reads - before.region_member_reads, 0);
    reopened.close(&execution).unwrap().reclaim();
}

fn open(
    path: &Path,
    initialize: bool,
    emissions: &Arc<AtomicUsize>,
    damage: &Arc<AtomicBool>,
) -> Home {
    let config = WorthQueryHomeConfig::new(
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        (Configuration {
            ranked_emissions: Some(Arc::clone(emissions)),
            ranked_checkpoint_damage: Some(Arc::clone(damage)),
            ..Configuration::default()
        },),
    )
    .with_initial_state(move |_, graph, installed| {
        assert!(initialize);
        seed_workspace(graph, installed, SEED)
    });
    Home::open_directory(path, config).unwrap()
}
