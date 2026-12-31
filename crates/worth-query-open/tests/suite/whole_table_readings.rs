//! What moves an answer is what its recipe read. One that viewed a row is
//! moved only by an edit of that row; one that counted the whole table by an
//! edit of any of its rows.

use crate::suite::one_job::AskOnce;
use worth_query_host::{Acted, Run};

use super::fixture::{editor_home, observed, text, CadOp, CadOps, Count, EditCad, Memo, PartCount};

#[test]
fn an_edit_of_another_row_moves_only_the_answer_that_read_the_table() {
    let (home, editor) = editor_home();
    let (res, _) = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("named"),
                        x: 1,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("other"),
                        x: 2,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let [named, other] = [res.parts[0], res.parts[1]];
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
            .act(Run::fresh(crate::suite::fixture::SetPartX { part: id, x }))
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
