//! The field model and its authority assumptions observed at publication.
use super::{
    editors, open_ordered, Acted, ExpiredReadWave, LeanFieldWave, OrderedEdit, OrderedHooks,
    OrderedOp, Run,
};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[test]
fn lean_field_vector_observes_landed_writes_and_the_caught_read_fence() {
    use super::super::lean_vectors::{definition, numbers};
    let lean = include_str!("../../../../../proofs/lean/exec_determinism/ExecDeterminism.lean");
    let vector = |name| numbers(definition(lean, name));
    let run = |workers, script: &[u64], racing: Option<u64>| {
        let (editor, hooks) = editors(workers);
        *hooks.first.lock().unwrap() = true;
        let (seeded, _) = editor
            .act(Run::fresh(OrderedEdit {
                ops: worth_query_decl::BoundedVec::new(
                    (0..=26)
                        .map(|_| OrderedOp::InsertPart { x: 0, y: 0 })
                        .collect(),
                )
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
        let rows = seeded.parts;
        let (_, commit) = editor
            .act(Run::fresh(LeanFieldWave {
                rows: worth_query_decl::BoundedVec::new(rows.clone()).unwrap(),
                script: worth_query_decl::BoundedVec::new(script.to_vec()).unwrap(),
                racing,
            }))
            .and_then(Acted::executed)
            .unwrap();
        let pin = editor.pin().unwrap();
        let marks = rows
            .iter()
            .enumerate()
            .filter_map(|(i, &row)| (pin.view(row).unwrap().x == 1).then_some(i as u64))
            .collect::<Vec<_>>();
        (marks, commit.attempts())
    };
    for workers in [1, 2] {
        let refusal = vector("refusalWave");
        let mut observed = run(workers, &vector("insertionWave"), None).0;
        observed.push(0);
        observed.extend(run(workers, &refusal, None).0);
        observed.push(0);
        // Observe the retained ledger via actual writer conflicts, never
        // by copying a worker's input or consulting private instrumentation.
        observed.extend(
            refusal
                .iter()
                .filter(|&&key| run(workers, &refusal, Some(key)).1 == 2),
        );
        assert_eq!(observed, vector("fieldVector"));
    }
}

#[test]
fn expired_read_on_a_different_scope_cannot_authorize_publication() {
    use super::super::fixture::{clock, principal, EDITED_ELSEWHERE, EDITOR, VIEWER};
    use worth_query_decl::{Rights, Timestamp};
    use worth_query_host::{Grant, GrantTarget};
    let clock = clock();
    let hooks = OrderedHooks::default();
    let home = open_ordered(2, hooks, Some(clock));
    let actor = principal(&home, "reader", EDITOR);
    let author = principal(&home, "author", EDITOR);
    let scope = EDITED_ELSEWHERE[0];
    for (id, rights, label) in [(author, EDITOR, b"writer"), (actor, VIEWER, b"reader")] {
        let grant = Grant::allow(
            worth_query_host::grant_named(label),
            id,
            Rights::of(rights),
            GrantTarget::Scope(scope),
        );
        let grant = if id == actor {
            grant.expiring_at(Timestamp::from_unix_micros(5_000_000))
        } else {
            grant
        };
        home.govern(|tx| tx.grant(&grant)).unwrap();
    }
    let (seeded, _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(OrderedEdit {
            ops: worth_query_decl::BoundedVec::new(vec![
                OrderedOp::InsertPart { x: 0, y: 0 },
                OrderedOp::InScope { scope },
                OrderedOp::InsertPart { x: 42, y: 0 },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (output, input) = (seeded.parts[0], seeded.parts[1]);
    let editor = home.session(actor).unwrap();
    let answer = editor
        .act(Run::fresh(ExpiredReadWave { input, output }))
        .and_then(Acted::executed);
    assert!(
        matches!(answer, Err(ref __e) if __e.not_found() == Some(input.id())),
        "{answer:?}"
    );
    assert_eq!(editor.pin().unwrap().view(output).unwrap().x, 0);
}
