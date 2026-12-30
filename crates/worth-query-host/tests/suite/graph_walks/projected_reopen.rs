use super::super::fixture::{config, observed, principal, text, Memo, EDITOR};
use super::batch::Label;
use super::program::{edit, nodes, Graph, LabelLength, Link, Node};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::WorthRelation;
use worth_query_host::{Home, RamDisk, RamMedia, Reading, ScopeKey, Work};

#[test]
fn a_strict_subset_batch_projection_survives_reopen() {
    let disk = RamDisk::new();
    let open = || {
        Home::<Graph>::open(RamMedia::new(&disk), config())
            .unwrap()
            .0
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
    let owners = [rows[0].id()];
    let reading = Reading::for_relation_owners(Link::RELATION, &owners);
    let read = |home: &Home<Graph>, save: bool| {
        observed(home, || {
            let pin = home.session(who).unwrap().pin().unwrap();
            let produce = |reads: &worth_query_host::Confined<'_, Graph>, _: &Work| {
                let batch = reads.neighbors_many::<Link, Label>(&rows[..1], 1)?;
                Ok(batch.target(rows[1]).unwrap().label.as_str().len() as u64
                    + u64::from(batch.truncated()))
            };
            if save {
                home.save::<LabelLength>(&pin, reading, produce)
            } else {
                pin.ask_once::<LabelLength>(reading, produce)
            }
            .unwrap()
        })
    };
    assert_eq!(read(&home, true), (2, Memo::Produced));
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open();
    let writes = home.media_counters().writes;
    assert_eq!(read(&home, false), (2, Memo::Reused));
    assert_eq!(home.media_counters().writes, writes);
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
