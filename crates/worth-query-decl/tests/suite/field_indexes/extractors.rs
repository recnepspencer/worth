use super::*;

#[test]
fn computed_indexes_refuse_extractors_without_a_persisted_name() {
    const POSTINGS: &[IndexDecl] = &[postings::<Unnamed>("grep.unnamed", 2)];
    let expected = Error::InvalidName {
        name: "Grep Words".into(),
    };
    let entities = ProgramParts {
        entities: &[FIELDS],
        ..ProgramParts::EMPTY
    };
    let refusal =
        |parts: &ProgramParts| ProgramDecl::assemble("grep.refused", 1, parts).unwrap_err();
    assert_eq!(
        refusal(&ProgramParts {
            indexes: POSTINGS,
            ..entities
        }),
        expected
    );
    const RANKED: &[IndexDecl] = &[IndexDecl::new(
        "grep.ranked",
        "grep.file",
        IndexKind::Bm25 {
            fields: &[3],
            extractor: Some(ExtractorDecl::of::<Unnamed>()),
            rank: RankOrder::Relevance,
        },
    )];
    assert_eq!(
        refusal(&ProgramParts {
            indexes: RANKED,
            ..entities
        }),
        expected
    );
}

#[test]
fn postings_refuse_extractor_output_outside_the_declared_key_type() {
    struct Counts;
    impl WorthExtractor for Counts {
        const NAME: &'static str = "counts";
        const KEY: worth_query_decl::FieldShape = <i64 as worth_query_decl::FieldType>::SHAPE;
        fn extract(content: &[u8]) -> Result<Vec<Value>, Error> {
            Ok(vec![if content.is_empty() {
                Value::Int(0)
            } else {
                Value::UInt(1)
            }])
        }
    }
    let counts = ExtractorDecl::of::<Counts>();
    assert_eq!(counts.extract(b"").unwrap(), [Value::Int(0)]);
    assert!(matches!(
        counts.extract(b"x"),
        Err(Error::InvalidDeclaration { .. })
    ));
}

#[test]
fn interval_endpoints_can_have_different_disclosure_policies() {
    let parts = ProgramParts {
        entities: &[Window::ENTITY],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("bounds.windows", 1, &parts).unwrap();
}

#[test]
fn interval_endpoints_must_reference_the_same_table() {
    let error = ProgramDecl::of::<Bounds>().expect_err("different target tables");
    assert!(error.to_string().contains("same type"), "{error}");
}
