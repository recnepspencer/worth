//! What a home keeps of merges only previewed is bounded by who asks: one
//! settlement a principal whatever purposes it reads for, and few in all.
//! A preview served from one runs nothing, so asking again tells which
//! are still kept.
use super::previewed_landings::{changed_chain, may_merge, review};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_authz::PurposeId;
use worth_id::BranchId;
use worth_relational::Reader;

const LINKS: usize = 2;
/// The most settlements one home keeps.
const KEPT: u64 = 16;

struct Reviewed {
    home: Home,
    work: BranchId,
    ran: Arc<AtomicUsize>,
}

impl Reviewed {
    /// A merge that changes a chain, for as many principals to preview.
    fn by(principals: u64) -> Self {
        Self::with(principals, worth_home::MemoBudget::default())
    }

    fn with(principals: u64, budget: worth_home::MemoBudget) -> Self {
        let ran = Arc::new(AtomicUsize::new(0));
        let runs = ran.clone();
        let schema = chain_schema(move |_| {
            runs.fetch_add(1, Ordering::Relaxed);
        });
        let config = super::super::fixture::config(&clock()).memo_budget(budget);
        let home = Home::open(worth_store::RamMedia::new(&RamDisk::new()), schema, config)
            .unwrap()
            .0;
        let (_, work) = changed_chain(&home, LINKS);
        for at in 1..=principals {
            may_merge(&home, principal(at), &[MAIN, work]);
        }
        Self { home, work, ran }
    }

    /// Whether a preview for `reader` had to work the chain out.
    fn works(&self, reader: Reader) -> bool {
        self.ran.store(0, Ordering::Relaxed);
        review(self.home.ref_transaction(MAIN, reader), self.work, reader);
        let ran = self.ran.load(Ordering::Relaxed);
        assert!([0, LINKS].contains(&ran), "{ran} runs");
        ran != 0
    }
}

fn principal(at: u64) -> EntityId {
    super::super::fixture::principal(at)
}

#[test]
fn a_principal_keeps_only_the_last_preview_whatever_purposes_it_names() {
    let merge = Reviewed::by(2);
    let reading = |purpose| Reader::new(principal(1)).for_purpose(Some(PurposeId::new(purpose)));
    let other = Reader::new(principal(2));
    assert!(merge.works(other));
    for purpose in 1..=64 {
        assert!(merge.works(reading(purpose)), "another purpose's preview");
    }
    assert!(!merge.works(reading(64)), "the last one is kept");
    // None of the others is, nor does asking for one leave two.
    for purpose in 1..=63 {
        assert!(merge.works(reading(purpose)), "purpose {purpose} was kept");
    }
    assert!(
        !merge.works(other),
        "one principal cannot crowd out another"
    );
}

#[test]
fn a_home_keeps_the_latest_previews_of_a_fixed_number_of_principals() {
    let merge = Reviewed::by(KEPT + 1);
    let reader = |at| Reader::new(principal(at));
    for at in 1..=KEPT + 1 {
        assert!(merge.works(reader(at)));
    }
    for at in 2..=KEPT + 1 {
        assert!(!merge.works(reader(at)), "principal {at}");
    }
    assert!(merge.works(reader(1)), "the one kept longest went");
}

#[test]
fn a_single_merge_rehearsal_slot_evicts_the_previous_principal() {
    let merge = Reviewed::with(2, worth_home::MemoBudget::default().merge_rehearsals(1));
    let [first, second] = [1, 2].map(|at| Reader::new(principal(at)));
    assert!(merge.works(first));
    assert!(!merge.works(first));
    assert!(merge.works(second));
    assert!(merge.works(first));
}
