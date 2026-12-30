//! What moves an answer is what its recipe read. One that viewed a row is
//! moved only by an edit of that row; one that counted the whole table by an
//! edit of any of its rows.

use crate::suite::one_job::AskOnce;
use worth_query_host::{Acted, Run};

use super::fixture::{editor_home, observed, part, Count, Edit, Memo, Part, PartCount};

#[test]
fn an_edit_of_another_row_moves_only_the_answer_that_read_the_table() {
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
    let read = |count: Count| {
        let pin = editor.pin().unwrap();
        observed(&home, || pin.once::<PartCount>(count).unwrap())
    };
    let tracked = || read(Count::X(named));
    let whole = || read(Count::All);
    assert_eq!(
        (tracked(), whole()),
        ((1, Memo::Produced), (2, Memo::Produced))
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
        ((1, Memo::Reused), (2, Memo::Produced))
    );
    edit(named, 5);
    assert_eq!(
        (tracked(), whole()),
        ((5, Memo::Produced), (2, Memo::Produced))
    );
}
