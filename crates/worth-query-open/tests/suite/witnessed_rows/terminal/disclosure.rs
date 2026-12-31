use super::super::{APART, DENIED};
use super::*;
use crate::suite::one_job::{runs, AskOnce};
use worth_query_ops::OpsReadExt;

/// What `reader` is shown of `view`, and how often that ran.
fn report(home: &Home<Tree>, reader: &Session<Tree>, view: EntityRef<View>) -> (Vec<i64>, u64) {
    let pin = reader.pin().unwrap();
    runs::<_, Report, _>(home, &pin, || pin.once::<Report>(view).unwrap())
}

fn world(private: bool) -> (Vec<Vec<u8>>, u64) {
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
    let mut ran = 0;
    let mut pages = vec![];
    let mut check = || {
        let (values, again) = report(&home, &reader, items.view);
        ran += again;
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
        edit(&writer, |d| {
            d.move_scope(child, crate::suite::fixture::SCOPE)
        });
        let shown = report(&home, &reader, items.view);
        assert_eq!(shown, (vec![11, 12, 14, 21, 22, 24], 1));
        edit(&writer, |d| d.move_scope(child, DENIED));
        assert_eq!(report(&home, &reader, items.view).0, [11, 12, 21, 22]);
    }
    (pages, ran)
}

#[test]
fn private_terminals_and_children_change_neither_pages_nor_confined_work() {
    let public = world(false);
    assert_eq!(public.1, 1);
    assert_eq!(world(true), public);
}

#[test]
fn absent_and_hidden_substituted_terminals_have_identical_pages() {
    let world = |exists: bool| {
        let home = open(&RamDisk::new(), &Arc::default());
        let who = principal(&home, "writer", EDITOR);
        grant(&home, ("supplier", who), EDITOR, GrantTarget::Scope(DENIED));
        let writer = home.session(who).unwrap();
        let reader = home
            .session(principal(&home, "reader", &[Ability::Read]))
            .unwrap();
        let target = edit(&writer, |d| {
            d.in_scope(DENIED).insert(Container { size: 2 })
        });
        if !exists {
            edit(&writer, |d| d.delete(target));
        }
        let view = edit(&writer, |d| {
            let container = d.insert(Container { size: 1 })?;
            let root = d.insert(Root {
                container,
                substitute: Some(target),
            })?;
            d.insert(Step {
                container,
                offset: 5,
                cost: 0,
            })?;
            d.insert(View { root })
        });
        let page = |s: &Session<Tree>| {
            s.pin()
                .unwrap()
                .pairs::<Show>(worth_query_ops::PairQuery::Left(view))
                .unwrap()
                .complete()
                .map(|hits| {
                    hits.into_iter()
                        .flat_map(|hit| hit.1.decode().unwrap().offset.to_le_bytes())
                        .collect::<Vec<_>>()
                })
        };
        if exists {
            assert_eq!(page(&writer).unwrap(), 5_i64.to_le_bytes());
        }
        page(&reader).unwrap()
    };
    let hidden = world(true);
    assert!(hidden.is_empty());
    assert_eq!(world(false), hidden);
}
