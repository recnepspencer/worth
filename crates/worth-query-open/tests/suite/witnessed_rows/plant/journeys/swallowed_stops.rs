//! A callback deciding one path or one pair can hide its refused charge
//! from its producer, never from the request: the preview ends with the stop.

use super::*;
use crate::suite::fixture::budget;

/// Far more than a preview of the skid spends otherwise.
const CEILING: u64 = 1 << 24;
const EXCESS: u64 = 1 << 40;

#[test]
fn a_path_or_pair_callback_that_hides_its_overcharge_ends_the_preview() {
    let disk = RamDisk::new();
    let skid = Skid::build(&disk, &APART);
    let (fork, moved) = skid.closer_stations(&APART);
    let motor = [1, 1, 0];
    stand(&skid.integrator, skid.motor, motor);
    let who = skid.integrator.principal();
    let Skid {
        home, integrator, ..
    } = skid;
    drop(integrator);
    home.close().unwrap();
    drop(home);

    let charges = Charges::default();
    let config = config().execution(worth_query_open::ExecutionProfile {
        merge_reviews: budget(CEILING, 1 << 32),
        ..Default::default()
    });
    let home = open_charging(&disk, config, &skid.runs, &charges);
    let integrator = home.session(who).unwrap();
    let head = integrator.pin().unwrap().commit();
    let branches = integrator.branches();
    let pin = Arc::new(integrator.pin().unwrap());
    assert!(charges.captured.set(Arc::downgrade(&pin)).is_ok());
    let refused = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .err()
        .unwrap();
    assert!(refused.is_release_unavailable(), "{refused:?}");
    drop(pin);
    for charge in [&charges.path, &charges.pair] {
        charge.store(EXCESS, Ordering::Relaxed);
        let refused = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .map(drop);
        assert_eq!(
            refused.unwrap_err().interruption(),
            Some(worth_query_host::Interruption::BudgetExceeded)
        );
        charge.store(1, Ordering::Relaxed);
    }
    assert_eq!(integrator.pin().unwrap().commit(), head);
    let _ = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    branches.merge_branch(fork, None, None).unwrap();
    let skid = Skid {
        home,
        integrator,
        ..skid
    };
    let landed = Layout { motor, ..moved };
    assert_eq!(skid.told(&skid.integrator), landed.told(&EVERYONE));
}
