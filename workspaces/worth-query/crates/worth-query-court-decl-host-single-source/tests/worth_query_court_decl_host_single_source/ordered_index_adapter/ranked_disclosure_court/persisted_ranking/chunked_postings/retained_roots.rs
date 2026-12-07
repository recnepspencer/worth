//! Earlier roots a checkpoint still observes (history retains each recent
//! commit's root) do not multiply its posting images: only the live head's
//! index image is staged, and the cold reopen readmits that head without a
//! rebuild and answers grep and BM25 probes exactly.
use super::*;

/// Commits between the full and the incremental checkpoint.
const RENAMES: u64 = 3;

fn directory_bytes(path: &Path) -> u64 {
    std::fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                directory_bytes(&entry.path())
            } else {
                entry.metadata().unwrap().len()
            }
        })
        .sum()
}

#[test]
fn an_incremental_checkpoint_stages_only_the_live_heads_posting_image() {
    let mut rows = corpus(DOCUMENTS, WORDS_PER_DOCUMENT);
    let location = std::env::temp_dir().join(format!(
        "worth-retained-root-postings-{}",
        std::process::id()
    ));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    let emissions = Arc::new(AtomicUsize::new(0));
    let scope = request_scope();

    let home = open_trigram_home(
        &directory.0,
        Some(vec![("main".into(), rows.clone())]),
        &emissions,
    );
    let session = home.session(authenticate_operator(
        home.runtime().installed_schema(),
        &scope,
    ));
    rebuild_ranking(&session.request(&scope));
    let checkpoint_bytes = || {
        let before = directory_bytes(&directory.0);
        home.checkpoint(&execution).unwrap();
        directory_bytes(&directory.0) - before
    };
    // The first checkpoint writes the seeded records and one head image.
    let full = checkpoint_bytes();

    // Rename titles none of the probes match, reading the maintained index
    // after each commit so every commit's root carries its own index image.
    for key in 1..=RENAMES {
        let title = format!("renamed {key} plain words");
        session
            .run_with_key(
                RenameTask {
                    key,
                    title: title.clone(),
                },
                &(60 + key),
            )
            .unwrap();
        rows[(key - 1) as usize].1 = title;
        assert_eq!(
            winners(&session.request(&scope), "term"),
            authorized_winner(&borrowed(&rows))
        );
    }
    // Only the new head's image is new. Encoding every earlier root the
    // capture observes would also write an image per commit.
    let incremental = checkpoint_bytes();
    assert!(
        incremental < full,
        "an incremental checkpoint wrote {incremental} bytes; the full one {full}"
    );
    drop(session);
    home.close(&execution).unwrap().reclaim();

    emissions.store(0, Ordering::Relaxed);
    let reopened = open_trigram_home(&directory.0, None, &emissions);
    let reader = reopened.session(authenticate_operator(
        reopened.runtime().installed_schema(),
        &scope,
    ));
    let main = reader.request(&scope);
    assert_eq!(winners(&main, "term"), authorized_winner(&borrowed(&rows)));
    assert_eq!(winners(&main, MARKER_PROBE), marker_keys(&rows));
    assert_eq!(
        emissions.load(Ordering::Relaxed),
        0,
        "the head's checkpointed postings are readmitted, never rebuilt"
    );
    drop(reader);
    reopened.close(&execution).unwrap().reclaim();
}
