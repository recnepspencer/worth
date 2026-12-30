//! Observe the exact (parent, side) -> (persistent name, entity) bijection
//! through public pins. Only births and splits may introduce new identities.
use super::*;
use std::collections::BTreeMap;

const FIRST: &str = "a<w#1 b<w#2";
const SECOND: &str = "c<w#1 d<w#2";
const WAVE: &str = "~other=o ^a<w#1 ^b<w#2";

fn scenario(states: &mut Vec<String>, steps: &[(&str, usize, &str)]) {
    let w = setup(&RamDisk::new(), &["", ""]);
    let mut roots = Vec::new();
    let mut lives = BTreeMap::new();
    for &(op, shelf, plan) in std::iter::once(&("reset", 0, "")).chain(steps) {
        let before = w.s.pin().unwrap().commit();
        let plans = [(shelf, plan)];
        let result = match op {
            "reset" => Ok(()),
            "wave_drop_then_restore" | "wave_restore_then_drop" | "wave_restore_then_rename" => {
                w.runs.lock().unwrap().clear();
                let outcome = waves::crated(&w, &plans);
                assert_eq!(w.runs.lock().unwrap().get(&w.shelves[shelf].id()), Some(&2));
                outcome
            }
            _ => w.plan(&plans).map(drop),
        };
        let refused = if result.is_ok() {
            0
        } else {
            assert_eq!(w.s.pin().unwrap().commit(), before);
            match refusal(result) {
                "missing prior key" => 1,
                "ambiguous split parent" => 2,
                reason => panic!("unexpected refusal {reason}"),
            }
        };
        if matches!(op, "birth" | "replace_parent") {
            roots.push(w.name(shelf as u64, "w"));
        }

        let pin = w.s.pin().unwrap();
        let mut slots = BTreeMap::new();
        for row in pin.query(Parcels).unwrap().rows() {
            let id = row.id().unwrap();
            let parcel = pin.row(id).unwrap();
            let lineage = pin.lineage_of(id).unwrap().unwrap();
            let key = parcel.key.as_str();
            let side = match key {
                "w" => 0,
                "a" | "c" | "x" => 1,
                "b" | "d" | "y" => 2,
                _ => panic!("unexpected parcel {key}"),
            };
            let parent = match lineage.parents.as_slice() {
                [] if side == 0 => lineage.name,
                [p] if side != 0 => *p,
                _ => panic!("unexpected lineage for {key}"),
            };
            let life = roots.iter().position(|&p| parent == p).unwrap() + 1;
            let identity = (lineage.name, id.id());
            if !lives.contains_key(&(life, side)) {
                assert!(matches!(op, "birth" | "replace_parent" | "split"));
                assert!(lives
                    .values()
                    .all(|&(name, entity)| name != identity.0 && entity != identity.1));
                lives.insert((life, side), identity);
            }
            assert_eq!(lives[&(life, side)], identity);
            assert!(slots
                .insert(format!("{}/{key}", parcel.shelf), life)
                .is_none());
        }
        let mut fields = vec![format!(r#""op": "{op}""#)];
        let mut number = |field: &str, value: usize| {
            fields.push(format!(r##""{field}": {{ "#bigint": "{value}" }}"##));
        };
        number("shelf", shelf);
        for (field, slot) in [
            ("p", "0/w"),
            ("q", "1/w"),
            ("a", "0/a"),
            ("b", "0/b"),
            ("c", "1/c"),
            ("d", "1/d"),
            ("x", "0/x"),
            ("y", "0/y"),
        ] {
            number(field, slots.remove(slot).unwrap_or(0));
        }
        assert!(slots.is_empty());
        // Resolve every known child independently of the forward row scan.
        // A dropped child must resolve to retirement, even after a wave held it.
        let mut live_two = 0;
        for (&(life, side), &(name, entity)) in &lives {
            if side == 0 {
                continue;
            }
            match pin
                .resolve_name(name, NameSelection::AllDescendants)
                .unwrap()
            {
                ResolvedName::Exact(id) => {
                    assert_eq!(id, entity);
                    if side == 2 && w.now(name).iter().any(|slot| slot.starts_with("0/")) {
                        assert_eq!(live_two, 0);
                        live_two = life;
                    }
                }
                ResolvedName::Retired { .. } => {}
                other @ (ResolvedName::Plural(_) | ResolvedName::Ambiguous { .. }) => {
                    panic!("unexpected child resolution {other:?}")
                }
            }
        }
        number("liveTwo", live_two);
        number("refusal", refused);
        for (field, life) in [("first", 1), ("second", 2)] {
            fields.push(format!(r#""{field}": {}"#, lives.contains_key(&(life, 1))));
        }
        states.push(format!(
            "    {{ \"#meta\": {{ \"index\": {} }}, {} }}",
            states.len(),
            fields.join(", ")
        ));
    }
}

#[test]
fn split_lineage_matches_committed_lives() {
    let mut states = vec![r##"    { "#meta": { "index": 0 } }"##.to_owned()];
    let both = [
        ("birth", 0, "w=first"),
        ("birth", 1, "w=second"),
        ("split", 0, FIRST),
        ("split", 1, SECOND),
        ("suppress_side", 0, "b<w#2"),
        ("suppress_all", 1, ""),
    ];
    scenario(
        &mut states,
        &[
            &both[..],
            &[
                ("restore_one", 1, "c<w#1"),
                ("restore_plan", 1, SECOND),
                ("restore_plan", 0, FIRST),
                ("suppress_all", 0, ""),
                ("suppress_all", 1, ""),
                ("restore_plan", 1, SECOND),
            ],
        ]
        .concat(),
    );
    scenario(
        &mut states,
        &[&both[..], &[("wave_drop_then_restore", 0, WAVE)]].concat(),
    );
    scenario(
        &mut states,
        &[
            ("birth", 0, "w=first"),
            ("split", 0, FIRST),
            ("suppress_side", 0, "b<w#2"),
            ("wave_drop_then_restore", 0, WAVE),
            ("suppress_all", 0, ""),
            ("replace_parent", 0, "w=second"),
            ("restore_plan", 1, SECOND),
            ("split", 0, FIRST),
        ],
    );
    // Both remote sides are live. Neither can veto the only retired match.
    scenario(
        &mut states,
        &[
            &both[..4],
            &[
                ("suppress_all", 1, ""),
                ("restore_one", 1, "c<w#1"),
                ("restore_plan", 1, SECOND),
            ],
        ]
        .concat(),
    );
    for (op, plan) in [
        ("wave_restore_then_drop", "~a<w#1 ~b<w#2 ^a<w#1"),
        ("wave_restore_then_rename", "~a<w#1 ~b<w#2 ^x<w#1 ^y<w#2"),
    ] {
        scenario(
            &mut states,
            &[
                ("birth", 0, "w=first"),
                ("split", 0, FIRST),
                ("suppress_all", 0, ""),
                (op, 0, plan),
            ],
        );
    }
    let trace = format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/relational/split_lineage.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &trace).unwrap();
    }
    assert_eq!(trace, std::fs::read_to_string(path).unwrap());
}
