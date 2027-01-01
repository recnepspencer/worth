//! Replay public observations, including the crash between publishing
//! a family and acknowledging the dispatch, through RecoveryTrace.
use super::*;
use crate::suite::{webhook_world, world};
use std::time::Duration;
use worth_jobs::JobStatus;
use worth_query_host::MAIN;

#[derive(Default)]
struct Trace(Vec<String>);

impl Trace {
    fn step(&mut self, op: &str, seq: usize, seen: usize) {
        self.0.push(format!(
            r##"    {{"trace":{{"op":"{op}","seq":{{"#bigint":"{seq}"}},"seen":{{"#bigint":"{seen}"}}}}}}"##
        ));
    }

    fn check(self) -> Test {
        let produced = format!("{{\n  \"#meta\": {{\"format\":\"ITF\"}},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n", self.0.join(",\n"));
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../proofs/quint/jobs/job_recovery.itf.json"
        );
        if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
            std::fs::write(path, produced)?;
        } else {
            assert_eq!(
                produced,
                include_str!("../../../../../proofs/quint/jobs/job_recovery.itf.json")
                    .replace("\r\n", "\n")
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Pending,
    Running,
    Part,
    Committed,
}

fn recover(trace: &mut Trace, cut: Cut) -> Test {
    let s = Staging::new()?;
    let (owner, job) = s.w.ask::<Solve>(
        grid(&[1]),
        JobOptions {
            deadline: None,
            authority: s.w.workload(),
            timeout: LEASE,
            max_attempts: 3,
        },
    )?;
    assert_eq!(s.status(job)?, JobStatus::Pending);
    trace.step("ask", 0, solved(&s.session(s.w.people.reader)?)?.len());
    let mut old = None;
    if cut != Cut::Pending {
        let (mut worker, leases) = s.worker::<Solve>()?;
        worker.drain_due()?;
        let lease = leases.try_recv()?;
        let token = s.w.jobs.verify(&lease)?;
        assert_eq!(token.job(), job);
        trace.step("dispatch", 0, usize::try_from(token.attempt())?);
        if matches!(cut, Cut::Part | Cut::Committed) {
            // Distinct bytes prevent deduplication from hiding an orphan.
            let packed = if cut == Cut::Part {
                Parts::<Field>::pack(&[(1, Body::new(999u64.to_le_bytes())?)])?
            } else {
                wire(&[1])?
            };
            let (upload, _) = s.w.jobs.upload::<Solve>(&token, &packed)?;
            let pin = s.session(s.w.people.reader)?.pin()?;
            trace.step("part", 0, pin.query(Tiles)?.rows().len());
            if cut == Cut::Committed {
                assert_eq!(publish(&s, token, vec![upload])?, owner);
                trace.step("commit", 0, solved(&s.session(s.w.people.reader)?)?.len());
            }
        }
        old = Some(lease);
    }
    let s = s.reopen()?;
    trace.step("crash", 0, solved(&s.session(s.w.people.reader)?)?.len());
    if let Some(lease) = old {
        let attempt = s.w.jobs.verify(&lease);
        trace.step("late", 0, usize::from(attempt.is_ok()));
        assert!(matches!(attempt, Err(Error::LeaseRefused)));
    }
    let (mut worker, leases) = s.worker::<Solve>()?;
    if cut == Cut::Committed {
        s.w.pump(&mut worker, LEASE + Duration::from_secs(62))?;
        assert_eq!(s.status(job)?, JobStatus::Completed { attempt: 1 });
        trace.step("dispatch", 0, leases.try_iter().count());
    } else {
        if cut == Cut::Pending {
            worker.drain_due()?;
        } else {
            s.w.pump_to_retry(&mut worker, job, LEASE + Duration::from_secs(62))?;
        }
        let sent: Vec<_> = leases.try_iter().collect();
        trace.step("dispatch", 0, sent.len());
        let [lease] = sent.as_slice() else {
            return Err("expected one replacement".into());
        };
        let token = s.w.jobs.verify(lease)?;
        assert_eq!(token.job(), job);
        let (upload, _) = s.w.jobs.upload::<Solve>(&token, &wire(&[1])?)?;
        trace.step(
            "part",
            0,
            s.session(s.w.people.reader)?
                .pin()?
                .query(Tiles)?
                .rows()
                .len(),
        );
        assert_eq!(publish(&s, token, vec![upload])?, owner);
        trace.step("commit", 0, solved(&s.session(s.w.people.reader)?)?.len());
    }
    let reader = s.session(s.w.people.reader)?;
    let pin = reader.pin()?;
    assert_eq!(solved(&reader)?, [owner]);
    assert_eq!(pin.query(Tiles)?.rows().len(), 1);
    assert_eq!(pin.part::<Tile>(owner, 1)?.as_bytes(), 101u64.to_le_bytes());
    require_family(&pin, owner)?;
    drop(pin);
    // A worker drain can sweep the abandoned upload before this explicit
    // pass. Count the actual survivors and check the single published tile.
    let storage = worth_query_ops::OpsHome::new(&s.w.home);
    storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)?;
    assert_eq!(storage.scrub_step(8)?.chunks_checked, 1);
    assert_eq!(
        storage
            .reclaim_within_budget(ReclaimLimits::UNBOUNDED)?
            .chunks_removed,
        0
    );
    require_family(&reader.pin()?, owner)?;
    Ok(())
}

#[test]
fn recovery_and_ordered_delivery_match_the_protocol() -> Test {
    let mut trace = Trace::default();
    trace.step("start", 0, 0);
    for cut in [Cut::Pending, Cut::Running, Cut::Part, Cut::Committed] {
        recover(&mut trace, cut)?;
    }
    let s = Staging::new()?;
    let job = crate::suite::staging_world::request::<world::Render>(&s, MAIN, s.w.workload())?;
    trace.step("ask", 0, s.w.renderings()?);
    let ana = s.session(s.w.people.ana)?;
    ana.history().undo(&ana.branch_head()?)?;
    assert_eq!(s.status(job)?, JobStatus::RefusedAuthority { attempt: 0 });
    trace.step("undo", 0, s.w.renderings()?);
    let (mut worker, rx) = s.worker::<world::Render>()?;
    worker.drain_due()?;
    trace.step("dispatch", 0, rx.try_iter().count());
    use crate::suite::answers::{direct, Meanwhile};
    let late = direct(Meanwhile::ThereAndBack)?;
    trace.step("ask", 0, 0);
    trace.step("dispatch", 0, 1);
    trace.step("reask", 0, 0);
    trace.step("dispatch", 0, 1);
    trace.step("late", 0, usize::from(late));
    let inbox = webhook_world::World::new()?;
    let mount = inbox.billing(inbox.hmac(webhook_world::SECRET, None)?)?;
    for (index, seq) in [1, 3, 3, 2, 4].into_iter().enumerate() {
        let body = webhook_world::paid(1, seq)?;
        // Distinct delivery ids force the duplicate through the sequence fence.
        let header = webhook_world::signed(
            webhook_world::SECRET,
            &format!("event{index}"),
            inbox.seconds()?,
            &body,
        )?;
        let receipt = mount.receive(&header, &body)?;
        mount.admit(receipt.key)?;
        trace.step("webhook", usize::try_from(seq)?, inbox.payments()?.len());
    }
    assert_eq!(inbox.payments()?, [(1, 1), (1, 3), (1, 4)]);
    trace.check()
}

#[test]
fn speculative_job_ask_never_reaches_a_worker() -> Test {
    let s = Staging::new()?;
    let ana = s.session(s.w.people.ana)?;
    let quote = world::quoted(&ana, Quote::of(1))?;
    let gesture = ana.begin_gesture()?;
    let plan = gesture.plan(world::RequestJob {
        quote,
        kind: world::DeskJobKind::Render,
        authority: world::DeskAuthority::from_authority(s.w.workload())?,
        timeout_secs: LEASE.as_secs(),
        timeout_nanos: 0,
        deadline: None,
        max_attempts: 3,
    })?;
    let result = gesture.execute_checked(&plan, None, |_| Ok::<(), Error>(()));
    assert!(matches!(result, Err(Error::Home(ref e)) if e.code() == "HOST_SPECULATIVE_EFFECT"));
    let (mut worker, rx) = s.worker::<world::Render>()?;
    worker.drain_due()?;
    assert!(rx.try_recv().is_err());
    Ok(())
}
