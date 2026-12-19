//! A reading's footprint is fixed by the constructor that made it. A row
//! reading is moved only by an edit of a row it names; a whole-table
//! reading of the same table by an edit of any of its rows. No later call
//! narrows a whole-table reading to rows.

use worth_query_host::{Acted, Reading, Run};

use super::fixture::{editor_home, observed, part, Edit, Memo, Part, PartCount};

#[test]
fn an_edit_outside_the_named_rows_moves_only_the_whole_table_reading() {
    let (home, editor) = editor_home();
    let ([named, other], _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            Ok([
                w.insert(part("named", 1, 0))?,
                w.insert(part("other", 2, 0))?,
            ])
        })
        .and_then(Acted::executed)
        .unwrap();
    let rows = [named.id()];
    let read = |reading: Reading<'_>| {
        let pin = editor.pin().unwrap();
        observed(&home, || {
            pin.produce::<PartCount>(reading, |reads| Ok(reads.view(named)?.x as u64))
                .unwrap()
        })
    };
    let tracked = || read(Reading::for_rows(b"rows", &rows));
    let whole = || read(Reading::whole_tables(b"table"));
    assert_eq!(
        (tracked(), whole()),
        ((1, Memo::Produced), (1, Memo::Produced))
    );
    let edit = |id, x| {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.set(id, Part::X, x)
            })
            .and_then(Acted::executed)
            .unwrap();
    };
    edit(other, 9);
    assert_eq!(
        (tracked(), whole()),
        ((1, Memo::Reused), (1, Memo::Produced))
    );
    edit(named, 5);
    assert_eq!(
        (tracked(), whole()),
        ((5, Memo::Produced), (5, Memo::Produced))
    );
}

#[test]
fn a_whole_table_reading_cannot_be_renamed_back_or_narrowed_to_rows() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/whole_table_rows.rs");
}
