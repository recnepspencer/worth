//! Physical footprint of a close checkpoint after incremental indexed writes.
use super::*;
use std::collections::BTreeMap;
use worth_query_host::facade::{
    WorthQueryApplicationHomeCloseOutcome, WorthQueryApplicationHomeCloseReport,
    WorthQueryHomeCloseOptions,
};

#[test]
fn directory_close_bounds_checkpoint_footprint_after_indexed_commits() {
    const COMMITS: u64 = 30;
    let mut rows = corpus(DOCUMENTS, 80);
    let location = std::env::temp_dir().join(format!("worth-indexed-close-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let emissions = Arc::new(AtomicUsize::new(0));
    let home = open_trigram_home(
        &directory.0,
        Some(vec![("main".into(), rows.clone())]),
        &emissions,
    );
    let ingested = Footprint::read(&directory.0);
    let scope = request_scope();
    {
        let session = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        rebuild_ranking(&session.request(&scope));
        for key in 1..=COMMITS {
            let title = format!("renamed task {key} {MARKER}");
            session
                .run_with_key(
                    RenameTask {
                        key,
                        title: title.clone(),
                    },
                    &(100 + key),
                )
                .unwrap();
            rows[(key - 1) as usize].1 = title;
        }
        assert_eq!(
            winners(&session.request(&scope), MARKER_PROBE),
            marker_keys(&rows)
        );
    }
    let committed = Footprint::read(&directory.0);
    let lease = home_lease();
    let journal = home
        .inspect_checkpoint(&ExecutionRequest::leased(&lease))
        .unwrap()
        .journals[0];
    assert!(journal.covered < journal.head);
    let clock = worth_execution::MonotonicClock::system();
    let started = clock.now();
    let closed = home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    let WorthQueryApplicationHomeCloseReport::Directory(
        WorthQueryApplicationHomeCloseOutcome::Closed { checkpoint, .. },
    ) = closed.outcome()
    else {
        panic!("the Directory Home closes");
    };
    let checkpoint = checkpoint.as_ref().expect("close selects a checkpoint");
    assert_eq!(checkpoint.covered().0, journal.head);
    closed.reclaim();
    let close_time = clock.now().duration_since(started);
    let checkpointed = Footprint::read(&directory.0);
    eprintln!("ingest {ingested:?}\ncommits {committed:?}\nclose {close_time:?} {checkpointed:?}");

    emissions.store(0, Ordering::Relaxed);
    let started = clock.now();
    let reopened = open_trigram_home(&directory.0, None, &emissions);
    eprintln!("cold reopen {:?}", clock.now().duration_since(started));
    {
        let session = reopened.session(authenticate_operator(
            reopened.runtime().installed_schema(),
            &scope,
        ));
        let request = session.request(&scope);
        assert_eq!(winners(&request, MARKER_PROBE), marker_keys(&rows));
        assert_eq!(
            winners(&request, "term"),
            authorized_winner(&borrowed(&rows))
        );
    }
    assert_eq!(emissions.load(Ordering::Relaxed), 0);

    // One head image and the incremental journal fit within this allowance,
    // including physical layout overhead. Close must not publish a copy of
    // the active data segment for every small checkpoint member.
    assert!(
        checkpointed.bytes() <= committed.bytes() + (6 << 20),
        "close checkpoint exceeded its disk allowance: {checkpointed:?}"
    );
    assert!(
        (1..=24).contains(&checkpointed.root_manifests),
        "unexpected root manifest count: {checkpointed:?}"
    );
    reopened
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

#[derive(Debug, Default)]
struct Footprint {
    families: BTreeMap<&'static str, u64>,
    root_manifests: usize,
}

impl Footprint {
    fn read(path: &Path) -> Self {
        let mut footprint = Self::default();
        footprint.observe(path);
        footprint
    }

    fn bytes(&self) -> u64 {
        self.families.values().sum()
    }

    fn observe(&mut self, path: &Path) {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                self.observe(&entry.path());
                continue;
            }
            let name = entry.file_name();
            let name = name.to_str().unwrap();
            self.root_manifests += usize::from(is_root_manifest(name));
            let family = if name.ends_with(".wal") {
                "wal"
            } else if name.starts_with("arena-") {
                "arenas"
            } else if name.ends_with(".pages") {
                "pages"
            } else if name.ends_with(".manifest") || name.ends_with(".selector") {
                "manifests"
            } else {
                "other"
            };
            *self.families.entry(family).or_default() += metadata.len();
        }
    }
}

fn is_root_manifest(name: &str) -> bool {
    name.strip_prefix("root-")
        .and_then(|name| name.strip_suffix(".manifest"))
        .is_some_and(|generation| {
            generation.len() == 16 && generation.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}
