//! Observe pending writes from an independent reader of the published root.
use super::super::co_disclosure_world::{CELLS, SHEET};
use super::super::fixture::{clock, open, principal, SCOPE};
use super::super::group_summary::{insert, schema, setup, total, view, BUCKET, OWNER, PRICE};
use super::{int, itf, same_as_committed, string};
use worth_authz::GrantTarget;
use worth_home::{CommitOutcome, Home};
use worth_id::EntityId;
use worth_relational::{Error, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

fn amount(home: &Home, row: Option<EntityId>) -> Option<i64> {
    let mut read = home.begin(MAIN, None).unwrap();
    let row = row?;
    if !read.exists(row).unwrap() {
        return None;
    }
    let fields = read.get(row, PRICE).unwrap();
    let Some([Value::Int(value)]) = fields.as_deref() else {
        panic!("missing price")
    };
    Some(*value)
}

#[test]
fn group_sum_observes_only_committed_images_including_after_crash() {
    let disk = RamDisk::new();
    let (home, owner) = setup(&disk);
    let other = home
        .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
        .unwrap()
        .0;
    let mut online = Some(home);
    let (mut a, mut b, mut pocket) = (None, None, 7);
    let mut pending = None;
    let mut states = Vec::new();
    for op in [
        "start",
        "birth",
        "commit",
        "field",
        "commit",
        "edge",
        "commit",
        "move",
        "abort",
        "checkpoint",
        "price",
        "commit",
        "crash",
        "reopen",
        "zero",
        "commit",
        "swap",
        "commit",
        "move",
        "commit",
        "delete",
        "commit",
    ] {
        let mut outcome = op;
        match op {
            "start" => {}
            "abort" => drop(pending.take().unwrap()),
            "commit" => match online.as_ref().unwrap().commit(pending.take().unwrap()) {
                CommitOutcome::Committed(_) => {}
                CommitOutcome::ProvenNoEffect(Error::Law { .. }) => outcome = "refused",
                other => panic!("unexpected outcome {other:?}"),
            },
            "checkpoint" => {
                online.as_ref().unwrap().checkpoint().unwrap();
            }
            "crash" => {
                drop(online.take());
                disk.crash();
            }
            "reopen" => online = Some(open(&disk, schema(), &clock())),
            _ => {
                let home = online.as_ref().unwrap();
                let mut tx = home.begin(MAIN, None).unwrap();
                match op {
                    "birth" => a = Some(insert(&mut tx, owner, 7, 100).unwrap()),
                    "zero" => b = Some(insert(&mut tx, owner, 7, 0).unwrap()),
                    "field" => tx
                        .put(a.unwrap(), OWNER, vec![Value::Entity(other)])
                        .unwrap(),
                    "edge" => {
                        tx.unrelate(CELLS.via, a.unwrap(), owner).unwrap();
                        tx.relate(CELLS.via, a.unwrap(), other).unwrap();
                    }
                    "move" => tx.put(a.unwrap(), BUCKET, vec![Value::Int(8)]).unwrap(),
                    "price" => tx.put(a.unwrap(), PRICE, vec![Value::Int(-60)]).unwrap(),
                    "swap" => {
                        tx.put(
                            a.unwrap(),
                            PRICE,
                            vec![Value::Int(amount(home, b).unwrap())],
                        )
                        .unwrap();
                        tx.put(
                            b.unwrap(),
                            PRICE,
                            vec![Value::Int(amount(home, a).unwrap())],
                        )
                        .unwrap();
                    }
                    "delete" => {
                        tx.delete(a.unwrap()).unwrap();
                    }
                    _ => panic!("unknown command"),
                }
                pending = Some(tx);
            }
        }
        let mut values = [999, 999];
        let mut groups = [(0, 0); 2];
        if let Some(home) = online.as_ref() {
            values = [a, b].map(|row| amount(home, row).unwrap_or(999));
            if values[0] != 999 {
                let mut read = home.begin(MAIN, None).unwrap();
                let fields = read.get(a.unwrap(), BUCKET).unwrap().unwrap();
                let [Value::Int(key)] = fields[..] else {
                    panic!("bucket")
                };
                pocket = key;
            }
            groups = [7, 8].map(|key| total(home, owner, key));
        }
        let [(c7, s7), (c8, s8)] = groups;
        states.push(vec![
            ("op", string(op)),
            ("outcome", string(outcome)),
            ("online", online.is_some().to_string()),
            ("pocket", int(pocket)),
            ("a", int(values[0])),
            ("b", int(values[1])),
            ("count7", int(c7.try_into().unwrap())),
            ("sum7", int(s7.try_into().unwrap())),
            ("count8", int(c8.try_into().unwrap())),
            ("sum8", int(s8.try_into().unwrap())),
        ]);
    }
    same_as_committed(
        "conformance/group_sum.itf.json",
        include_str!("../../../../../proofs/quint/conformance/group_sum.itf.json"),
        &itf(&states),
    );
}

#[test]
fn group_pin_observes_a_deleted_older_edge_and_revocation() {
    let (home, owner) = setup(&RamDisk::new());
    let mut states = Vec::new();
    let mut a = None;
    let mut b = None;
    let mut pin = None;
    let mut selected = -1;
    let mut reading = None;
    for op in [
        "start", "birth", "addB", "pin", "read", "release", "deleteA", "read", "release", "pin",
        "read", "release", "grant", "read", "release",
    ] {
        let mut answer = ("none", 0, 0);
        match op {
            "start" => {}
            "birth" => a = Some(home.act(MAIN, |tx| insert(tx, owner, 7, 100)).unwrap().0),
            "addB" => b = Some(home.act(MAIN, |tx| insert(tx, owner, 7, -60)).unwrap().0),
            "deleteA" => {
                home.act(MAIN, |tx| tx.delete(a.unwrap())).unwrap();
            }
            "pin" => pin = Some(view(&home)),
            "read" => {
                reading = Some(crate::suite::group_summary::read(
                    &view(&home),
                    pin.as_ref().unwrap(),
                    owner,
                    7,
                ))
            }
            "release" => {
                answer = match reading.take().unwrap() {
                    Ok(worth_value::Reduced::Complete(value)) => {
                        let (n, sum) = value.total().unwrap();
                        ("ok", i64::try_from(n).unwrap(), i64::try_from(sum).unwrap())
                    }
                    Ok(worth_value::Reduced::Undisclosed) => ("missing", 0, 0),
                    Err(Error::SnapshotStale(_)) => ("stale", 0, 0),
                    other => panic!("unexpected result {other:?}"),
                }
            }
            "grant" => {
                let grant = super::super::fixture::admit(
                    &home,
                    principal(1),
                    SCOPE,
                    &[worth_authz::Ability::Read],
                );
                home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
                    .unwrap();
            }
            _ => panic!("unknown command"),
        }
        let head = match (amount(&home, a), amount(&home, b)) {
            (None, None) => 0,
            (Some(100), None) => 1,
            (Some(100), Some(-60)) => 11,
            (None, Some(-60)) => 12,
            other => panic!("unexpected rows {other:?}"),
        };
        if op == "pin" {
            selected = head
        }
        let (status, count, sum) = answer;
        states.push(vec![
            ("op", string(op)),
            ("branch", home.branch(MAIN).is_ok().to_string()),
            ("head", int(head)),
            ("selected", int(selected)),
            ("granted", view(&home).exists(owner).unwrap().to_string()),
            ("local", false.to_string()),
            ("status", string(status)),
            ("count", int(count)),
            ("sum", int(sum)),
        ]);
    }
    same_as_committed(
        "conformance/group_pin.itf.json",
        include_str!("../../../../../proofs/quint/conformance/group_pin.itf.json"),
        &itf(&states),
    );
}
