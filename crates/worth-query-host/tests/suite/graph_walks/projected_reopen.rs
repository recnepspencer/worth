use super::super::fixture::{config, observed, principal, text, Memo, EDITOR};
use super::batch::Label;
use super::program::{edit, nodes, Graph, LabelLength, Link, Node};
use worth_query_decl::WorthRelation;
use worth_query_host::{Home, RamDisk, RamMedia, Reading, ScopeKey};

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
        let v = nodes(w, ScopeKey::DEFAULT, 2)?;
        w.relate::<Link>(v[0], v[1])?;
        Ok(v)
    });
    let owners = [rows[0].id()];
    let reading = Reading::for_relation_owners(Link::RELATION, &owners);
    let read = |home: &Home<Graph>| {
        observed(home, || {
            let pin = home.session(who).unwrap().pin().unwrap();
            home.produce_persisted::<LabelLength>(&pin, reading, |reads| {
                let batch = reads.neighbors_many::<Link, Label>(&rows[..1], 1)?;
                Ok(batch.target(rows[1]).unwrap().label.as_str().len() as u64)
            })
            .unwrap()
        })
    };
    assert_eq!(read(&home), (2, Memo::Produced));
    drop(editor);
    home.close().unwrap();
    drop(home);
    let home = open();
    assert_eq!(read(&home), (2, Memo::Reused));
    edit(&home.session(who).unwrap(), |w| {
        w.set(rows[1], Node::LABEL, text("updated"))
    });
    assert_eq!(read(&home), (7, Memo::Produced));
    assert_eq!(read(&home), (7, Memo::Reused));
}
