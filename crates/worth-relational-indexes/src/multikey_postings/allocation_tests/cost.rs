use super::{Region, ALLOCATOR};
use crate::multikey_postings::{
    reopen_persisted_pages, seal_persisted_pages, AuthorityReopenContext, MultikeyPostingIndex,
    PersistedIndexReopenOutcome, PersistedMultikeyIndexStamp,
};
use worth_execution::MonotonicClock;

#[test]
#[ignore = "release-mode persisted page measurement"]
fn high_cardinality_checkpoint_seal_and_reopen() {
    for (docs, skewed) in [(1000, false), (2000, false), (2000, true)] {
        let mut index = MultikeyPostingIndex::new();
        for row in 0..docs {
            let mut terms = Vec::new();
            if skewed {
                terms.push((0, 3));
                if row % 2 == 0 {
                    terms.push((1, 2));
                }
            }
            terms.extend((50 * row + 2..50 * row + 52).map(|key| (key, 1)));
            index.apply_row_delta(row, None, Some((&terms, 100)));
        }
        let stamp = PersistedMultikeyIndexStamp {
            basis_version: 1,
            branch_incarnation: 1,
            branch_lineage: [1; 32],
            domain_identity: "search".into(),
            domain_version: 1,
        };
        let context = AuthorityReopenContext {
            authoritative_data_basis: stamp.basis_version,
            expected_incarnation: stamp.branch_incarnation,
            expected_lineage: stamp.branch_lineage,
            expected_domain_identity: stamp.domain_identity.clone(),
            expected_domain_version: stamp.domain_version,
        };
        let clock = MonotonicClock::system();
        let now = || clock.now_on_timeline().unwrap();
        for _ in 0..5 {
            let stamp = stamp.clone();
            let start = now();
            let measured = Region::new(ALLOCATOR);
            let sealed = seal_persisted_pages(&index, stamp).unwrap();
            let seal_alloc = measured.change();
            let seal = now().duration_since(start);
            let start = now();
            let measured = Region::new(ALLOCATOR);
            let reopened = reopen_persisted_pages(&context, Some(&sealed), &[]);
            let reopen_alloc = measured.change();
            let reopen = now().duration_since(start);
            let posting_pages = sealed.posting_pages.len();
            let docs_pages = sealed.docs_pages.len();
            let small_keys = docs as usize * 50;
            assert!((posting_pages + docs_pages) * 50 <= small_keys);
            // One SHA-256 per physical body plus the manifest commitment on each path.
            let digests = posting_pages + docs_pages + 1;
            eprintln!(
                "docs={docs} skewed={skewed} posting_pages={posting_pages} docs_pages={docs_pages} digests={digests} seal_us={} reopen_us={} seal_alloc={seal_alloc:?} reopen_alloc={reopen_alloc:?}",
                seal.as_nanos() / 1000,
                reopen.as_nanos() / 1000,
            );
            assert_eq!(reopened, PersistedIndexReopenOutcome::Ready(index.edit()));
        }
    }
}
