//! Observe branch generation, actor, first parent, values and effect delivery
//! at every call. A successful synchronous submission includes install.
use super::super::effect_ledger::{intent, provider};
use super::super::quint_traces::{int, itf, same_as_committed, string};
use super::{clock, config, schema, seed, Home, Value, LABEL, MAIN, NOTE, WHO};
use worth_relational::{CommitKind, CommitMeta, DriverOutcome, Error, ReadView, Side};
use worth_store::{FsMedia, RamDisk, RamMedia};

fn values(view: &ReadView, id: worth_id::EntityId) -> [i64; 2] {
    [LABEL, NOTE].map(|aspect| {
        let row = view.get(id, aspect).unwrap().unwrap();
        let Some(Value::Int(x)) = row.fields()[0].value() else {
            panic!("visible number")
        };
        *x
    })
}

fn script(open: impl Fn() -> Home, end: &str) -> Vec<Vec<(&'static str, String)>> {
    let mut home = open();
    let row = seed(&home);
    let initial = home.branch(MAIN).unwrap();
    let mut heads = vec![initial.head];
    let mut shown = 0;
    let mut effect = None;
    let mut states = vec![];
    macro_rules! observe {
        ($op:expr,$reply:expr) => {{
            let reference = home.branch(MAIN).unwrap();
            let view = home.view(MAIN, WHO, None).unwrap();
            let [x, y] = values(&view, row);
            let ordinal = |id| int(1 + heads.iter().position(|&h| h == id).unwrap() as i64);
            let (parent, origin) = if let Some(meta) = view.commit_meta().unwrap() {
                assert_eq!(meta.kind, CommitKind::Revert);
                assert_eq!(meta.parents.len(), 1);
                assert_eq!(meta.actor.value(), Some(&Value::Entity(WHO)));
                (
                    ordinal(meta.parents[0]),
                    ordinal(meta.replayed_from.unwrap()),
                )
            } else {
                (int(0), int(0))
            };
            let sent = effect.is_some_and(|id| home.effect(id).unwrap().state().was_sent());
            states.push(vec![
                ("op", string($op)),
                ("head", ordinal(reference.head)),
                (
                    "gen",
                    int((reference.movement_generation - initial.movement_generation) as i64),
                ),
                ("x", int(x)),
                ("sibling", int(y)),
                ("shown", int(shown)),
                ("sent", sent.to_string()),
                ("origin", origin),
                ("parent", parent),
                ("reply", string($reply)),
            ]);
        }};
    }
    observe!("open", "");
    let receipt = home
        .act(MAIN, |tx| {
            tx.enqueue_effect(intent(1));
            tx.put(row, LABEL, vec![Value::Int(3)])
        })
        .unwrap()
        .1;
    let selected = receipt.commit().unwrap();
    heads.push(selected);
    effect = Some(receipt.effects()[0]);
    observe!("select", "");
    heads.push(
        home.act(MAIN, |tx| {
            tx.put(row, NOTE, vec![Value::Int(9)])?;
            tx.put(row, LABEL, vec![Value::Int(4)])
        })
        .unwrap()
        .1
        .commit()
        .unwrap(),
    );
    observe!("later", "");
    loop {
        let review = home.review_revert(MAIN, selected, WHO.into()).unwrap();
        observe!("review", "");
        let [field] = review.conflicts() else {
            panic!("one disputed key")
        };
        assert_eq!((field.entity(), field.aspect()), (row, LABEL));
        let keep = end == "keep" || (end == "discard" && states.len() == 4);
        let resolved = review
            .choose(&home, field, if keep { Side::Target } else { Side::Source })
            .unwrap();
        observe!(if keep { "keep" } else { "restore" }, "");
        let candidate = resolved
            .inspect(
                &home,
                Some(&mut |tx| tx.note(CommitMeta::new(WHO, home.clock()?, "revert"))),
            )
            .unwrap();
        shown = values(&candidate.view(WHO).unwrap(), row)[0];
        observe!("inspect", "");
        if keep && end == "discard" {
            drop(candidate);
            shown = 0;
            observe!("discard", "");
            continue;
        }
        if end == "stale" {
            home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
            observe!("away", "");
            home.expected_head(MAIN)
                .and_then(|head| home.redo(&head, &head, None))
                .unwrap();
            observe!("back", "");
        }
        if end == "sent" {
            let driver = provider(DriverOutcome::Completed);
            assert_eq!(home.drive_effects(&driver, 1).unwrap().dispatched, 1);
            observe!("deliver", "");
        }
        let reply = match home.land_revert(MAIN, WHO.into(), candidate) {
            Ok(receipt) if receipt.changed() => {
                heads.push(receipt.commit().unwrap());
                "append"
            }
            Ok(receipt) => {
                assert_eq!(receipt.lsn(), 0);
                "unchanged"
            }
            Err(Error::ExternalEffectCannotRewind { .. }) => "sent",
            Err(Error::HeadMoved { .. }) => "stale",
            other => panic!("{other:?}"),
        };
        observe!("publish", reply);
        break;
    }
    drop(home);
    home = open();
    observe!("restart", "reopen");
    states
}

#[test]
fn both_media_match_every_review_transition() {
    let mut states = Vec::new();
    for end in ["discard", "sent", "stale", "keep"] {
        let disk = RamDisk::new();
        let ram = script(
            || {
                Home::open(RamMedia::new(&disk), schema(), config(&clock()))
                    .unwrap()
                    .0
            },
            end,
        );
        let path =
            std::env::temp_dir().join(format!("worth-reviewed-{}-{end}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let directory = script(
            || {
                Home::open(FsMedia::open(&path).unwrap(), schema(), config(&clock()))
                    .unwrap()
                    .0
            },
            end,
        );
        assert_eq!(ram, directory);
        std::fs::remove_dir_all(path).unwrap();
        states.extend(ram);
    }
    same_as_committed(
        "relational/reviewed_revert.itf.json",
        include_str!("../../../../../proofs/quint/relational/reviewed_revert.itf.json"),
        &itf(&states),
    );
}
