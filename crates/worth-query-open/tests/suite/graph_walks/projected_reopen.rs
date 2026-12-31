use super::super::fixture::{config, observed, principal, text, Memo, EDITOR};
use super::program::{edit, nodes, walked, Graph, LabelLength, Link, Node};
use crate::suite::one_job::{AskOnce, SaveOnce};
use worth_query_decl::ScopeKey;
use worth_query_host::Home;
use worth_query_open::{RamDisk, RamMedia};

#[test]
fn a_strict_subset_batch_projection_survives_reopen() {
    let disk = RamDisk::new();
    let open = || {
        let home = worth_query_open::HomeBuilder::<Graph>::new(RamMedia::new(&disk), config());
        walked(home).open().unwrap().0
    };
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let rows = edit(&editor, |w| {
        let mut v = nodes(w, ScopeKey::DEFAULT, 4)?;
        // Keep the prefix fixed as later targets enter the batch.
        v[1..].sort_by_key(|id| id.id());
        w.relate::<Link>(v[0], v[1])?;
        Ok(v)
    });
    let read = |home: &Home<Graph>, save: bool| {
        observed(home, || {
            let pin = home.session(who).unwrap().pin().unwrap();
            if save {
                home.save::<LabelLength>(&pin, rows[0])
            } else {
                pin.once::<LabelLength>(rows[0])
            }
            .unwrap()
        })
    };
    assert_eq!(read(&home, true), (2, Memo::Produced));
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    assert_eq!(read(&home, false), (2, Memo::Reused));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );
    let editor = home.session(who).unwrap();
    edit(&editor, |w| w.set(rows[1], Node::WEIGHT, 42));
    assert_eq!(read(&home, false), (2, Memo::Reused));
    edit(&editor, |w| w.relate::<Link>(rows[0], rows[2]));
    assert_eq!(read(&home, false), (3, Memo::Produced));
    edit(&editor, |w| w.relate::<Link>(rows[0], rows[3]));
    assert_eq!(read(&home, false), (3, Memo::Reused));
    edit(&home.session(who).unwrap(), |w| {
        w.set(rows[1], Node::LABEL, text("updated"))
    });
    assert_eq!(read(&home, false), (8, Memo::Produced));
    assert_eq!(read(&home, false), (8, Memo::Reused));
}
