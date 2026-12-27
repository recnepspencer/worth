//! A retired root can still have a recorded holder on one branch when
//! the other branch has consumed it. Authored links distinguish the two.
use super::*;

fn retired() -> (World, History) {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let root = current(&w.s).remove(0);
    w.mode(0).unwrap();
    (w, root)
}

fn consume(w: &World) {
    for mode in [1, 2, 0] {
        w.mode(mode).unwrap();
    }
}

#[test]
fn a_merge_preserves_the_renewed_holder_and_its_authored_links() {
    for strict in [false, true] {
        let (w, original) = retired();
        let source = w.fork();
        consume(&w);
        w.mode(1).unwrap();
        let renewed = current(&w.s).remove(0);
        assert_ne!(renewed.name, original.name);
        assert_ne!(renewed.entity, original.entity);
        let id = renewed.entity;
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.relate::<Note>(w.manifest, id)
        })
        .and_then(Acted::executed)
        .unwrap();
        if strict {
            w.reserve(id);
        }
        let b = w.s.branches();
        b.switch(MAIN).unwrap();
        w.price(72);
        let review = b.preview_merge(source, None).unwrap();
        assert!(!review.fast_forward());
        let choices = review.resolutions();
        let shown = review
            .with_candidate(&choices, |v| {
                Ok((
                    histories(v)?,
                    v.edge::<Note>(w.manifest, id)?,
                    v.edge::<Reserved>(w.manifest, id)?,
                ))
            })
            .unwrap();
        assert_eq!(shown, (vec![renewed], true, strict));
        b.merge_branch(source, Some(&choices), Some(review.digest()), None)
            .unwrap();
        let landed = w.s.pin().unwrap();
        assert_eq!(histories(&landed).unwrap(), shown.0);
        assert!(landed.edge::<Note>(w.manifest, id).unwrap());
        assert_eq!(landed.edge::<Reserved>(w.manifest, id).unwrap(), strict);
        assert_eq!(landed.row(w.manifest).unwrap().item, strict.then_some(id));
        assert_eq!(landed.row(id).unwrap().price, 72);
    }
}

#[test]
fn picking_only_the_recreation_restores_the_unconsumed_target_holder() {
    for earlier in [false, true] {
        let (w, mut original) = retired();
        if earlier {
            consume(&w);
            w.mode(1).unwrap();
            original = current(&w.s).remove(0);
            w.mode(0).unwrap();
        }
        w.fork();
        consume(&w);
        w.mode(1).unwrap();
        let pick = w.s.pin().unwrap().commit();
        assert_ne!(current(&w.s)[0].name, original.name);
        let b = w.s.branches();
        b.switch(MAIN).unwrap();
        b.cherry_pick(pick).unwrap();
        assert_eq!(current(&w.s), [original]);
    }
}

#[test]
fn a_source_cannot_reuse_the_holder_of_a_root_consumed_on_the_target() {
    let (w, original) = retired();
    let source = w.fork();
    w.mode(1).unwrap();
    assert_eq!(current(&w.s), [original]);
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    consume(&w);
    let before = w.s.pin().unwrap().commit();
    let preview = b.preview_merge(source, None).map(drop);
    let merge = b.merge_branch(source, None, None, None).map(drop);
    for result in [preview, merge] {
        assert!(
            matches!(
                result, Err(Error::Relational(ref cause))
                if matches!(**cause, worth_relational::Error::Naming("divergent emitted lineage"))
            ),
            "{result:?}"
        );
    }
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert!(current(&w.s).is_empty());
}
