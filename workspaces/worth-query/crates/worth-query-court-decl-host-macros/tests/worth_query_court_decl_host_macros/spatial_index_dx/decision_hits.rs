//! Read the entity identities represented by committed and applied projections.
mod edit;
mod probe_work;
use super::{schema::*, Studio3D};
pub(super) use edit::{EditItem, EditItemBinding, EditItemHandler, ItemEdited};
use std::cell::RefCell;
use worth_query_host::facade::primary_graph::{DecisionReader, HandlerExecutionDenial};

#[derive(Default)]
struct Probe {
    intent: Option<FindEdges>,
    ids: Vec<u64>,
}

thread_local! {
    static PROBE: RefCell<Probe> = RefCell::default();
}

pub(super) fn observe(
    reader: &mut DecisionReader<'_, '_, '_, SpatialSchema, SurveyModelBinding>,
) -> Result<bool, HandlerExecutionDenial> {
    let Some(probe) = PROBE.with_borrow_mut(|probe| probe.intent.take()) else {
        return Ok(false);
    };
    let hits = reader.index_query_entities::<FindEdgesBinding>(probe)?;
    assert!(hits.windows(2).all(|pair| pair[0].0 < pair[1].0));
    let mut ids = Vec::new();
    for (entity, row) in hits {
        assert_eq!(reader.field(&entity, EdgeRow::COL.edge_id)?, Some(row.id));
        ids.push(row.id);
    }
    PROBE.with_borrow_mut(|probe| probe.ids = ids);
    Ok(true)
}

#[test]
fn committed_probe_returns_typed_entities_for_exactly_the_matching_rows() {
    // Seed keys out of id order and leave one row outside the probe.
    let studio = Studio3D::new(vec![
        (4, [2.0; 3], [3.0; 3]),
        (7, [8.0; 3], [9.0; 3]),
        (1, [0.0; 3], [1.0; 3]),
    ]);
    arm(super::find([0.0; 3], [4.0; 3]));
    studio
        .session()
        .run(SurveyModel {
            model: MODEL.to_owned(),
            first: 1,
            last: 4,
        })
        .unwrap();
    let mut ids = PROBE.with_borrow_mut(|probe| std::mem::take(&mut probe.ids));
    ids.sort_unstable();
    assert_eq!(ids, [1, 4]);
}

fn arm(intent: FindEdges) {
    PROBE.with_borrow_mut(|probe| {
        probe.intent = Some(intent);
        probe.ids.clear();
    });
}

fn hits() -> Vec<u64> {
    PROBE.with_borrow_mut(|probe| std::mem::take(&mut probe.ids))
}

fn survey() -> SurveyModel {
    SurveyModel {
        model: MODEL.to_owned(),
        first: 1,
        last: 1,
    }
}

#[test]
fn staged_insert_move_and_deletion_change_the_query_hits() {
    use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
    use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;

    let studio = Studio3D::new(vec![(1, [3.0; 3], [4.0; 3])]);
    let session = studio.session();
    let probe = || super::find([0.0; 3], [1.0; 3]);
    assert!(session.query(probe()).unwrap().is_empty());
    let committed = |outcome| {
        assert!(
            matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
            "{outcome:?}"
        )
    };

    arm(probe());
    committed(
        session
            .batch()
            .ordered()
            .run(1, |draft| {
                draft.push_stage::<ApplicationNoOutputGraph, _>(EditItem::move_to(1, [0.0; 3]));
                draft.push_stage::<ApplicationNoOutputGraph, _>(survey());
                Ok::<(), std::convert::Infallible>(())
            })
            .unwrap()
            .unwrap(),
    );
    assert_eq!(hits(), [1]);

    arm(probe());
    committed(
        session
            .batch()
            .ordered()
            .run(2, |draft| {
                draft.push_stage::<ApplicationNoOutputGraph, _>(EditItem::delete(1));
                draft.push_stage::<ApplicationNoOutputGraph, _>(survey());
                Ok::<(), std::convert::Infallible>(())
            })
            .unwrap()
            .unwrap(),
    );
    assert!(hits().is_empty());
    assert!(session.query(probe()).unwrap().is_empty());

    arm(probe());
    committed(
        session
            .batch()
            .ordered()
            .run(3, |draft| {
                draft.push_stage::<ApplicationNoOutputGraph, _>(super::add(
                    7, [0.0; 3], [0.5; 3], None,
                ));
                draft.push_stage::<ApplicationNoOutputGraph, _>(survey());
                Ok::<(), std::convert::Infallible>(())
            })
            .unwrap()
            .unwrap(),
    );
    assert_eq!(hits(), [7]);
    assert_eq!(super::ids(&session.query(probe()).unwrap()), [7]);
}
