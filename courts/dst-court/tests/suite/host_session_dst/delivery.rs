//! Capacity-one change delivery. The independent oracle counts visible
//! publications since the last drain and authority moves separately.
//! Revocation never rearms a subscriber or erases its unread cursor.
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use worth_query_ops::OpsSessionExt;

use dst_court::{Matrix, Rng};
use worth_query_decl::{Ability, Rights, Timestamp};
use worth_query_host::{Acted, Frame, Grant, GrantTarget, Run};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::program::{configured, SetLedgerAmount, HOME, SCOPE};
use super::{run_matrix, world::setup};

#[test]
fn interrupted_streams_rearm_on_resync() {
    let matrix = Matrix::new("interrupted_streams_rearm_on_resync", 64, 24);
    run_matrix(&matrix, |seed, steps, trace| {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let config = HomeConfig::new(HOME, clock, CursorKey::new([9; 32]))
            .birth_key(crate::suite::birth_key())
            .delivery(worth_query_open::DeliveryPolicy {
                live_capacity: NonZeroUsize::MIN,
                ..Default::default()
            });
        let (home, _) = configured(RamMedia::new(&RamDisk::new()), config)
            .open()
            .expect("open");
        let ids = setup(&home);
        let editor = home.session(ids.editor).expect("writer");
        let alice = home.session(ids.alice).expect("reader");
        let target = GrantTarget::Scope(SCOPE);
        let id = worth_query_host::grant_named(b"ledger read");
        let grant = Grant::allow(id, ids.alice, Rights::of(&[Ability::Read]), target);
        let calls = Arc::new(AtomicUsize::new(0));
        let open = || {
            let stream = alice.changes().expect("open stream");
            let count = calls.clone();
            stream
                .on_dirty(move || {
                    count.fetch_add(1, SeqCst);
                })
                .expect("register");
            stream
        };
        let mut stream = open();
        let mut rng = Rng::new(seed);
        let (mut visible, mut expected, mut unread, mut interrupts) = (false, 0, 0_u64, 0_u64);
        for step in 0..steps {
            match rng.below(8) {
                0 => {
                    trace.op(step, "close and reopen");
                    drop(stream);
                    stream = open();
                    (unread, interrupts) = (0, 0);
                }
                1 | 2 => {
                    trace.op(step, if visible { "revoke" } else { "grant" });
                    if visible {
                        home.govern(|tx| tx.revoke(target, id))
                            .map(|_| ())
                            .expect("revoke");
                    } else {
                        home.govern(|tx| tx.grant(&grant))
                            .map(|_| ())
                            .expect("grant");
                    }
                    visible = !visible;
                    expected += 1;
                    interrupts += 1;
                }
                3 | 4 => {
                    trace.op(step, "drain");
                    let frame = stream.poll().expect("poll");
                    let missed = interrupts + unread.saturating_sub(1);
                    if missed > 0 {
                        assert_eq!(frame, Frame::Reset(missed));
                    } else if unread == 0 {
                        assert_eq!(frame, Frame::Quiet);
                    } else {
                        let Frame::Delta(rows) = frame else {
                            panic!("expected one visible edit")
                        };
                        assert_eq!(rows.len(), 1);
                        assert_eq!(rows[0].entity, ids.ledger.id());
                    }
                    (unread, interrupts) = (0, 0);
                }
                _ => {
                    trace.op(step, "publish");
                    let amount = i64::try_from(step + 1).expect("small step");
                    editor
                        .act(Run::fresh(SetLedgerAmount {
                            ledger: ids.ledger,
                            amount,
                        }))
                        .and_then(Acted::executed)
                        .expect("edit");
                    if visible {
                        expected += usize::from(unread == 0);
                        unread += 1;
                    }
                }
            }
            assert_eq!(calls.load(SeqCst), expected);
        }
    });
}
