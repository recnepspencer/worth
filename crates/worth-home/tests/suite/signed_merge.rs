//! Run the actual publication, including the keyed decision and the WAL.
use super::fixture::{clock, config, open, principal, LABEL, NOTE};
use super::gates::{Gate, Gated, GatedMedia};
use std::sync::{atomic::Ordering, Arc};
mod boundaries;
mod purposed_votes;
mod row_visibility;
mod trace;
use super::fixture::unbounded_work;
use super::governed::{act_as, distinct, fork, grant, review};
use super::reviewed_revert::{schema, seed, WHO};
use worth_authz::{Ability, BranchProtection, GrantTarget, RefOrigin::LandedCommit};
use worth_home::{BranchIntent, CommitPreview, Home, SignedLookup, SignedPlan};
use worth_id::{BranchId, EntityId};
use worth_relational::{ActionPlan, Error, Reader, Sharing, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

struct World {
    home: Home,
    disk: RamDisk,
    source: BranchId,
    row: EntityId,
}
impl World {
    fn new() -> Self {
        let disk = RamDisk::new();
        let home = open(&disk, schema(), &clock());
        Self::on(home, disk)
    }
    fn on(home: Home, disk: RamDisk) -> Self {
        let row = seed(&home);
        let source = fork(&home);
        let rights = [
            Ability::Enter,
            Ability::Commit,
            Ability::Read,
            Ability::ReadSensitive,
            Ability::Write,
            Ability::Merge,
            Ability::Approve,
            Ability::Protect,
            Ability::Fork,
        ];
        for who in [81, 84, 85, 86] {
            for branch in [MAIN, source] {
                grant(&home, who, &rights, GrantTarget::Branch(branch));
            }
            grant(
                &home,
                who,
                &rights,
                GrantTarget::Scope(worth_id::ScopeKey::DEFAULT),
            );
        }
        act_as(&home, (source, 84), |tx| {
            tx.put(row, LABEL, vec![Value::Int(4)])
        })
        .unwrap();
        Self {
            home,
            disk,
            source,
            row,
        }
    }
    fn plan(&self, k: u8) -> SignedPlan {
        self.plan_with(k, |tx| tx.put(self.row, NOTE, vec![Value::Int(7)]))
    }
    fn plan_with(
        &self,
        k: u8,
        write: impl FnOnce(&mut worth_relational::Tx) -> Result<(), Error>,
    ) -> SignedPlan {
        let terms = BranchIntent::default();
        let refs = self
            .home
            .ref_transaction(MAIN, Reader::new(WHO))
            .pin(
                "verified",
                LandedCommit,
                BranchProtection::open().forbid_delete(),
            )
            .tag(7, None, LandedCommit)
            .set_sharing(
                self.source,
                Sharing::Shared(
                    BranchProtection::open()
                        .forbid_direct_writes()
                        .forbid_delete(),
                ),
            );
        let (landing, _) = refs
            .review_merge(
                self.source,
                &Default::default(),
                WHO,
                &terms,
                &unbounded_work(),
            )
            .unwrap();
        let action = ActionPlan::new("register", 1, self.row, [7; 32], review(distinct(2)));
        refs.plan_signed(
            (&landing.preview.proposal, &Default::default()),
            &terms,
            action,
            [k; 32],
            &unbounded_work(),
            |tx, _| write(tx),
        )
        .unwrap()
    }
    fn vote(&self, p: &SignedPlan) {
        for who in [85, 86] {
            self.home
                .record_approval(principal(who), p.proposal())
                .unwrap();
        }
    }
    fn claim(&self, k: u8, p: &SignedPlan) -> SignedLookup<worth_home::SignedClaim> {
        self.home
            .claim_signed(MAIN, WHO, [k; 32], p.proposal().digest())
            .unwrap()
    }
    fn stage(&self, k: u8, p: &SignedPlan) -> CommitPreview {
        let SignedLookup::Available(claim) = self.claim(k, p) else {
            panic!("missing claim")
        };
        p.prepare(&self.home, claim, None, |_| Ok::<_, Error>(None))
            .unwrap()
    }
    fn publish(&self, stage: CommitPreview) -> Result<worth_home::Receipt, Error> {
        self.home
            .publish_signed(MAIN, WHO.into(), stage)?
            .into_result()
    }
}
#[test]
fn winner_retains_the_ticket_and_refuses_a_second_stage() {
    let w = World::new();
    let p = w.plan(1);
    w.vote(&p);
    let status = || {
        w.home
            .signed_status(MAIN, WHO, [1; 32], p.proposal().digest())
            .unwrap()
    };
    let unused = status();
    let stage = w.stage(1, &p);
    assert!(matches!(unused, SignedLookup::Available(())));
    assert!(matches!(status(), SignedLookup::Busy));
    assert!(matches!(w.claim(1, &p), SignedLookup::Busy));
    let before = w.home.last_lsn();
    let id = w.publish(stage).unwrap().commit().unwrap();
    assert_eq!(w.home.last_lsn().get(), before.get() + 1);
    assert!(matches!(w.claim(1,&p),SignedLookup::Published(_,node,_) if node==id));
}

fn gated(which: Gated) -> (World, Arc<GatedMedia>, Arc<Gate>) {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, which, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    (World::on(home, disk), media, gate)
}
#[test]
fn crash_prefix_reopens_twice_with_all_components_or_none() {
    use super::quint_traces::{int, itf, same_as_committed, string};
    let mut observations = Vec::new();
    let mut observe = |op: &str, home: &Home, row, initial, digest| {
        let head = home.branch(MAIN).unwrap().head;
        let view = home.view(MAIN, WHO, None).unwrap();
        let amount = |aspect| {
            let cell = view.get(row, aspect).unwrap().unwrap();
            let Some(Value::Int(n)) = cell.fields()[0].value() else {
                panic!("missing amount")
            };
            int(*n)
        };
        let receipt = match home.signed_status(MAIN, WHO, [1; 32], digest).unwrap() {
            SignedLookup::Published(_, id, _) => {
                assert_eq!(id, head);
                1
            }
            SignedLookup::Available(()) => 0,
            _ => panic!("unexpected receipt decision"),
        };
        observations.push(vec![
            ("op", string(op)),
            ("landed", int(i64::from(head != initial))),
            ("receipt", int(receipt)),
            ("sibling", amount(LABEL)),
            ("signed", amount(NOTE)),
        ]);
    };
    {
        let w = World::new();
        let plan = w.plan(1);
        let digest = plan.proposal().digest();
        let before = w.home.branch(MAIN).unwrap().head;
        observe("start", &w.home, w.row, before, digest);
        w.vote(&plan);
        let stage = w.stage(1, &plan);
        act_as(&w.home, (w.source, 84), |tx| {
            tx.put(w.row, LABEL, vec![Value::Int(6)])
        })
        .unwrap();
        assert!(w.publish(stage).is_err());
        observe("moved", &w.home, w.row, before, digest);
    }
    for cut in 0..6 {
        let (w, media, gate) = gated(match cut {
            0 => Gated::WalAppend,
            5 => Gated::Manifest,
            _ => Gated::WalSync,
        });
        let p = w.plan(1);
        w.vote(&p);
        let stage = w.stage(1, &p);
        let digest = p.proposal().digest();
        let before = w.home.branch(MAIN).unwrap();
        let from = w.home.branch(w.source).unwrap();
        let expected = cut >= 3;
        match cut {
            1 => {
                media.tear_wal.store(true, Ordering::SeqCst);
                assert!(w.publish(stage).is_err());
                media.power_loss(&w.disk);
            }
            4 => {
                w.publish(stage).unwrap();
                media.power_loss(&w.disk);
            }
            5 => {
                w.publish(stage).unwrap();
                gate.arm();
                std::thread::scope(|s| {
                    let job = s.spawn(|| w.home.checkpoint());
                    gate.await_parked();
                    media.power_loss(&w.disk);
                    gate.release();
                    assert!(job.join().unwrap().is_err());
                });
            }
            _ => {
                let stop = if cut == 3 { &media.synced } else { &*gate };
                stop.arm();
                std::thread::scope(|s| {
                    let job = s.spawn(|| w.publish(stage));
                    stop.await_parked();
                    media.power_loss(&w.disk);
                    stop.release();
                    assert!(job.join().unwrap().is_err());
                });
            }
        }
        drop((w.home, p, media));
        for attempt in 0..2 {
            let home = open(&w.disk, schema(), &clock());
            if attempt == 0 && matches!(cut, 2 | 3) {
                observe(
                    if cut == 2 { "before" } else { "after" },
                    &home,
                    w.row,
                    before.head,
                    digest,
                );
            }
            let reference = home.branch(MAIN).unwrap();
            let view = home.view(MAIN, WHO, None).unwrap();
            let receipt = home.signed_status(MAIN, WHO, [1; 32], digest).unwrap();
            let pin = home
                .home_records()
                .unwrap()
                .named_branch("verified")
                .unwrap();
            let coords = [LABEL, NOTE].map(|a| {
                view.get(w.row, a).unwrap().unwrap().fields()[0]
                    .value()
                    .unwrap()
                    .clone()
            });
            assert_eq!(
                coords,
                if expected {
                    [Value::Int(4), Value::Int(7)]
                } else {
                    [Value::Int(2), Value::Int(0)]
                },
                "cut {cut}"
            );
            assert_eq!(
                reference.movement_generation,
                before.movement_generation + u64::from(expected)
            );
            assert_eq!(
                view.branch_tag(7).unwrap(),
                expected.then_some(reference.head)
            );
            assert_eq!(
                pin.map(|id| home.branch(id).unwrap().head),
                expected.then_some(reference.head)
            );
            assert_eq!(
                home.branch(w.source)
                    .unwrap()
                    .sharing
                    .protection()
                    .forbids_delete(),
                expected
            );
            if expected {
                assert!(
                    matches!(receipt,SignedLookup::Published(action,id,_) if id==reference.head && action.digest==digest.to_bytes())
                );
                let meta = view.commit_meta().unwrap().unwrap();
                assert_eq!(meta.parents, [before.head, from.head]);
                assert_eq!(meta.approvers.len(), 2);
                assert_eq!(meta.signed, Some(digest.to_bytes()));
                assert_eq!(meta.actor.value(), Some(&Value::Entity(WHO)));
            } else {
                assert!(matches!(receipt, SignedLookup::Available(())));
                assert_eq!(reference.head, before.head);
            }
        }
    }
    same_as_committed(
        "relational/signed_recovery.itf.json",
        include_str!("../../../../proofs/quint/relational/signed_recovery.itf.json"),
        &itf(&observations),
    );
}

#[test]
fn work_stops_at_preparation_and_recovery_reads_settled_outputs() {
    use super::fixture::{LENGTH, NODE};
    use std::sync::atomic::AtomicUsize;
    use worth_authz::FieldPolicy;
    use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema};
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = || {
        let seen = calls.clone();
        Schema::builder()
            .program_name("signed.counted")
            .table(NODE)
            .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
            .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
            .aspect(AspectDecl::field(LENGTH, NODE, FieldPolicy::Open))
            .derived(DerivedDecl::new(
                LENGTH,
                &[LABEL, NOTE],
                move |_, inputs| {
                    seen.fetch_add(1, Ordering::SeqCst);
                    let sum = inputs
                        .iter()
                        .map(|v| match v.and_then(|x| x.first()) {
                            Some(Value::Int(n)) => *n,
                            _ => 0,
                        })
                        .sum();
                    Ok(DerivedOutput::Inline(vec![Value::Int(sum)]))
                },
            ))
            .build()
            .unwrap()
    };
    let disk = RamDisk::new();
    let w = World::on(open(&disk, counted(), &clock()), disk.clone());
    // Main moves too, so the merge has rows of its own to settle.
    w.home
        .act(MAIN, |tx| tx.create(NODE, 0, worth_id::ScopeKey::DEFAULT))
        .unwrap();
    calls.store(0, Ordering::SeqCst);
    let plan = w.plan(1);
    // Once for the reviewed label, once more for the note the action adds.
    assert_eq!(calls.swap(0, Ordering::SeqCst), 2);
    w.vote(&plan);
    let stage = w.stage(1, &plan);
    assert_eq!(calls.load(Ordering::SeqCst), 0, "worked out for the plan");
    w.publish(stage).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let digest = plan.proposal().digest();
    let row = w.row;
    w.home.checkpoint().unwrap();
    drop((w, plan));
    disk.crash();
    let home = open(&disk, counted(), &clock());
    assert!(matches!(
        home.signed_status(MAIN, WHO, [1; 32], digest),
        Ok(SignedLookup::Published(..))
    ));
    assert_eq!(
        home.begin(MAIN, None).unwrap().get(row, LENGTH).unwrap(),
        Some(vec![Value::Int(11)])
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn winner_of_competing_tickets_publishes_one_frame() {
    let w = World::new();
    // Independent review keys can be prepared before either reaches the writer.
    let left = w.plan(1);
    let right = w.plan(2);
    w.vote(&left);
    let a = w.stage(1, &left);
    w.vote(&right);
    let b = w.stage(2, &right);
    let before = w.home.last_lsn();
    let barrier = std::sync::Barrier::new(2);
    let run = |stage| {
        barrier.wait();
        w.publish(stage).is_ok()
    };
    let (x, y) = std::thread::scope(|s| {
        let other = s.spawn(|| run(a));
        let y = run(b);
        (other.join().unwrap(), y)
    });
    assert_ne!(x, y);
    assert_eq!(w.home.last_lsn().get(), before.get() + 1);
    for (k, p, ok) in [(1, &left, x), (2, &right, y)] {
        assert_eq!(matches!(w.claim(k, p), SignedLookup::Published(..)), ok);
    }
}
