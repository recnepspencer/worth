use super::super::{APART, DENIED};
use super::*;
use crate::suite::one_job::DemandOnce;

fn report(reader: &Session<Tree>, view: EntityRef<View>, runs: &mut usize) -> Vec<i64> {
    let pin = reader.pin().unwrap();
    let reading = Reading::whole_tables(b"view").with_queries();
    pin.ask_once::<Report>(reading, |reads, _| {
        *runs += 1;
        let mut values = vec![];
        for row in reads.pairs_of::<Show>(view)?.complete().unwrap() {
            let path = row.decode()?.path;
            for entry in reads.pairs_of::<List>(path)?.complete().unwrap() {
                values.push(entry.decode()?.value);
            }
        }
        values.sort();
        Ok(values)
    })
    .unwrap()
}

fn world(private: bool) -> (Vec<Vec<u8>>, usize) {
    let home = open(&RamDisk::new(), &Arc::default());
    let who = principal(&home, "writer", EDITOR);
    for (label, scope) in [("supplier", DENIED), ("other", APART)] {
        grant(&home, (label, who), EDITOR, GrantTarget::Scope(scope));
    }
    let writer = home.session(who).unwrap();
    let reader = home
        .session(principal(&home, "reader", &[Ability::Read]))
        .unwrap();
    let items = seed(&writer);
    let mut runs = 0;
    let mut pages = vec![];
    let mut check = || {
        let values = report(&reader, items.view, &mut runs);
        assert_eq!(values, [11, 12, 21, 22]);
        assert_eq!(values, super::values(&reader, items.view));
        pages.push(values.into_iter().flat_map(i64::to_le_bytes).collect());
    };
    check();
    let hidden = private.then(|| {
        edit(&writer, |d| {
            let item = d.in_scope(DENIED).insert(Container { size: 4 })?;
            // The step itself is visible. Only its terminal hides the refusal.
            let step = d.insert(Step {
                container: items.parent,
                offset: -1,
                cost: 0,
            })?;
            d.relate::<Inner>(step, item)?;
            let child = d.in_scope(DENIED).insert(Child {
                owner: items.owner,
                value: 9,
            })?;
            Ok((item, child))
        })
    });
    check();
    if let Some((item, child)) = hidden {
        edit(&writer, |d| {
            d.set(item, Container::SIZE, 5)?;
            d.set(child, Child::VALUE, 4)?;
            d.in_scope(DENIED).insert(Child {
                owner: items.owner,
                value: 5,
            })?;
            Ok(())
        });
    }
    check();
    if let Some((item, child)) = hidden {
        edit(&writer, |d| {
            d.move_scope(item, APART)?;
            d.move_scope(child, APART)
        });
    }
    check();
    if let Some((_, child)) = hidden {
        // Moving across the reader's boundary must invalidate the same memo.
        let mut extra = 0;
        edit(&writer, |d| {
            d.move_scope(child, crate::suite::fixture::SCOPE)
        });
        assert_eq!(
            report(&reader, items.view, &mut extra),
            [11, 12, 14, 21, 22, 24]
        );
        assert_eq!(extra, 1);
        edit(&writer, |d| d.move_scope(child, DENIED));
        assert_eq!(report(&reader, items.view, &mut extra), [11, 12, 21, 22]);
    }
    (pages, runs)
}

#[test]
fn private_terminals_and_children_change_neither_pages_nor_confined_work() {
    let public = world(false);
    assert_eq!(public.1, 1);
    assert_eq!(world(true), public);
}
