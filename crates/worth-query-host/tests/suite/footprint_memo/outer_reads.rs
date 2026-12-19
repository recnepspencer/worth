//! Debug builds trap a producer that reads its outer pin instead of its
//! confined reads, on the plain and the persisted doors alike, and the
//! trap unwinds cleanly: the thread reads again, and the abandoned flight
//! leaves the reading to the next producer.

use std::panic::{catch_unwind, AssertUnwindSafe};

use worth_query_host::{Error, PinnedSnapshot, Reading};

use crate::suite::fixture::{editor_home, Cad, PartCount, PartsByName};

const TRAP: &str = "untracked PinnedSnapshot read in producer";

fn trapped(attempt: impl FnOnce() -> Result<u64, Error>) -> String {
    let unwound = catch_unwind(AssertUnwindSafe(attempt)).unwrap_err();
    (unwound.downcast_ref::<String>().cloned())
        .or_else(|| unwound.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

fn confined_count(pin: &PinnedSnapshot<Cad>, reading: Reading<'_>) -> u64 {
    pin.produce::<PartCount>(reading, |reads| {
        Ok(reads.query(PartsByName)?.rows().len() as u64)
    })
    .unwrap()
}

#[test]
fn a_plain_producer_traps_an_outer_read_and_recovers_after_unwinding() {
    let (_home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let reading = Reading::whole_tables(b"plain guard");
    let message = trapped(|| {
        pin.produce::<PartCount>(reading, |_| Ok(pin.query(PartsByName)?.rows().len() as u64))
    });
    assert!(message.contains(TRAP), "{message}");
    assert!(pin.query(PartsByName).unwrap().rows().is_empty());
    assert_eq!(confined_count(&pin, reading), 0);
}

#[test]
fn a_producer_nested_on_its_outer_pin_traps_before_it_can_cycle() {
    let (_home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let same = Reading::whole_tables(b"self");
    let message =
        trapped(|| pin.produce::<PartCount>(same, |_| pin.produce::<PartCount>(same, |_| Ok(1))));
    assert!(message.contains(TRAP), "{message}");
    assert_eq!(confined_count(&pin, same), 0);
}

#[test]
fn a_persisted_producer_traps_an_outer_read_and_recovers_after_unwinding() {
    let (home, editor) = editor_home();
    let pin = editor.pin().unwrap();
    let reading = Reading::whole_tables(b"guard");
    let message = trapped(|| {
        home.memo_writer()
            .produce_persisted::<PartCount>(&pin, reading, |_| {
                Ok(pin.query(PartsByName)?.rows().len() as u64)
            })
    });
    assert!(message.contains(TRAP), "{message}");
    assert!(pin.query(PartsByName).unwrap().rows().is_empty());
    let count = home.produce_persisted::<PartCount>(&pin, reading, |reads| {
        Ok(reads.query(PartsByName)?.rows().len() as u64)
    });
    assert_eq!(count.unwrap(), 0);
}
