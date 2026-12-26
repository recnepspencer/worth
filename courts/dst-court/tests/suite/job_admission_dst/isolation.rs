//! Short seeded schedules isolate custody and branch observations from
//! unrelated writes and background collection in the larger matrix.
use super::*;
use worth_query_host::{Ability, Grant, ReclaimLimits, Rights};

#[test]
fn abandoned_uploads_are_collectable_after_refusal_expiry_or_cancellation() {
    for seed in 1..=18 {
        let mut rng = Rng::new(seed);
        let mut w = World::create();
        w.request(Kind::Workload);
        pump(&mut w, 1);
        let jobs = w.live().jobs.clone();
        let lease = jobs.verify(&w.leases[0].lease).expect("issued");
        let count = 1 + rng.below(6);
        for i in 0..count {
            jobs.upload::<Render>(&lease, &i.to_le_bytes())
                .expect("upload");
            pump(&mut w, rng.below(1_000_000) as i64);
        }
        let storage = jobs.home().storage();
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
            .expect("collect");
        assert_eq!(storage.scrub_step(10).expect("scrub").chunks_checked, count);
        match seed % 3 {
            0 => {
                w.deactivate(Who::Robot);
                complete(&mut w, 0, 1);
                assert_eq!(w.jobs[0].state, State::Refused);
            }
            1 => {
                pump(&mut w, LEASE + RETRY_CAP + rng.below(10_000_000) as i64);
                assert!(w.jobs[0].attempt > 1);
                complete(&mut w, 0, 1);
            }
            _ => {
                jobs.cancel(w.people.clerk, lease.job()).expect("cancel");
                complete_cancelled(&jobs, lease);
            }
        }
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
            .expect("release");
        assert_eq!(
            storage.scrub_step(10).expect("scrub").chunks_checked,
            0,
            "seed {seed}"
        );
        assert_eq!(w.renderings(), 0);
    }
}

fn complete_cancelled(jobs: &worth_jobs::JobHost<world::Desk>, lease: worth_jobs::JobLeaseToken) {
    let result =
        jobs.complete_job::<Render>(lease, &RenderOutput { pages: 1 }, |d, o, _| attach(d, o));
    assert!(matches!(result, Err(Error::JobEnded)));
}

#[test]
fn a_feature_lease_only_writes_its_dispatch_branch_even_after_reissue() {
    for seed in 1..=12 {
        let mut rng = Rng::new(seed);
        let mut w = World::create();
        let home = w.live().home.clone();
        let g = home.governance();
        g.grant(&Grant::allow(
            g.grant_id(b"fork"),
            w.people.clerk,
            Rights::of(&[Ability::Fork, Ability::Protect]),
            GrantTarget::Branch(MAIN),
        ))
        .expect("fork rights");
        let clerk = home.session(w.people.clerk).expect("clerk");
        let feature = home.fork_feature(&clerk, "feature").expect("branch");
        let before = clerk.durable_expected_head().expect("head");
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
            home.effects()
                .effect(token.effect())
                .expect("dispatch")
                .origin(),
            feature
        );
        let pages = 1 + rng.below(50) as u32;
        jobs.complete_job::<Render>(token, &RenderOutput { pages }, |d, o, _| attach(d, o))
            .expect("admit");
        assert_eq!(w.renderings_on(feature), [pages]);
        assert_eq!(w.renderings(), 0);
        assert_eq!(clerk.durable_expected_head().expect("unchanged"), before);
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
        let g = home.governance();
        g.protect(
            MAIN,
            g.protection(MAIN).expect("policy").forbid_direct_writes(),
        )
        .expect("protect");
        let lead = home.session(w.people.lead).expect("lead");
        let before = lead.durable_expected_head().expect("head");
        let pages = 1 + rng.below(50) as u32;
        complete(&mut w, 0, pages);
        check(&mut w);
        assert_eq!(lead.durable_expected_head().expect("staged"), before);
        for _ in 0..=rng.below(3) {
            if rng.below(2) == 0 {
                w.crash();
            }
            land(&mut w, 0, false);
            check(&mut w);
            let who = w.people.lead;
            let current = w.live().home.session(who).expect("lead");
            assert_eq!(current.durable_expected_head().expect("refused"), before);
        }
        land(&mut w, 0, true);
        check(&mut w);
        assert_eq!(w.renderings_on(MAIN), [pages]);
    }
}
