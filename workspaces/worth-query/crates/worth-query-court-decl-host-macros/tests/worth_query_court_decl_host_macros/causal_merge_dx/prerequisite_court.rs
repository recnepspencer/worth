use super::atomic_merge_court::reopen;
use super::frame_dependency::{Place, ReadFrameSources};
use super::measure::MeasureEvent;
use super::program::{FootprintGraph, MeasureConfig};
use super::sizing::WidenAndMeasure;
use super::*;
use std::sync::{Arc, Mutex};
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome as Outcome,
    primary_graph::{InvariantViolationFields, WorthQueryApplicationUncommitted},
};

#[test]
fn coupled_prerequisite_selection_follows_derived_child_frames_and_refuses_a_cycle() {
    for directory in [None, Some(temp_home("frame-dependency"))] {
        let clock = WorthQueryAdmissionClock::system();
        let trace = Arc::new(Mutex::new(Vec::new()));
        let home = program::open_with_config(
            directory.as_deref(),
            &clock,
            MeasureConfig {
                trace: Some(trace.clone()),
                framed_parts: true,
                ..MeasureConfig::default()
            },
        );
        let workshop = Workshop { home, clock };
        let session = workshop.session();
        let outcome = session
            .batch()
            .ordered()
            .run(1_u64, |draft| {
                draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part: 1, width: 4 });
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
            .unwrap();
        assert!(matches!(outcome, Outcome::Committed(_)), "{outcome:?}");
        assert_eq!(
            *trace.lock().unwrap(),
            [
                MeasureEvent::Initial(3),
                MeasureEvent::Initial(1),
                MeasureEvent::Initial(2)
            ]
        );
        assert_eq!(footprint(&session, 1), Some(14));
        assert_eq!(footprint(&session, 2), Some(10));
        assert_eq!(footprint(&session, 3), Some(6));
        drop(outcome);
        trace.lock().unwrap().clear();

        let refreshed = session
            .batch()
            .ordered()
            .run(2_u64, |draft| {
                draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part: 1, width: 5 });
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
            .unwrap();
        assert!(matches!(refreshed, Outcome::Committed(_)), "{refreshed:?}");
        let refreshed_parts: Vec<_> = trace
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                MeasureEvent::Preserved(part) => Some(*part),
                _ => None,
            })
            .collect();
        assert_eq!(refreshed_parts, [1, 2]);
        assert_eq!(footprint(&session, 1), Some(17));
        assert_eq!(footprint(&session, 2), Some(11));
        drop(refreshed);

        let branches = session.branches();
        let before = branches.observe(session.branch()).unwrap().revision();
        let cycle = session
            .batch()
            .ordered()
            .run(3_u64, |draft| {
                draft.push_stage::<FootprintGraph, _>(Place { part: 3, frame: 2 });
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
            .unwrap();
        let Outcome::Uncommitted(WorthQueryApplicationUncommitted::Denied(denial)) = &cycle else {
            panic!("the cycle must refuse publication: {cycle:?}");
        };
        let Some(InvariantViolationFields::DerivedRelationGraph {
            definition,
            violation,
        }) = denial.invariant_violation_fields()
        else {
            panic!("the derived graph law must refuse publication: {denial:?}");
        };
        assert_eq!(definition.name, "FrameSource");
        assert_eq!(violation.law.as_str(), "acyclic");
        assert_eq!(
            branches.observe(session.branch()).unwrap().revision(),
            before
        );
        assert!(session
            .query(ReadFrameSources { part: 3 })
            .unwrap()
            .is_empty());
        drop(cycle);
        drop(session);

        let workshop = reopen(workshop, directory.as_deref());
        let session = workshop.session();
        assert_eq!(footprint(&session, 1), Some(17));
        assert_eq!(footprint(&session, 2), Some(11));
        assert_eq!(footprint(&session, 3), Some(6));
        assert!(session
            .query(ReadFrameSources { part: 3 })
            .unwrap()
            .is_empty());
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
