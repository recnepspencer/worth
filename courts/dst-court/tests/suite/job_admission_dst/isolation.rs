//! Short seeded schedules isolate branch observations from unrelated
//! writes and background collection in the larger matrix.
use super::*;
use worth_query_decl::{Ability, Rights};
use worth_query_host::Grant;
use worth_query_ops::OpsSessionExt;

#[test]
fn a_feature_lease_only_writes_its_dispatch_branch_even_after_reissue() {
    for seed in 1..=12 {
        let mut rng = Rng::new(seed);
        let mut w = World::create();
        let home = w.live().home.clone();
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"fork"),
                w.people.clerk,
                Rights::of(&[Ability::Fork, Ability::Protect]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .map(|_| ())
        .expect("fork rights");
        let clerk = home.session(w.people.clerk).expect("clerk");
        let feature = worth_query_ops::OpsHome::new(&home)
            .fork_feature(&clerk, "feature")
            .expect("branch");
        let before = clerk.durable_branch_head().expect("head");
        w.request_on(Kind::Workload, feature);
        pump(&mut w, 1);
        if rng.below(2) == 1 {
            pump(&mut w, LEASE + RETRY_CAP);
            complete(&mut w, 0, 1);
        }
        let jobs = w.live().jobs.clone();
        let token = jobs
            .verify(&w.leases.last().expect("issued").lease)
            .expect("lease");
        assert_eq!(token.origin(), feature);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .effect(token.effect())
                .expect("dispatch")
                .origin(),
            feature
        );
        let pages = 1 + rng.below(50) as u32;
        jobs.complete::<Render>(token, &pages).expect("admit");
        assert_eq!(w.renderings_on(feature), [pages]);
        assert_eq!(w.renderings(), 0);
        assert_eq!(clerk.durable_branch_head().expect("unchanged"), before);
    }
}

#[test]
fn protected_main_moves_only_after_distinct_review_of_the_intake() {
    for seed in 1..=12 {
        let mut rng = Rng::new(seed);
        let mut w = World::create();
        w.request(Kind::Staged);
        pump(&mut w, rng.below(5_000_000) as i64);
        let home = w.live().home.clone();
        let g = worth_query_ops::OpsHome::new(&home).governance();
        g.protect(
            MAIN,
            g.protection(MAIN).expect("policy").forbid_direct_writes(),
        )
        .expect("protect");
        let lead = home.session(w.people.lead).expect("lead");
        let before = lead.durable_branch_head().expect("head");
        let pages = 1 + rng.below(50) as u32;
        complete(&mut w, 0, pages);
        check(&mut w);
        assert_eq!(lead.durable_branch_head().expect("staged"), before);
        for _ in 0..=rng.below(3) {
            if rng.below(2) == 0 {
                w.crash();
            }
            land(&mut w, 0, false);
            check(&mut w);
            let who = w.people.lead;
            let current = w.live().home.session(who).expect("lead");
            assert_eq!(current.durable_branch_head().expect("refused"), before);
        }
        land(&mut w, 0, true);
        check(&mut w);
        assert_eq!(w.renderings_on(MAIN), [pages]);
    }
}
