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
        let seeded = edit(
            &writer,
            vec![TreeOp::SeedHiddenPrivate {
                scope_raw: DENIED.get(),
                parent: items.parent,
                owner: items.owner,
            }],
        );
        (seeded.containers[0], seeded.children[0])
    });
    check();
    if let Some((item, child)) = hidden {
        edit(
            &writer,
            vec![
                TreeOp::SetContainerSize {
                    container: item,
                    size: 5,
                },
                TreeOp::SetChildValue { child, value: 4 },
                TreeOp::InsertChild {
                    scope_raw: Some(DENIED.get()),
                    owner: items.owner,
                    value: 5,
                },
            ],
        );
    }
    check();
    if let Some((item, child)) = hidden {
        edit(
            &writer,
            vec![
                TreeOp::MoveContainerScope {
                    container: item,
                    scope_raw: APART.get(),
                },
                TreeOp::MoveChildScope {
                    child,
                    scope_raw: APART.get(),
                },
            ],
        );
    }
    check();
    if let Some((_, child)) = hidden {
        // Moving across the reader's boundary must invalidate the same memo.
        edit(
            &writer,
            vec![TreeOp::MoveChildScope {
                child,
                scope_raw: crate::suite::fixture::SCOPE.get(),
            }],
        );
        let shown = report(&home, &reader, items.view);
        assert_eq!(shown, (vec![11, 12, 14, 21, 22, 24], 1));
        edit(
            &writer,
            vec![TreeOp::MoveChildScope {
                child,
                scope_raw: DENIED.get(),
            }],
        );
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
        let target = edit(
            &writer,
            vec![TreeOp::InsertContainer {
                scope_raw: Some(DENIED.get()),
                size: 2,
            }],
        )
        .containers[0];
        if !exists {
            edit(&writer, vec![TreeOp::DeleteContainer { container: target }]);
        }
        let view = edit(&writer, vec![TreeOp::SeedSubstitutedView { target }]).views[0];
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
