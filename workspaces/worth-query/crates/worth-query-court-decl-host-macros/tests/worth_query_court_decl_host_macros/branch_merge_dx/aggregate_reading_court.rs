//! A movement census retains exactly the selected item's contributions.
use worth_query_decl::facade::WorthQueryReading;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryReading as Reading,
    },
};

use super::*;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = StockSchema, identity = "branch-merge.item-movement-census.v1", scope = Item,
    root = ItemRow::COL.sku, context = Desktop, stopped = String,
    reads(entities(Item, Movement), relations(Moves)), memoize(capacity = 8, bytes = 65_536)
)]
pub struct ItemMovementCensus;

impl Reading<StockSchema> for ItemMovementCensus {
    type Observation = (i64, u64);
    type Value = Self::Observation;

    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, StockSchema, ItemMovementCensusRead>,
        item: &Identity<StockSchema, Item>,
        (): &(),
    ) -> Result<Self::Observation, String> {
        let census = reader
            .summarize_exclusive_incoming(Moves::reference(), MovementRow::COL.quantity, item)
            .map_err(|cause| format!("{cause:?}"))?;
        Ok((*census.value(), census.source_count()))
    }

    fn compute(
        &self,
        census: Self::Observation,
        _: &mut Checkpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<String>> {
        Ok(census)
    }
}

fn census(session: &Session<'_>) -> ((i64, u64), bool) {
    let (value, ledger) = session
        .with_work_ledger()
        .read::<ItemMovementCensus>(&"bolt".to_owned(), &())
        .unwrap();
    let hits = ledger.reading_cache_hits::<ItemMovementCensus>();
    assert_eq!(ledger.reading_computes::<ItemMovementCensus>() + hits, 1);
    (*value, hits == 1)
}

fn assert_census(session: &Session<'_>, expected: (i64, u64), computes: u64) {
    assert_eq!(census(session), (expected, computes == 0));
}

#[test]
fn aggregate_reading_keeps_its_answer_until_its_own_contributions_change() {
    on_each_medium("movement-census", |room| {
        let main = room.main();
        let session = room.session();
        assert_census(&session, (0, 0), 1);
        assert_census(&session, (0, 0), 0);

        let receipt = |sku: &str, by: u64, quantity: i64| {
            room.edit_with_key(main, sku, Edit::Move(quantity), by);
        };
        receipt("bolt", 1001, 5);
        assert_census(&session, (5, 1), 1);
        assert_census(&session, (5, 1), 0);
        receipt("nut", 1002, 13);
        let nut = "nut-1002".to_owned();
        room.edit(main, "nut", Edit::UpdateMovement(nut, 14));
        assert_census(&session, (5, 1), 0);

        receipt("bolt", 1003, 7);
        assert_census(&session, (12, 2), 1);
        let first = "bolt-1001".to_owned();
        room.edit(main, "bolt", Edit::UpdateMovement(first.clone(), 8));
        assert_census(&session, (15, 2), 1);
        room.edit(main, "bolt", Edit::UnlinkMovement(first.clone()));
        assert_census(&session, (7, 1), 1);
        room.edit(main, "bolt", Edit::RelinkMovement(first));
        assert_census(&session, (15, 2), 1);
        room.edit(main, "bolt", Edit::DeleteMovement("bolt-1003".to_owned()));
        assert_census(&session, (8, 1), 1);
        assert_census(&session, (8, 1), 0);
        drop(session);

        if room.path.is_some() {
            let reopened = room.reopened();
            let session = reopened.session();
            assert_census(&session, (8, 1), 1);
            assert_census(&session, (8, 1), 0);
            reopened.edit(reopened.main(), "nut", Edit::Move(3));
            assert_census(&session, (8, 1), 0);
            reopened.edit(
                reopened.main(),
                "bolt",
                Edit::UpdateMovement("bolt-1001".to_owned(), 11),
            );
            assert_census(&session, (11, 1), 1);
        }
    });
}

#[test]
fn aggregate_reading_invalidates_an_aba_and_tracks_undo_and_redo() {
    on_each_medium("movement-census-undo", |room| {
        let main = room.main();
        let session = room.session();
        let movement = "bolt-1001".to_owned();
        room.edit_with_key(main, "bolt", Edit::Move(5), 1001);
        assert_census(&session, (5, 1), 1);
        room.edit(main, "bolt", Edit::UpdateMovement(movement.clone(), 8));
        room.edit(main, "bolt", Edit::UpdateMovement(movement, 5));
        assert_census(&session, (5, 1), 1);

        let undo = session.undo();
        let back = undo.undo(undo.cursor().unwrap().head).unwrap();
        assert_census(&session, (8, 1), 1);
        undo.redo(back.current_head).unwrap();
        assert_census(&session, (5, 1), 1);
    });
}

#[test]
fn aggregate_reading_keeps_its_answer_across_unrelated_commit_epochs() {
    on_each_medium("movement-census-epochs", |room| {
        let main = room.main();
        let session = room.session();
        room.edit_with_key(main, "bolt", Edit::Move(5), 1001);
        assert_census(&session, (5, 1), 1);
        for value in 0..257 {
            room.edit(main, "nut", Edit::Retitle(format!("nut {value}")));
        }
        assert_census(&session, (5, 1), 0);
        room.edit(
            main,
            "bolt",
            Edit::UpdateMovement("bolt-1001".to_owned(), 8),
        );
        assert_census(&session, (8, 1), 1);
    });
}

#[test]
fn seeded_field_edits_match_aggregate_cache_observations() {
    use worth_dst::{DstRunner, Seed, Spec};

    in_memory(|room| {
        let main = room.main();
        let session = room.session();
        room.edit_with_key(main, "bolt", Edit::Move(5), 1001);
        room.edit_with_key(main, "nut", Edit::Move(2), 1002);
        let mut prior = 5_i64;
        assert_census(&session, (prior, 1), 1);
        let mut trace = vec![serde_json::json!({
            "other": false, "prior": 0, "written": 0, "aba": false, "answer": 0, "hit": false,
        })];

        for seed in 0..256 {
            let spec = Spec::new(Seed::new(seed), 1_700_000_000, 1);
            DstRunner::run(&spec, |_, runner| {
                let (other, aba) =
                    runner
                        .rng()
                        .pick(&[(false, false), (true, false), (false, true)]);
                let written = prior + 1 + seed as i64;
                let (item, key) = if other {
                    ("nut", "nut-1002")
                } else {
                    ("bolt", "bolt-1001")
                };
                room.edit(main, item, Edit::UpdateMovement(key.to_owned(), written));
                if aba {
                    room.edit(main, item, Edit::UpdateMovement(key.to_owned(), prior));
                }
                let ((answer, sources), hit) = census(&session);
                assert_eq!(sources, 1, "seed {seed}");
                assert_eq!(
                    answer,
                    if other || aba { prior } else { written },
                    "seed {seed}"
                );
                assert_eq!(hit, other, "seed {seed}");
                trace.push(serde_json::json!({
                    "other": other, "prior": prior, "written": written,
                    "aba": aba, "answer": answer, "hit": hit,
                }));
                prior = answer;
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        }

        if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (index, rows) in trace[1..].chunks(16).enumerate() {
                let states = std::iter::once(&trace[0]).chain(rows).collect::<Vec<_>>();
                let output = serde_json::json!({ "#meta": { "format": "ITF" }, "states": states });
                std::fs::write(
                    dir.join(format!("aggregate_span_{index}.itf.json")),
                    output.to_string(),
                )
                .unwrap();
            }
        }
    });
}
