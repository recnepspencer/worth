//! Replay the Lean population vector and the committed Quint trace on Home.
use super::{edit, line, units, world, zone, Order, PickLine, Tickets};
use worth_query_host::RamDisk;
use worth_query_host::SnapshotRead;

#[test]
fn occupied_subjects_match_quint() {
    let (_home, s) = world(&RamDisk::new());
    let order = edit(&s, |d| d.insert(Order { number: 1 }));
    let mut line_id = None;
    let mut births = std::collections::BTreeSet::new();
    let mut trace = String::from("{\n  \"#meta\": { \"format\": \"ITF\" },\n  \"vars\": [\"trace\"],\n  \"states\": [\n    { \"#meta\": { \"index\": 0 } }");
    for (i, op) in [1u64, 4, 2, 3, 1].into_iter().enumerate() {
        line_id = edit(&s, |d| match op {
            1 => d.insert(line(order, 1)).map(Some),
            4 => {
                d.delete(line_id.unwrap())?;
                d.insert(line(order, 1)).map(Some)
            }
            2 => {
                d.set(line_id.unwrap(), PickLine::CARRIER, 2)?;
                Ok(line_id)
            }
            3 => {
                d.delete(line_id.unwrap())?;
                Ok(None)
            }
            _ => unreachable!(),
        });
        if let Some(id) = zone(&s, 1) {
            births.insert(id);
        }
        let rows = s.pin().unwrap().query(Tickets).unwrap().rows().len() as u64;
        let fields = [
            ("op", op),
            ("a", units(&s, order, 1).unwrap_or(0)),
            ("b", units(&s, order, 2).unwrap_or(0)),
            ("rows", rows),
            ("life", births.len() as u64),
        ]
        .map(|(k, v)| format!(r##""{k}": {{ "#bigint": "{v}" }}"##))
        .join(", ");
        trace.push_str(&format!(
            ",\n    {{ \"#meta\": {{ \"index\": {} }}, {fields} }}",
            i + 1
        ));
    }
    assert_eq!(births.len(), 2);
    trace.push_str("\n  ]\n}\n");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/group_subject.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &trace).unwrap();
    }
    assert_eq!(trace, std::fs::read_to_string(path).unwrap());
}

#[test]
fn group_subject_vector() {
    let source = include_str!("../../../../../../proofs/lean/relational/GroupSubjects.lean");
    let rows = source
        .split_once("def group_subject_vector ")
        .unwrap()
        .1
        .split_once(":=")
        .unwrap()
        .1
        .lines()
        .nth(1)
        .unwrap();
    for row in rows.trim().trim_matches(['[', ']']).split("],[") {
        let [prior, remove, add, expected, life]: [u64; 5] = row
            .split(',')
            .map(|s| s.parse().unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let (_home, s) = world(&RamDisk::new());
        let (order, ids) = edit(&s, |d| {
            let order = d.insert(Order { number: 1 })?;
            let ids = (0..prior.max(1))
                .map(|_| d.insert(line(order, 1)))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((order, ids))
        });
        let old = zone(&s, 1).unwrap();
        if prior == 0 {
            edit(&s, |d| d.delete(ids[0]));
        }
        edit(&s, |d| {
            for id in ids.iter().take(remove as usize) {
                d.delete(*id)?;
            }
            for _ in 0..add {
                d.insert(line(order, 1))?;
            }
            Ok(())
        });
        assert_eq!(units(&s, order, 1), (expected > 0).then_some(expected));
        let new = zone(&s, 1);
        assert_eq!(new.is_some(), expected > 0);
        assert_eq!(1 + u64::from(new.is_some_and(|id| id != old)), life);
    }
}
