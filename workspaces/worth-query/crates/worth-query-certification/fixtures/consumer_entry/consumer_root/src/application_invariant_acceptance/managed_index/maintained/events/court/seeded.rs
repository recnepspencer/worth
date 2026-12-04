//! Explicit initialization of an ordered chain lends each seeded scope its
//! delta relative to its predecessor: the chain root every member, the
//! successor only its own introduction, never the inherited row.
use super::*;

#[test]
fn an_initialized_ordered_chain_lends_each_seeded_scope_its_own_step() {
    let records = Arc::new(rule::Calls::default());
    let world = host::install_events_seeded(
        Arc::clone(&records),
        &["A", "E"],
        [("A", "x".to_owned()), ("E", "e".to_owned())],
        Some(("E", "A")),
    );
    let scope = authentication::request_scope();
    let principal = authentication::block_on(
        authentication::admit(world.installed_schema()).authenticate(
            authentication::LocalCredential::issued_for_model_owner(),
            &scope,
        ),
    )
    .unwrap();
    let request = world
        .runtime()
        .request(&principal, &scope)
        .on_branch(world.current_world());
    let rows = |directory: &str| {
        request
            .query(query::ReadSource {
                directory: directory.into(),
            })
            .execute()
            .unwrap()
            .rows()
            .iter()
            .map(|row| (row.coordinate, row.identity.clone()))
            .collect::<Vec<_>>()
    };
    let (a, e) = (rows("A"), rows("E"));
    let identities = |rows: &[(rule::Coordinate, String)]| {
        let mut held: Vec<_> = rows.iter().map(|(_, identity)| identity.clone()).collect();
        held.sort_unstable();
        held
    };
    assert_eq!(identities(&a), ["x"], "A holds x");
    assert_eq!(identities(&e), ["e", "x"], "E holds e and inherits x");
    let identity = |coordinate: &rule::Coordinate| {
        e.iter()
            .find(|(row, _)| row == coordinate)
            .map(|(_, identity)| identity.clone())
            .unwrap_or_else(|| panic!("{coordinate:?} is a seeded row"))
    };
    let mut lent: Vec<[Vec<String>; 2]> = records
        .observed
        .lock()
        .unwrap()
        .iter()
        .filter(|(index, ..)| *index == "ordered")
        .map(|(_, _, sides)| {
            sides
                .clone()
                .map(|side| side.iter().map(identity).collect())
        })
        .collect();
    lent.sort();
    // Only E holds e, so the loan of e is E's; A, the chain root, lends x.
    assert_eq!(
        lent,
        [
            [vec![], vec!["e".to_owned()]],
            [vec![], vec!["x".to_owned()]],
        ],
        "each seeded scope lends its own step"
    );
}

mod cost {
    use super::*;

    #[test]
    fn ordered_source_bootstrap_allocations_and_work_follow_row_count() {
        crate::application_invariant_acceptance::managed_index::lifecycle::isolated_allocation_case(
            bootstrap_growth,
            concat!(
                module_path!(),
                "::ordered_source_bootstrap_allocations_and_work_follow_row_count"
            ),
        );
    }

    fn bootstrap_growth() {
        let small = bootstrap(1000);
        let large = bootstrap(2000);
        println!("ordered Source bootstrap 1000={small:?}, 2000={large:?} (charged work, allocated bytes, wall time)");
        assert!(
            small.0 > 0 && large.0 <= small.0 * 5 / 2,
            "charged work: {} -> {}",
            small.0,
            large.0
        );
        assert!(
            small.1 > 0 && large.1 <= small.1 * 5 / 2,
            "allocated bytes: {} -> {}",
            small.1,
            large.1
        );
    }

    fn bootstrap(count: usize) -> (u64, usize, std::time::Duration) {
        use crate::application_invariant_acceptance::managed_index::lifecycle::ALLOCATOR;
        let records = Arc::new(rule::Calls::default());
        let region = stats_alloc::Region::new(ALLOCATOR);
        let clock = worth_execution::MonotonicClock::system();
        let started = clock.now();
        let (_world, work) = crate::application_invariant_acceptance::managed_index::maintained::court::prefix_growth::invoice(|| {
            // The empty directory rules out the isolated-birth shortcut. All Source
            // rows belong to one scope in the same bootstrap candidate.
            host::install_events_seeded(
                Arc::clone(&records),
                &["A", "empty"],
                (0..count).map(|i| ("A", format!("row-{i:04}"))),
                None,
            )
        });
        let elapsed = clock.now().duration_since(started);
        let allocated = region.change().bytes_allocated;
        let observed = records.observed.lock().unwrap();
        assert_eq!(
            observed
                .iter()
                .map(|(_, _, [_, proposed])| proposed.len())
                .sum::<usize>(),
            count,
        );
        (work, allocated, elapsed)
    }
}
