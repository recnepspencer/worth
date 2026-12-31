use super::super::fixture::{config, principal, text, EDITOR};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    SpatialBox, WorthBinaryValue, WorthEntity, WorthIndex, WorthQuery,
};
use worth_query_host::{Acted, Draft, Error, Frame, Home, Pace, Run, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsLiveExt;

#[derive(WorthEntity)]
#[worth(name = "town.site")]
pub struct Site {
    #[worth(merge = "additive_set")]
    tags: std::collections::BTreeSet<i64>,
    name: BoundedString<32>,
    height: i64,
    area: SpatialBox<3>,
}
#[derive(WorthIndex)]
#[worth(name = "town.sites", on = Site, spatial(area))]
pub struct Sites;
#[derive(WorthQuery)]
#[worth(name = "town.named", from = Site, public)]
pub struct Named {
    name: BoundedString<32>,
}
#[derive(WorthQuery)]
#[worth(name = "town.between", from = Site, public)]
pub struct Between {
    #[worth(on = height, cmp = ">=")]
    low: i64,
    #[worth(on = height, cmp = "<")]
    high: i64,
}
#[derive(WorthQuery)]
#[worth(name = "town.inside", from = Site, public, require_index)]
pub struct Inside {
    #[worth(overlaps)]
    area: SpatialBox<3>,
}
#[derive(WorthQuery)]
#[worth(name = "town.heights", from = Site, public)]
pub struct Heights {
    #[worth(on = height, cmp = "in")]
    heights: Vec<i64>,
}
#[derive(WorthQuery)]
#[worth(name = "town.tagged", from = Site, public)]
pub struct Tagged {
    tags: std::collections::BTreeSet<i64>,
}
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "town.op")]
#[repr(u8)]
pub enum TownOp {
    InsertSite {
        scope: Option<u64>,
        tags: std::collections::BTreeSet<i64>,
        name: BoundedString<32>,
        height: i64,
        area: SpatialBox<3>,
    } = 1,
    SetSiteHeight {
        row: EntityRef<Site>,
        height: i64,
    } = 2,
}

#[worth_query_host::action(name = "town.edit", writes(Site))]
pub fn edit(
    d: &mut Draft<'_, Town, Edit>,
    ops: worth_query_decl::BoundedVec<TownOp, 4096>,
) -> Result<Vec<EntityRef<Site>>, Error> {
    let mut ids = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            TownOp::InsertSite {
                scope,
                tags,
                name,
                height,
                area,
            } => {
                let site = Site {
                    tags,
                    name,
                    height,
                    area,
                };
                let id = match scope {
                    Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert(site)?,
                    None => d.insert(site)?,
                };
                ids.push(id);
            }
            TownOp::SetSiteHeight { row, height } => d.set(row, Site::HEIGHT, height)?,
        }
    }
    Ok(ids)
}
worth_program! {
    pub struct Town;
    name: "town",



    declare: [Sites, Site, Edit, Named, Between, Inside, Heights, Tagged],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn town() -> (Home<Town>, Session<Town>) {
    let home = worth_query_open::HomeBuilder::<Town>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor)
}
fn area(i: i32) -> SpatialBox<3> {
    SpatialBox::new([f64::from(i); 3], [f64::from(i) + 0.5; 3]).unwrap()
}
fn insert(editor: &Session<Town>) -> worth_query_decl::EntityRef<Site> {
    editor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![TownOp::InsertSite {
                scope: None,
                tags: [7, 8].into(),
                name: text("501"),
                height: 501,
                area: area(501),
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0[0]
}
fn one_hit<Q: worth_query_decl::lowering::WorthQuery<From = Site>>(query: impl Fn(i32) -> Q)
where
    Town: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Query, Q>,
{
    let (home, editor) = town();
    let mut pages: Vec<_> = (0..1000)
        .map(|i| {
            let mut page = editor.live(query(i), Pace::immediate()).unwrap();
            assert!(matches!(page.poll().unwrap(), Frame::Reset(_)));
            page
        })
        .collect();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .live_dispatch();
    insert(&editor);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .live_dispatch()
            .judged
            - before.judged,
        1
    );
    assert!(matches!(pages[501].poll().unwrap(), Frame::Delta(_)));
}
#[test]
fn only_one_of_a_thousand_text_keys_is_judged() {
    one_hit(|i| Named {
        name: text(&i.to_string()),
    });
}
#[test]
fn only_one_of_a_thousand_ranges_is_judged() {
    one_hit(|i| Between {
        low: i.into(),
        high: (i + 1).into(),
    });
}
#[test]
fn only_one_of_a_thousand_boxes_is_judged() {
    one_hit(|i| Inside { area: area(i) });
}

worth_program! {
    pub struct MissingIndex;
    name:"town",


    declare: [Site, Inside],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn opening_names_the_query_and_its_missing_spatial_index() {
    let Err(worth_query_runtime::ErrorInner::Declaration(error)) =
        worth_query_open::HomeBuilder::<MissingIndex>::new(
            RamMedia::new(&RamDisk::new()),
            config(),
        )
        .open()
        .map_err(worth_query_runtime::error_into_inner)
    else {
        panic!("expected an invalid declaration")
    };
    assert!(
        matches!(*error,worth_query_decl::Error::InvalidDeclaration{ref item,ref reason} if item=="town.inside" && reason.contains("spatial") && reason.contains("area"))
    );
}

fn hidden_world(position: i32) -> (super::super::fixture::Seen, worth_query_ops::LiveStats, u64) {
    use super::super::fixture::{grant, Held, Seen, VIEWER};
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };
    use worth_query_decl::ScopeKey;
    use worth_query_host::GrantTarget;
    let (home, editor) = town();
    let scope = ScopeKey::__from_raw_storage(5);
    grant(
        &home,
        ("office", editor.principal()),
        EDITOR,
        GrantTarget::Scope(scope),
    );
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let mut page = Held::new(
        viewer
            .live(Inside { area: area(501) }, Pace::immediate())
            .unwrap(),
    );
    let wakes = Arc::new(AtomicU64::new(0));
    let counter = wakes.clone();
    page.on_dirty(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    assert_eq!(page.poll(), Seen::Rows(0));
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .live_dispatch();
    editor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![
                TownOp::InsertSite {
                    scope: Some(scope.get()),
                    tags: [7, 8].into(),
                    name: text("hidden"),
                    height: 0,
                    area: area(position),
                },
                TownOp::InsertSite {
                    scope: None,
                    tags: [7, 8].into(),
                    name: text("visible"),
                    height: 0,
                    area: area(1),
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    // A hidden image cannot even select a destination for judgement.
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .live_dispatch(),
        before
    );
    (
        page.try_poll().unwrap(),
        page.stats(),
        wakes.load(Ordering::SeqCst),
    )
}

#[test]
fn a_hidden_box_neither_selects_a_window_nor_changes_visible_delivery() {
    let inside = hidden_world(501);
    assert_eq!(inside, hidden_world(2));
    assert_eq!(
        (inside.0, inside.2),
        (super::super::fixture::Seen::Quiet, 0)
    );
}

#[test]
fn changing_a_displayed_column_delivers_a_delta_inside_the_same_window() {
    let (_, editor) = town();
    let row = insert(&editor);
    let mut page = editor
        .live(Inside { area: area(501) }, Pace::immediate())
        .unwrap();
    assert!(matches!(page.poll().unwrap(),Frame::Reset(rows) if rows.rows().len()==1));
    editor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![TownOp::SetSiteHeight {
                row,
                height: 502,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(matches!(page.poll().unwrap(), Frame::Delta(_)));
}

#[test]
fn membership_keeps_sixty_four_disjoint_points_then_uses_one_inclusive_envelope() {
    use super::super::fixture::{Held, Seen};
    let (home, editor) = town();
    let mut pages = [64, 65].map(|count| {
        let heights = (0..count).rev().map(|i| 440 + 2 * i).collect();
        let mut page = Held::new(editor.live(Heights { heights }, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(0));
        page
    });
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .live_dispatch();
    let row = insert(&editor);
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .live_dispatch();
    assert_eq!(after.judged - before.judged, 1);
    for page in &mut pages {
        assert_eq!(page.poll(), Seen::Quiet);
    }
    for height in [440, 566] {
        let before = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .live_dispatch();
        editor
            .act(Run::fresh(Edit {
                ops: worth_query_decl::BoundedVec::new(vec![TownOp::SetSiteHeight { row, height }])
                    .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .live_dispatch()
                .judged
                - before.judged,
            2
        );
        for page in &mut pages {
            assert_eq!(page.poll(), Seen::Rows(1));
        }
    }
}

#[test]
fn set_equality_compares_the_whole_set_even_when_members_are_stored_separately() {
    use super::super::fixture::{Held, Seen};
    let (_, editor) = town();
    let query = Tagged {
        tags: [7, 8].into(),
    };
    let mut page = Held::new(editor.live(query, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(0));
    insert(&editor);
    assert_eq!(page.poll(), Seen::Rows(1));
}

#[test]
fn a_smaller_routing_limit_wakes_the_envelope_but_keeps_the_membership_filter() {
    use worth_query_open::QueryPolicy;
    for (routed_points, judged) in [(1, 1), (2, 0)] {
        let policy = QueryPolicy {
            routed_points,
            ..QueryPolicy::default()
        };
        let home = worth_query_open::HomeBuilder::<Town>::new(
            RamMedia::new(&RamDisk::new()),
            config().query_policy(policy),
        )
        .open()
        .unwrap()
        .0;
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let mut live = editor
            .live(
                Heights {
                    heights: vec![500, 502],
                },
                Pace::immediate(),
            )
            .unwrap();
        assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
        let before = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .live_dispatch();
        insert(&editor);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .live_dispatch()
                .judged
                - before.judged,
            judged
        );
        assert!(matches!(live.poll().unwrap(), Frame::Quiet));
    }
}
