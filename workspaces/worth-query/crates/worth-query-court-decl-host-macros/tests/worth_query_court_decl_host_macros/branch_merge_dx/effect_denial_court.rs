//! Actionable effect refusals with no change to the admitted branch.
use super::{
    in_memory,
    schema::{Edit, EditStock, ReadItem},
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestMutationDenial as Request,
    primary_graph::{
        MutationHandlerExecutionDenial as Handler, WorthQueryApplicationAttemptDenial,
        WorthQueryApplicationAttemptDenialKind as Kind,
        WorthQueryApplicationUncommitted as Uncommitted,
    },
    WorthQuerySessionRunDenial as Run,
};

#[test]
fn a_write_to_a_new_entity_points_to_initialization_and_keys_stay_immutable() {
    in_memory(|room| {
        let session = room.session();
        let main = room.main();
        let before = session.branches().observe(main).unwrap().revision();
        for (sku, edit, expected, hint) in [
            (
                "washer",
                Edit::StockViaWrite,
                Kind::ForeignEffectTarget,
                "initialize_field",
            ),
            (
                "bolt",
                Edit::Rekey("screw".to_owned()),
                Kind::ImmutableKeyColumn,
                "Sku",
            ),
        ] {
            let denial = session
                .run(EditStock {
                    sku: sku.to_owned(),
                    by: 0,
                    edit,
                })
                .unwrap_err();
            let Run::Request(request) = &denial else {
                panic!("expected an effect authoring refusal: {denial:?}");
            };
            let Request::Handler(Handler::Handler(cause)) = request.as_ref() else {
                panic!("expected an effect authoring refusal: {denial:?}");
            };
            let cause = std::error::Error::source(cause)
                .and_then(|source| source.downcast_ref::<WorthQueryApplicationAttemptDenial>())
                .expect("the original effect denial");
            assert_eq!(cause.kind(), expected);
            assert!(cause.subject().contains(hint), "{cause:?}");
        }
        assert_eq!(session.branches().observe(main).unwrap().revision(), before);
        let missing = session
            .query(ReadItem {
                sku: "washer".to_owned(),
            })
            .unwrap_err();
        assert!(missing.is_not_found(), "{missing:?}");
        assert!(!missing.is_result_limit());
        assert!(room.item(main, "bolt").is_some());
    });
}

#[test]
fn deleting_without_an_entity_observation_tells_the_handler_what_to_read() {
    in_memory(|room| {
        let session = room.session();
        let main = room.main();
        let before = session.branches().observe(main).unwrap().revision();
        let denial = session
            .run(EditStock {
                sku: "bolt".to_owned(),
                by: 0,
                edit: Edit::DiscardWithoutObservation,
            })
            .unwrap_err();
        let Run::Uncommitted(uncommitted) = &denial else {
            panic!("expected effect lowering to refuse the delete: {denial:?}");
        };
        let Uncommitted::Denied(commit) = uncommitted.as_ref() else {
            panic!("expected effect lowering to refuse the delete: {denial:?}");
        };
        let detail = commit.detail().expect("the effect lowering detail");
        assert!(detail.starts_with("IncompleteEffectBasis"), "{detail}");
        assert!(detail.contains("DecisionReader::entity(..)"), "{detail}");
        assert_eq!(session.branches().observe(main).unwrap().revision(), before);
        assert!(room.item(main, "bolt").is_some());
    });
}
