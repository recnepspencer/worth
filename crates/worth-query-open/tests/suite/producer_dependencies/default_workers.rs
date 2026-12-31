//! Independent messages can settle together even without a workers override.
use super::{
    principal, Acted, Body, Edit, Mail, Mailbox, Message, Probe, RamDisk, RamMedia, References,
    Run, Total, EDITOR,
};
use crate::suite::fixture::{budget, clock, HOME};
use std::io::Write;
use std::num::NonZeroUsize;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use worth_query_host::SnapshotRead;
use worth_query_open::{CursorKey, ExecutionRequestPolicy, HomeConfig};
use worth_query_ops::CancellationSource;
use worth_query_ops::PinnedSnapshotOpsExt;

#[derive(Default)]
struct Overlap {
    // No arrival leaves until the first group is full. A timeout breaks
    // the rendezvous on a regression, never counts as evidence of overlap.
    arrivals: Mutex<usize>,
    full: Condvar,
}

impl Overlap {
    fn meet(&self, target: usize) {
        let mut count = self.arrivals.lock().unwrap();
        if *count >= target {
            return;
        }
        *count += 1;
        if *count == target {
            self.full.notify_all();
            return;
        }
        let (count, _) = self
            .full
            .wait_timeout_while(count, Duration::from_secs(20), |n| *n < target)
            .unwrap();
        assert!(
            *count >= target,
            "only {count} of {target} producers overlapped"
        );
    }
}

fn settle(config: HomeConfig, expected: ExecutionRequestPolicy) -> (Vec<Vec<u8>>, Vec<u8>) {
    let config = config.birth_key(crate::suite::fixture::paired_key());
    let target = match expected {
        ExecutionRequestPolicy::Serial => 1,
        ExecutionRequestPolicy::Automatic(n) => n.get().min(16),
    };
    let disk = RamDisk::new();
    let overlap = Arc::new(Overlap::default());
    let meeting = overlap.clone();
    let caller = std::thread::current().id();
    let home = worth_query_open::HomeBuilder::<Mail>::new(RamMedia::new(&disk), config)
        .bind_producer::<Body>(move |r, id| {
            if target == 1 {
                assert_eq!(std::thread::current().id(), caller);
            }
            meeting.meet(target);
            Ok(r.read_field(id, Message::SIZE)?.to_le_bytes().to_vec())
        })
        .bind_producer::<Total>(|r, id| Ok(u64::from(r.read_field(id, Message::SIZE)?)))
        .bind_producer::<References>(|_, _| Ok(0))
        .bind_recipe::<Probe>(|c, message| Ok(c.view(*message).map(|_| 1)?))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let session = home.session(who).unwrap();
    let (ids, _) = session
        .act(Run::fresh(who, Edit {}), |d, _| {
            let mailbox = d.insert(Mailbox { label: 1 })?;
            (1..=16)
                .map(|size| d.insert(Message { mailbox, size }))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap();
    let observed = *overlap.arrivals.lock().unwrap();
    let job = session
        .pin()
        .unwrap()
        .compute_job(budget(1, 1), CancellationSource::new().token())
        .unwrap();
    let policy = job.run(|ctx| Ok(ctx.work().policy())).unwrap().0;
    writeln!(
        std::io::stderr().lock(),
        "policy={policy:?} observed_concurrent={observed} required={target}"
    )
    .unwrap();
    assert_eq!(policy, expected);
    assert!(observed >= target);
    let pin = session.pin().unwrap();
    let bodies = ids
        .into_iter()
        .map(|id| pin.output::<Body>(id).unwrap().unwrap())
        .collect();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    (bodies, disk.contents("pages/slots.dat").unwrap())
}

#[test]
fn default_homes_overlap_independent_producers_and_match_serial_bytes() {
    let cursor = CursorKey::new([7; 32]);
    let host = ExecutionRequestPolicy::Automatic(
        std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
    );
    let serial = settle(
        HomeConfig::new(HOME, clock(), cursor.clone()).workers(ExecutionRequestPolicy::Serial),
        ExecutionRequestPolicy::Serial,
    );
    assert!(!serial.1.is_empty());
    let default = settle(HomeConfig::new(HOME, clock(), cursor.clone()), host);
    assert_eq!(default.0, serial.0);
    assert!(default.1 == serial.1);
    for preset in [
        HomeConfig::new(HOME, clock(), cursor.clone())
            .execution(worth_query_open::ExecutionProfile::desktop()),
        HomeConfig::new(HOME, clock(), cursor)
            .execution(worth_query_open::ExecutionProfile::server()),
    ] {
        assert_eq!(settle(preset, host).0, serial.0);
    }
}
