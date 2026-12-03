use super::settlement_publication_court::accepted_output_payload_lengths;
use super::sizing::WidenAndMeasure;
use super::*;
use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;

#[test]
fn a_large_coupled_output_survives_home_retirement_and_directory_reopen() {
    const MATERIAL_PROBES: usize = 16;
    const MATERIAL_BYTES: usize = MATERIAL_PROBES * measure::MATERIAL_PROBE_BYTES;
    let open = |directory: Option<&Path>| {
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open_with_material_probes(directory, &clock, MATERIAL_PROBES);
        Workshop { home, clock }
    };
    let path = temp_home("large-coupled-output");
    for directory in [None, Some(path.as_path())] {
        let workshop = open(directory);
        let session = workshop.session();
        assert_eq!(footprint(&session, 2), None);
        let outcome = session
            .batch()
            .ordered_runtime_stages(1_u64, |draft| {
                draft.push_stage::<program::FootprintGraph, _>(WidenAndMeasure {
                    part: 2,
                    width: 4,
                });
            })
            .expect("a coupled edit and footprint publish");
        assert!(
            matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
            "{outcome:?}"
        );
        assert_eq!(part(&session, 2).width, 4);
        assert_eq!(footprint(&session, 2), Some(4 * program::DEPTH));
        let revision = session
            .branches()
            .observe(session.branch())
            .unwrap()
            .revision();
        drop(outcome);
        drop(session);
        workshop.close();

        if let Some(directory) = directory {
            let reopened = open(Some(directory));
            let lengths = accepted_output_payload_lengths(&reopened);
            assert_eq!(
                lengths.len(),
                1,
                "the coupled output reached the obligation journal"
            );
            // The payload alone exceeds the former frame cap. Its one row and
            // frame header leave ample margin under the current 4 MiB bound.
            assert!(
                (MATERIAL_BYTES..1024 * 1024).contains(&lengths[0]),
                "{lengths:?}"
            );
            let session = reopened.session();
            assert_eq!(part(&session, 2).width, 4);
            assert_eq!(footprint(&session, 2), Some(4 * program::DEPTH));
            assert_eq!(
                measure(&reopened, &session, 2),
                0,
                "reopen reuses the retained output"
            );
            assert_eq!(
                session
                    .branches()
                    .observe(session.branch())
                    .unwrap()
                    .revision(),
                revision
            );
            drop(session);
            reopened.close();
        }
    }
    std::fs::remove_dir_all(path).unwrap();
}
