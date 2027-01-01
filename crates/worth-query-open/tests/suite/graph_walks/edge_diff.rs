//! Changes to disclosed adjacency, independent of endpoint row edits.

use worth_query_decl::EntityRef;
use worth_query_host::{EdgeChange, EdgeChangeKind, GrantTarget};
use worth_query_ops::OpsReadExt;
use EdgeChangeKind::{Added, Removed};

use super::super::fixture::SCOPE;
use super::program::{
    act, graph_home, InsertNodes, MoveNodeScope, Node, RelateHiddenDiff, RelateLink, RetargetLink,
    RewireBridge, SeedHiddenDiffNodes, SeedIdentifiedBridge, SeedTwoLinked, SetBridgeSpan, HIDDEN,
};

fn link(from: EntityRef<Node>, to: EntityRef<Node>, kind: EdgeChangeKind) -> EdgeChange {
    EdgeChange {
        relation: "graph.link",
        from: from.id(),
        to: to.id(),
        kind,
    }
}

#[test]
fn edge_only_retargets_follow_undo_redo_and_divergent_branches() {
    let (_home, editor, _) = graph_home();
    let mut v = act(
        &editor,
        InsertNodes {
            scope: SCOPE,
            count: 4,
        },
    );
    v.sort_by_key(|node| node.id());
    let (source, first, second, third) = (v[0], v[1], v[2], v[3]);
    let empty = editor.pin().unwrap();
    act(
        &editor,
        RelateLink {
            from: source,
            to: first,
        },
    );
    let base = editor.pin().unwrap();
    assert_eq!(
        base.edge_diff_from(&empty).unwrap(),
        [link(source, first, Added)]
    );
    let fork = editor.branches().create("other").unwrap();
    let retarget = |to| {
        act(
            &editor,
            RetargetLink {
                source,
                old: first,
                new: to,
            },
        )
    };
    retarget(second);
    let main = editor.pin().unwrap();
    assert!(main.diff_from(&base).unwrap().is_empty());
    let forward = [link(source, first, Removed), link(source, second, Added)];
    assert_eq!(main.edge_diff_from(&base).unwrap(), forward);
    let before = editor.at(base.commit()).unwrap();
    let after = editor.at(main.commit()).unwrap();
    let changes = after.diff(&before).unwrap();
    assert!(changes.rows.is_empty());
    assert_eq!(changes.edges, forward);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    let undone = editor.pin().unwrap();
    assert_eq!(
        undone.edge_diff_from(&main).unwrap(),
        [link(source, first, Added), link(source, second, Removed)]
    );
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        editor.pin().unwrap().edge_diff_from(&undone).unwrap(),
        forward
    );
    editor.branches().switch(fork).unwrap();
    retarget(third);
    let other = editor.pin().unwrap();
    assert!(other.diff_from(&main).unwrap().is_empty());
    assert_eq!(
        other.edge_diff_from(&main).unwrap(),
        [link(source, second, Removed), link(source, third, Added)]
    );
}

#[test]
fn identified_edges_track_both_endpoints_but_ignore_payload_edits() {
    let (_home, editor, _) = graph_home();
    let (v, id) = editor.act_ephemeral(SeedIdentifiedBridge {}).unwrap();
    let before = editor.pin().unwrap();
    act(
        &editor,
        SetBridgeSpan {
            id: super::program::BridgeHandle(id.id()),
            span: 2,
        },
    );
    let edited = editor.pin().unwrap();
    assert!(edited.edge_diff_from(&before).unwrap().is_empty());
    act(
        &editor,
        RewireBridge {
            id: super::program::BridgeHandle(id.id()),
            from: v[2],
            to: v[3],
        },
    );
    let after = editor.pin().unwrap();
    let bridge = |i: usize, kind| EdgeChange {
        relation: "graph.bridge",
        from: v[i].id(),
        to: v[i + 1].id(),
        kind,
    };
    assert_eq!(
        after.edge_diff_from(&edited).unwrap(),
        [bridge(0, Removed), bridge(2, Added)]
    );
}

#[test]
fn hidden_ends_and_hidden_identified_rows_are_absent_in_both_directions() {
    let observe = |crowded| {
        let (_home, editor, reader) = graph_home();
        let (v, h) = act(&editor, SeedHiddenDiffNodes {});
        let before = reader.pin().unwrap();
        let full = editor.pin().unwrap();
        if crowded {
            act(
                &editor,
                RelateHiddenDiff {
                    v0: v[0],
                    v1: v[1],
                    h0: h[0],
                },
            );
            assert_eq!(
                editor.pin().unwrap().edge_diff_from(&full).unwrap().len(),
                3
            );
        }
        let after = reader.pin().unwrap();
        (
            after.edge_diff_from(&before).unwrap(),
            before.edge_diff_from(&after).unwrap(),
        )
    };
    let quiet = observe(false);
    assert_eq!(quiet, (vec![], vec![]));
    assert_eq!(observe(true), quiet);
}

#[test]
fn an_unchanged_link_follows_endpoint_placement_and_current_rights() {
    let (home, editor, reader) = graph_home();
    let v = act(&editor, SeedTwoLinked {});
    let before = reader.pin().unwrap();
    act(
        &editor,
        MoveNodeScope {
            node: v[1],
            scope: HIDDEN,
        },
    );
    let after = reader.pin().unwrap();
    assert_eq!(
        after.edge_diff_from(&before).unwrap(),
        [link(v[0], v[1], Removed)]
    );
    assert_eq!(
        before.edge_diff_from(&after).unwrap(),
        [link(v[0], v[1], Added)]
    );
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"reader"),
        )
    })
    .unwrap();
    assert!(after.edge_diff_from(&before).unwrap().is_empty());
}
