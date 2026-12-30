//! A plain snapshot read answers from a durable memo it may not write.

use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::cell::Cell;

use worth_query_host::{Acted, Confined, RamDisk, RamMedia, Reading, Run, Work};

use crate::suite::fixture::{config, open_on, part, principal, Cad, Edit, Part, PartCount, EDITOR};

#[test]
fn a_plain_read_after_reopen_reuses_a_durable_memo_until_its_rows_move() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let (id, _) = editor
        .act::<Edit, _>(Run::Fresh, who, None, |w| w.insert(part("p", 5, 0)))
        .and_then(Acted::executed)
        .unwrap();
    let rows = [id.id()];
    let reading = Reading::for_rows(b"x", &rows);
    let runs = Cell::new(0);
    let x = |reads: &Confined<'_, Cad>, _: &Work| {
        runs.set(runs.get() + 1);
        Ok(reads.view(id)?.x as u64)
    };
    let pin = editor.pin().unwrap();
    let saved = home.save::<PartCount>(&pin, reading, x);
    assert_eq!((saved.unwrap(), runs.take()), (5, 1));
    drop((pin, editor));
    home.close().unwrap();
    drop(home);

    let home = open_on(RamMedia::new(&disk), config());
    let editor = home.session(who).unwrap();
    let read = || {
        let writes = home.media_counters().writes;
        let answer = editor.pin().unwrap().ask_once::<PartCount>(reading, x);
        assert_eq!(home.media_counters().writes, writes);
        (answer.unwrap(), runs.take())
    };
    assert_eq!(read(), (5, 0));
    assert_eq!(read(), (5, 0));
    let stats = home.memo_stats().unwrap();
    assert_eq!((stats.hits, stats.misses, stats.resident), (2, 0, 1));
    editor
        .act::<Edit, _>(Run::Fresh, who, None, |w| w.set(id, Part::X, 6))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(read(), (6, 1));
    assert_eq!(read(), (6, 0));
}
