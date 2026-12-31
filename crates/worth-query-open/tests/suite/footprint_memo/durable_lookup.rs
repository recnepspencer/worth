//! A plain snapshot read answers from a durable memo it may not write.

use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_host::{Acted, Run};
use worth_query_open::{RamDisk, RamMedia};

use crate::suite::fixture::{config, open_on, principal, Cad, Count, PartCount, EDITOR};

#[test]
fn a_plain_read_after_reopen_reuses_a_durable_memo_until_its_rows_move() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let (id, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("p"),
            x: 5,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    let saved = runs::<Cad, PartCount, _>(&home, &pin, || {
        home.save::<PartCount>(&pin, Count::X(id)).unwrap()
    });
    assert_eq!(saved, (5, 1));
    drop((pin, editor));
    home.close().unwrap();
    drop(home);

    let home = open_on(RamMedia::new(&disk), config());
    let editor = home.session(who).unwrap();
    let read = || {
        let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
        let pin = editor.pin().unwrap();
        let answer =
            runs::<Cad, PartCount, _>(&home, &pin, || pin.once::<PartCount>(Count::X(id)).unwrap());
        assert_eq!(
            worth_query_ops::OpsHome::new(&home).media_counters().writes,
            writes
        );
        answer
    };
    assert_eq!(read(), (5, 0));
    assert_eq!(read(), (5, 0));
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    assert_eq!((stats.hits, stats.misses, stats.resident), (2, 0, 1));
    editor
        .act(Run::fresh(crate::suite::fixture::SetPartX {
            part: id,
            x: 6,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read(), (6, 1));
    assert_eq!(read(), (6, 0));
}
