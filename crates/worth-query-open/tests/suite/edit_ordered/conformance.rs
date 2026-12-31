//! The field model and its authority assumptions observed at publication.
use super::{editors, part, Acted, Edit, Part, Run};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[test]
fn lean_field_vector_observes_landed_writes_and_the_caught_read_fence() {
    use super::super::lean_vectors::{definition, numbers};
    let lean = include_str!("../../../../../proofs/lean/exec_determinism/ExecDeterminism.lean");
    let vector = |name| numbers(definition(lean, name));
    let run = |workers, script: &[u64], racing: Option<u64>| {
        let (editor, other) = editors(workers);
        let (rows, _) = editor
            .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
                (0..=26)
                    .map(|_| d.insert(part("mark", 0, 0)))
                    .collect::<Result<Vec<_>, _>>()
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut first = true;
        let (_, commit) = editor
            .act(Run::fresh(editor.principal(), Edit {}), |d, _| {
                let answer = d.edit_ordered(
                    script,
                    |v, &key| {
                        let row = rows[key as usize];
                        match v.read_field(row, Part::X)? {
                            Some(1) => Ok(key + 10),
                            _ if key == 7 => {
                                Err(worth_query_host::Error::not_found_entity(row.id()))
                            }
                            _ => Ok(key),
                        }
                    },
                    |s, proposal| {
                        let actual = if proposal == 5 { 6 } else { proposal };
                        s.set(rows[actual as usize], Part::X, 1)
                    },
                );
                if first {
                    if script.contains(&7) {
                        assert!(
                            matches!(answer, Err(ref __e) if __e.not_found() == Some(rows[7].id()))
                        );
                    } else {
                        answer?;
                    }
                    first = false;
                    if let Some(key) = racing {
                        other
                            .act(Run::fresh(other.principal(), Edit {}), |d, _| {
                                d.set(rows[key as usize], Part::X, 1)
                            })?
                            .executed()?;
                    }
                }
                d.set(rows[0], Part::Y, 1)
            })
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
    use super::super::fixture::{
        clock, config_at, open_on, principal, EDITED_ELSEWHERE, EDITOR, VIEWER,
    };
    use std::time::Duration;
    use worth_query_decl::{Rights, Timestamp};
    use worth_query_host::{Grant, GrantTarget};
    use worth_query_open::{RamDisk, RamMedia};
    let clock = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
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
    let ((output, input), _) = home
        .session(author)
        .unwrap()
        .act(Run::fresh(author, Edit {}), |d, _| {
            Ok((
                d.insert(part("output", 0, 0))?,
                d.in_scope(scope).insert(part("input", 42, 0))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let editor = home.session(actor).unwrap();
    let answer = editor
        .act(Run::fresh(actor, Edit {}), |d, _| {
            d.edit_ordered(
                &[input],
                |v, &id| v.read_field(id, Part::X),
                |s, x| s.set(output, Part::X, x.unwrap()),
            )?;
            clock.advance(Duration::from_secs(10)).unwrap();
            Ok(())
        })
        .and_then(Acted::executed);
    assert!(
        matches!(answer, Err(ref __e) if __e.not_found() == Some(input.id())),
        "{answer:?}"
    );
    assert_eq!(editor.pin().unwrap().view(output).unwrap().x, 0);
}
