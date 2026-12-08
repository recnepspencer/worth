//! A posting index larger than one checkpoint chunk is staged chunk by chunk,
//! cold-reopened from those chunks without a rebuild, answers grep and BM25
//! probes exactly, and keeps serving forked writes after the reopen.
use super::*;
use crate::ordered_index_adapter::{bind_operator, seed_workspace_tasks};
use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};

mod close_footprint;
mod default_allowance;
mod retained_roots;
mod scopes;

/// One workspace scope's documents (its Source admits 128 rows), each long
/// enough that their word and trigram postings span several chunks.
const DOCUMENTS: u64 = 120;
const WORDS_PER_DOCUMENT: usize = 400;
/// A trigram no generated word contains: only marker titles post it.
const MARKER: &str = "qzxmark";
const MARKER_PROBE: &str = "posting:tri:qzx";

/// One deterministic title per document. Words use letters without `q`, `x`
/// or `z`; every 17th title also ranks for `term`, each more often than the
/// last, so BM25 has no ties; every 40th carries the
/// marker word, so both oracles below know their answers independently.
pub(super) fn corpus(documents: u64, words: usize) -> Vec<(u64, String)> {
    const LETTERS: &[u8] = b"abcdefghijklmnoprstuvwy";
    let word = |seed: u64| {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..8)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                LETTERS[(state % LETTERS.len() as u64) as usize] as char
            })
            .collect::<String>()
    };
    (1..=documents)
        .map(|key| {
            let mut title = (0..words as u64)
                .map(|slot| word((key * 131 + slot * 7) % 600))
                .collect::<Vec<_>>();
            if key % 17 == 0 {
                title.extend(std::iter::repeat_n("term".to_owned(), (key / 17) as usize));
            }
            if key % 40 == 7 {
                title.push(MARKER.to_owned());
            }
            (key, title.join(" "))
        })
        .collect()
}

fn marker_keys(rows: &[(u64, String)]) -> Vec<u64> {
    rows.iter()
        .filter(|(_, title)| title.contains("qzx"))
        .map(|(key, _)| *key)
        .collect()
}

fn borrowed(rows: &[(u64, String)]) -> Vec<(u64, &str)> {
    rows.iter()
        .map(|(key, title)| (*key, title.as_str()))
        .collect()
}

/// Workspaces and their documents, seeded when a Home is first created.
pub(super) type Workspaces = Vec<(String, Vec<(u64, String)>)>;

pub(super) fn open_trigram_home(
    path: &Path,
    workspaces: Option<Workspaces>,
    emissions: &Arc<AtomicUsize>,
) -> Home {
    let config = WorthQueryHomeConfig::new(
        ApplicationBuildIdentity::parse("7b7b7b7b-7b7b-7b7b-7b7b-7b7b7b7b7b7b").unwrap(),
        (Configuration {
            ranked_emissions: Some(Arc::clone(emissions)),
            ranked_trigrams: true,
            ..Configuration::default()
        },),
    )
    // Seeding the whole corpus is one bootstrap transaction, which is not the
    // subject here; checkpoints run under each test's own lease.
    .with_execution_policy(ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(std::num::NonZeroUsize::MIN, None, None),
    ))
    .with_initial_state(move |_, graph, installed| {
        let workspaces = workspaces
            .as_ref()
            .expect("only a new Home seeds its corpus");
        bind_operator(graph, installed)?;
        for (workspace, rows) in workspaces {
            let seed = rows
                .iter()
                .map(|(key, title)| (*key, title.as_str(), 10, 20))
                .collect::<Vec<_>>();
            seed_workspace_tasks(graph, workspace, &seed)?;
        }
        Ok(())
    });
    Home::open_directory(path, config).unwrap()
}

#[test]
fn a_posting_index_larger_than_one_chunk_reopens_from_its_staged_chunks() {
    let rows = corpus(DOCUMENTS, WORDS_PER_DOCUMENT);
    let markers = marker_keys(&rows);
    let ranked = authorized_winner(&borrowed(&rows));
    assert!(markers.len() >= 2 && ranked.len() == 1);
    let location =
        std::env::temp_dir().join(format!("worth-chunked-postings-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    let emissions = Arc::new(AtomicUsize::new(0));

    let home = open_trigram_home(
        &directory.0,
        Some(vec![("main".into(), rows.clone())]),
        &emissions,
    );
    {
        let scope = request_scope();
        let session = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        let request = session.request(&scope);
        rebuild_ranking(&request);
        assert_eq!(winners(&request, "term"), ranked);
        assert_eq!(winners(&request, MARKER_PROBE), markers);
    }
    home.checkpoint(&execution).unwrap();
    home.close(&execution).unwrap().reclaim();

    emissions.store(0, Ordering::Relaxed);
    let reopened = open_trigram_home(&directory.0, None, &emissions);
    let before = reopened.storage().relational_cold_reads().unwrap();
    let scope = request_scope();
    let authenticate = || authenticate_operator(reopened.runtime().installed_schema(), &scope);
    let reader = reopened.session(authenticate());
    let main = reader.request(&scope);
    assert_eq!(winners(&main, "term"), ranked);
    assert_eq!(winners(&main, MARKER_PROBE), markers);
    let after = reopened.storage().relational_cold_reads().unwrap();
    // The native index catalog, then each of the postings artifact's chunks.
    let chunks = after.member_reads - before.member_reads - 1;
    assert!(chunks >= 2, "the postings span {chunks} chunk(s)");
    assert_eq!(
        emissions.load(Ordering::Relaxed),
        0,
        "reopen readmits, never rebuilds"
    );

    // A fork written after the cold reopen ranks its own edit; main keeps the
    // checkpointed answers, and both survive the next checkpoint and reopen.
    let side_name = BranchName::new("chunked-side").unwrap();
    let branches = reader.branches();
    let revision = branches.observe(reader.branch()).unwrap().revision();
    let side = branches
        .create_branch(reader.branch(), &side_name, revision)
        .unwrap()
        .branch();
    let fork = reopened.session(authenticate()).on_branch(side);
    let edited = markers[0];
    let edited_title = format!("term term term term {MARKER}");
    fork.run_with_key(
        RenameTask {
            key: edited,
            title: edited_title.clone(),
        },
        &31,
    )
    .unwrap();
    let mut side_rows = rows.clone();
    side_rows[(edited - 1) as usize].1 = edited_title;
    let side_ranked = authorized_winner(&borrowed(&side_rows));
    assert_eq!(side_ranked, [edited]);
    assert_eq!(winners(&fork.request(&scope), "term"), side_ranked);
    assert_eq!(winners(&main, "term"), ranked);
    drop((main, branches, fork));
    drop(reader);
    reopened.checkpoint(&execution).unwrap();
    reopened.close(&execution).unwrap().reclaim();

    let again = open_trigram_home(&directory.0, None, &emissions);
    let authenticate = || authenticate_operator(again.runtime().installed_schema(), &scope);
    let reader = again.session(authenticate());
    let side = reader
        .branches()
        .branch(&side_name)
        .unwrap()
        .unwrap()
        .branch();
    let fork = again.session(authenticate()).on_branch(side);
    assert_eq!(winners(&reader.request(&scope), "term"), ranked);
    assert_eq!(winners(&reader.request(&scope), MARKER_PROBE), markers);
    assert_eq!(winners(&fork.request(&scope), "term"), side_ranked);
    assert_eq!(winners(&fork.request(&scope), MARKER_PROBE), markers);
    drop((reader, fork));
    again.close(&execution).unwrap().reclaim();
}
