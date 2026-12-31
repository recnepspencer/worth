//! The drill-down shows only the pin's answers and this session's readers.

use worth_devtools::DevToolsDock;
use worth_query_decl::{lowering::FieldId, EntityId, EntityRef, PurposeId};
use worth_query_host::{Acted, Error, GrantTarget, Pace, Run, Session, MAIN};
use worth_query_ops::{
    CausalBudget, OpsLiveExt, OpsLiveGroupExt, OpsSessionExt, PinnedSnapshotOpsExt,
};

use super::fixture::{contractor, PUBLIC};
use super::inspection::{insert, trace, Detail, Row, Rows, Trace, Write};

const FULL: CausalBudget = CausalBudget {
    max_depth: 4,
    max_nodes: 5,
};

fn label(field: FieldId) -> String {
    if field == Row::X.id() {
        "input".into()
    } else if field == Row::Y.id() {
        "<middle>&\"'".into()
    } else if field == Row::Z.id() {
        "output".into()
    } else {
        "private detail".into()
    }
}

fn add_sensitive_dependent(writer: &Session<Trace>, id: EntityRef<Row>) -> EntityRef<Detail> {
    let (detail, _) = writer
        .act(Run::fresh(writer.principal(), Write {}), |draft, _| {
            draft.insert(Detail {
                parent: id,
                hidden: 0,
            })
        })
        .and_then(Acted::executed)
        .expect("adds a sensitive dependent");
    let all = writer.pin().expect("owner graph");
    let visible = all.impact(id, Row::X, FULL).expect("full impact");
    assert!(visible
        .derived
        .contains(&(detail.id(), Detail::HIDDEN.id())));
    let cause = all
        .why_derived(detail, Detail::HIDDEN, FULL)
        .expect("owner cause");
    assert!(cause.is_some());
    assert!(
        DevToolsDock::<Trace>::render_causes(&visible, cause.as_ref(), &[], label)
            .contains("private detail")
    );
    detail
}

fn assert_visible_chain(html: &str, entity: EntityId, count: usize, truncated: bool) {
    assert!(html.contains(&format!("Forward impact (truncated: {truncated})")));
    assert!(html.contains(&format!("Backward causes (truncated: {truncated})")));
    assert!(html.contains("trace.increasing"));
    assert!(!html.contains("<middle>"));
    let middle = "&lt;middle&gt;&amp;&quot;&#39;";
    let derived = |field: &str| format!("<tr><td>{entity}</td><td>{field}</td></tr>");
    let edge = |out: &str, input: &str| {
        format!("<tr><td>{entity}</td><td>{out}</td><td>{entity}</td><td>{input}</td></tr>")
    };
    assert_eq!(html.contains(&derived(middle)), count >= 1);
    assert_eq!(html.contains(&derived("output")), count == 2);
    assert_eq!(html.contains(&edge("output", middle)), count >= 1);
    assert_eq!(html.contains(&edge(middle, "input")), count == 2);
    assert_eq!(html.matches("<tr><td>").count(), 2 * count + 1);
}

#[test]
fn hidden_dependents_and_absent_twins_give_identical_escaped_panels_at_each_budget() {
    let (home, writer) = trace();
    let reader = contractor(&home);
    let id = insert(&writer, 10);
    let absent = reader.pin().expect("absent graph");
    let detail = add_sensitive_dependent(&writer, id);
    let hidden = reader.pin().expect("hidden graph");
    for (max_nodes, count, truncated) in [(0, 0, true), (1, 1, true), (5, 2, false)] {
        let budget = CausalBudget { max_nodes, ..FULL };
        let forward = hidden.impact(id, Row::X, budget).expect("impact");
        let tree = hidden
            .why_derived(id, Row::Z, budget)
            .expect("causes")
            .expect("derived");
        assert_eq!(
            (forward.derived.len(), forward.truncated),
            (count, truncated)
        );
        assert_eq!((tree.edges.len(), tree.truncated), (count, truncated));
        let html = DevToolsDock::<Trace>::render_causes(&forward, Some(&tree), &[], label);
        let twin = absent.impact(id, Row::X, budget).expect("absent impact");
        let twin_tree = absent
            .why_derived(id, Row::Z, budget)
            .expect("absent causes");
        assert_eq!(
            html,
            DevToolsDock::<Trace>::render_causes(&twin, twin_tree.as_ref(), &[], label)
        );
        assert_visible_chain(&html, id.id(), count, truncated);
        assert!(!html.contains("private detail") && !html.contains(&detail.id().to_string()));
        let unavailable = hidden
            .why_derived(detail, Detail::HIDDEN, budget)
            .expect("hidden");
        let missing = absent
            .why_derived(detail, Detail::HIDDEN, budget)
            .expect("absent");
        assert_eq!((unavailable.as_ref(), missing.as_ref()), (None, None));
        let none = DevToolsDock::<Trace>::render_causes(&forward, unavailable.as_ref(), &[], label);
        assert_eq!(
            none,
            DevToolsDock::<Trace>::render_causes(&twin, missing.as_ref(), &[], label)
        );
        assert!(
            none.contains("no explanation available")
                && !none.contains("Backward causes (truncated")
        );
    }
}

#[test]
fn the_renderer_escapes_invariant_text_even_outside_the_declaration_alphabet() {
    let forward = worth_query_ops::ImpactReport::<()> {
        derived: Vec::new(),
        invariants: vec!["trace.<increasing>&\"'"],
        truncated: false,
    };
    let html = DevToolsDock::<Trace>::render_causes(&forward, None, &[], |()| String::new());
    assert!(html.contains("trace.&lt;increasing&gt;&amp;&quot;&#39;"));
    assert!(!html.contains("<increasing>"));
}

#[test]
fn truncation_is_independent_in_each_direction() {
    let (_home, writer) = trace();
    let id = insert(&writer, 10);
    let pin = writer.pin().expect("pin");
    let short = CausalBudget {
        max_nodes: 1,
        ..FULL
    };
    for (down, up) in [(short, FULL), (FULL, short)] {
        let forward = pin.impact(id, Row::X, down).expect("impact");
        let tree = pin.why_derived(id, Row::Z, up).expect("tree");
        let html = DevToolsDock::<Trace>::render_causes(&forward, tree.as_ref(), &[], label);
        assert!(html.contains(&format!(
            "Forward impact (truncated: {})",
            down.max_nodes == 1
        )));
        assert!(html.contains(&format!(
            "Backward causes (truncated: {})",
            up.max_nodes == 1
        )));
    }
}

fn panel(reader: &Session<Trace>, id: EntityRef<Row>) -> Result<String, Error> {
    let pin = reader.pin()?;
    let forward = pin.impact(id, Row::X, FULL)?;
    let tree = pin.why_derived(id, Row::Z, FULL)?;
    let readers = reader.live_impact(Row::X)?;
    Ok(DevToolsDock::<Trace>::render_causes(
        &forward,
        tree.as_ref(),
        &readers,
        label,
    ))
}

#[test]
fn colliding_local_ids_never_join_sessions_and_purpose_or_refold_replaces_the_reader_list() {
    let (home, writer) = trace();
    let reader = contractor(&home);
    let other = home.session(reader.principal()).expect("same principal");
    let id = insert(&writer, 10);
    let empty = panel(&reader, id).expect("no readers");
    let theirs = other.live(Rows, Pace::immediate()).expect("other page");
    assert_eq!(panel(&reader, id).expect("still empty"), empty);
    let mine = reader.live(Rows, Pace::immediate()).expect("page");
    assert_eq!(mine.id(), theirs.id());
    let cell = format!("<td>{:?}</td>", mine.id());
    let original = panel(&reader, id).expect("my page");
    assert_eq!(original.matches(&cell).count(), 1);
    let reader = reader.with_purpose(Some(PurposeId::new(2)));
    assert_eq!(panel(&reader, id).expect("new purpose"), empty);
    let reader = reader.with_purpose(None);
    assert_eq!(panel(&reader, id).expect("original purpose"), original);
    let groups = mine.grouped(Row::Y, Row::Z);
    assert_eq!(reader.live_impact(Row::Y).expect("refolded"), [groups.id()]);
    assert_eq!(panel(&reader, id).expect("no x watch"), empty);
    assert_eq!(panel(&other, id).expect("other still open"), original);
    drop(theirs);
    assert_eq!(panel(&other, id).expect("closed"), empty);
}

#[test]
fn fresh_answers_clear_revoked_data_and_a_refused_branch_yields_no_panel() {
    let (home, writer) = trace();
    let reader = contractor(&home);
    let id = insert(&writer, 10);
    let original = panel(&reader, id).expect("visible");
    assert!(original.contains("output</td>") && original.contains("increasing"));
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(PUBLIC),
            worth_query_host::grant_named(b"contractor@public"),
        )
    })
    .map(|_| ())
    .expect("revoke data");
    let cleared = panel(&reader, id).expect("empty impact");
    assert!(cleared.contains("no explanation available"));
    assert!(!cleared.contains("<td>"));
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Branch(MAIN),
            worth_query_host::grant_named(b"contractor@main"),
        )
    })
    .map(|_| ())
    .expect("revoke branch");
    assert!(panel(&reader, id).is_err());
}
