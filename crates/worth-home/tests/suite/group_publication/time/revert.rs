use super::*;

#[test]
fn queued_reviewed_revert_rechecks_expiry_under_the_writer() {
    use crate::suite::reviewed_revert::{schema, seed};
    use worth_id::ScopeKey;
    for elapsed in WAITS {
        let time = clock();
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
        let (home, _) = Home::open_shared(media, schema(), config(&time)).unwrap();
        let row = seed(&home);
        let other = home
            .fork(
                MAIN,
                worth_relational::DurabilityPolicy::PowerLossDurable,
                worth_home::ForkNote::None,
            )
            .unwrap();
        let who = principal(90);
        home.act(MAIN, |tx| {
            tx.set_principal(who, true)?;
            let rights = Rights::of(&[
                Ability::Read,
                Ability::ReadSensitive,
                Ability::Write,
                Ability::Enter,
                Ability::Commit,
            ]);
            let scope = GrantTarget::Scope(ScopeKey::DEFAULT);
            tx.grant(&Grant::allow(
                principal(91),
                who,
                rights,
                GrantTarget::Branch(MAIN),
            ))?;
            tx.grant(&Grant::allow(principal(92), who, rights, scope).expiring_at(END))
        })
        .unwrap();
        let id = home
            .act(MAIN, |tx| tx.put(row, LABEL, vec![Value::Int(3)]))
            .unwrap()
            .1
            .commit()
            .unwrap();
        let review = home.review_revert(MAIN, id, who.into()).unwrap();
        let shown = review.inspect(&home, None).unwrap();
        // Park a durable commit that changes neither MAIN nor authority.
        let mut tx = home.begin(other, None).unwrap();
        tx.put(row, LABEL, vec![Value::Int(4)]).unwrap();
        gate.arm();
        let owner = home.clone();
        let leader = spawn(move || owner.commit(tx));
        gate.await_parked();
        let count = home.queued_commits();
        let owner = home.clone();
        let mut worker = spawn(move || owner.land_revert(MAIN, who.into(), shown));
        await_admission(&home, count, &mut worker);
        time.advance(Duration::from_micros(elapsed)).unwrap();
        gate.release();
        assert!(leader.finish("writer").is_committed());
        let result = worker.finish("reviewed revert");
        let timely = elapsed < 5_000_000;
        assert_eq!(result.is_ok(), timely, "{result:?}");
        let head = home
            .view(MAIN, crate::suite::reviewed_revert::WHO, None)
            .unwrap()
            .commit();
        assert_eq!(head, result.ok().and_then(|r| r.commit()).unwrap_or(id));
        assert_eq!(head != id, timely);
    }
}
