//! Indexes and uniqueness declared on fields: ordered, scoped and global
//! unique, interval, spatial, set elements, computed trigram postings over
//! a blob, and ranked BM25 through an extractor. Assembly lists them beside
//! index types and refuses keys an index kind cannot read.

use std::collections::BTreeSet;

use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, ElementKeys, EntityDecl, Error,
    ExtractorDecl, IndexDecl, IndexKind, InlineBytes, ProgramDecl, ProgramParts, RankOrder,
    RebacPolicy, RowScope, SpatialBox, UniqueDecl, Value, WorthBinaryValue, WorthEntity,
    WorthExtractor, WorthRow, WorthSchema,
};

/// Every distinct three-byte window, for `grep`.
pub struct Trigrams;

impl WorthExtractor for Trigrams {
    const NAME: &'static str = "grep.trigrams";

    fn extract(content: &[u8]) -> Result<Vec<Value>, Error> {
        let windows: BTreeSet<&[u8]> = content.windows(3).collect();
        Ok(windows
            .into_iter()
            .map(|window| Value::text(String::from_utf8_lossy(window).into_owned()))
            .collect())
    }
}

/// Whitespace-separated lowercase words, for BM25.
pub struct Words;

impl WorthExtractor for Words {
    const NAME: &'static str = "grep.words";
    const VERSION: u16 = 2;

    fn extract(content: &[u8]) -> Result<Vec<Value>, Error> {
        let text = String::from_utf8_lossy(content).to_lowercase();
        Ok(text
            .split_whitespace()
            .map(|word| Value::text(word.to_owned()))
            .collect())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "grep.source")]
pub struct Source {
    pub lines: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "grep.file")]
pub struct File {
    #[worth(index(ordered, unique))]
    pub path: BoundedString<256>,
    #[worth(index(unique_global))]
    pub tenant_code: BoundedString<16>,
    #[worth(index(multikey = Trigrams, bm25 = Words, ties = path))]
    pub body: BlobField<Source>,
    #[worth(index(bm25))]
    pub summary: BoundedString<512>,
    #[worth(index(multikey))]
    pub tags: BTreeSet<BoundedString<16>>,
    #[worth(index(interval = last_line))]
    pub first_line: u32,
    pub last_line: u32,
    #[worth(index(spatial))]
    pub region: SpatialBox<2>,
}

#[derive(WorthSchema)]
#[worth(entity = "grep.snippet")]
pub struct Snippet {
    pub id: u64,
    #[worth(index(multikey = Trigrams))]
    pub text: BoundedString<256>,
}

worth_program! {
    pub struct Grep;
    name: "grep.search", entities: [File, Snippet],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn field_indexes_lower_to_named_index_declarations_of_their_row() {
    let program = ProgramDecl::of::<Grep>().expect("the program assembles");
    let kinds: Vec<_> = program
        .indexes()
        .iter()
        .map(|i| (i.name(), i.on(), i.kind()))
        .collect();
    let trigrams = ExtractorDecl::of::<Trigrams>();
    let words = ExtractorDecl::of::<Words>();
    assert_eq!(
        kinds,
        [
            (
                "grep.file.body.bm25",
                "grep.file",
                IndexKind::Bm25 {
                    fields: &[2],
                    extractor: Some(words),
                    rank: RankOrder::RelevanceThen { field: 0 }
                },
            ),
            (
                "grep.file.body.multikey",
                "grep.file",
                IndexKind::Postings {
                    field: 2,
                    extractor: trigrams
                }
            ),
            (
                "grep.file.first_line.interval",
                "grep.file",
                IndexKind::Interval { start: 5, end: 6 }
            ),
            (
                "grep.file.path.ordered",
                "grep.file",
                IndexKind::Ordered { fields: &[0] }
            ),
            (
                "grep.file.region.spatial",
                "grep.file",
                IndexKind::Spatial {
                    field: 7,
                    partition: None
                }
            ),
            (
                "grep.file.summary.bm25",
                "grep.file",
                IndexKind::Bm25 {
                    fields: &[3],
                    extractor: None,
                    rank: RankOrder::Relevance
                },
            ),
            (
                "grep.file.tags.multikey",
                "grep.file",
                IndexKind::Each {
                    field: 4,
                    keys: ElementKeys::of::<BTreeSet<BoundedString<16>>>()
                }
            ),
            (
                "grep.snippet.text.multikey",
                "grep.snippet",
                IndexKind::Postings {
                    field: 1,
                    extractor: trigrams
                }
            ),
        ]
    );
    assert_eq!((words.name(), words.version()), ("grep.words", 2));
}

#[test]
fn field_uniqueness_is_scoped_unless_declared_unique_global() {
    let unique = File::ENTITY.unique_decls();
    assert_eq!(unique, [UniqueDecl::scoped(&[0]), UniqueDecl::global(&[1])]);
    assert!(!unique[0].is_global() && unique[1].is_global());
}

#[test]
fn field_extractors_are_pure_functions_of_the_field_content() {
    let trigrams = ExtractorDecl::of::<Trigrams>();
    let keys = trigrams.extract(b"abcabc").expect("trigrams extract");
    let text = |s: &str| Value::text(s.to_owned());
    assert_eq!(keys, [text("abc"), text("bca"), text("cab")]);
    assert_eq!(keys, trigrams.extract(b"abcabc").expect("again"));
    let words = ExtractorDecl::of::<Words>()
        .extract(b"Fast  fn")
        .expect("words extract");
    assert_eq!(words, [text("fast"), text("fn")]);
    assert_ne!(trigrams, ExtractorDecl::of::<Words>());
}

const FIELDS: EntityDecl =
    EntityDecl::new("grep.file", File::ENTITY.table(), 1, RowScope::Branch).fields(File::FIELDS);

fn refused(entity: EntityDecl, indexes: &'static [IndexDecl]) -> String {
    let entities: &'static [EntityDecl] = Box::leak(Box::new([entity]));
    let parts = ProgramParts {
        entities,
        indexes,
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("grep.refused", 1, &parts)
        .expect_err("assembly refuses")
        .to_string()
}

#[test]
fn field_uniqueness_refuses_one_key_both_scoped_and_global() {
    const BOTH: &[UniqueDecl] = &[UniqueDecl::scoped(&[1]), UniqueDecl::global(&[1])];
    let both = FIELDS.unique(BOTH);
    let message = refused(both, &[]);
    assert!(
        message.contains("both `unique`") && message.contains("`unique_global`"),
        "{message}"
    );
    const TWICE: &[UniqueDecl] = &[UniqueDecl::global(&[0, 1]), UniqueDecl::global(&[1, 0])];
    let twice = FIELDS.unique(TWICE);
    assert!(refused(twice, &[]).contains("declared twice"));
    const REPEATED: &[UniqueDecl] = &[UniqueDecl::scoped(&[0, 0])];
    assert!(refused(FIELDS.unique(REPEATED), &[]).contains("names one field twice"));
}

#[test]
fn computed_indexes_refuse_fields_and_ties_their_kind_cannot_read() {
    const NUMBER: &[IndexDecl] = &[IndexDecl::new(
        "grep.by_line",
        "grep.file",
        IndexKind::Postings {
            field: 5,
            extractor: ExtractorDecl::of::<Trigrams>(),
        },
    )];
    assert!(refused(FIELDS, NUMBER).contains("field `first_line` cannot feed an extractor"));
    const TWO: &[IndexDecl] = &[IndexDecl::new(
        "grep.two",
        "grep.file",
        IndexKind::Bm25 {
            fields: &[2, 3],
            extractor: Some(ExtractorDecl::of::<Words>()),
            rank: RankOrder::Relevance,
        },
    )];
    assert!(refused(FIELDS, TWO).contains("reads exactly one field"));
    const TIES: &[IndexDecl] = &[IndexDecl::new(
        "grep.ties",
        "grep.file",
        IndexKind::Bm25 {
            fields: &[3],
            extractor: None,
            rank: RankOrder::RelevanceThen { field: 7 },
        },
    )];
    assert!(refused(FIELDS, TIES).contains("field `region` cannot be an ordered key"));
    const RAW_BLOB: &[IndexDecl] = &[IndexDecl::new(
        "grep.raw",
        "grep.file",
        IndexKind::Bm25 {
            fields: &[2],
            extractor: None,
            rank: RankOrder::Relevance,
        },
    )];
    assert!(refused(FIELDS, RAW_BLOB).contains("give it an extractor"));
    assert_eq!(<File as WorthRow>::ROW_NAME, FIELDS.name());
}

const fn postings<X: WorthExtractor>(name: &'static str, field: u16) -> IndexDecl {
    let extractor = ExtractorDecl::of::<X>();
    IndexDecl::new(name, "grep.file", IndexKind::Postings { field, extractor })
}

/// Boxes, sets, maps and binary values share the bytes kind with
/// `InlineBytes<N>` but are encodings, not content an extractor reads.
#[test]
fn computed_indexes_read_only_inline_bytes_among_byte_encoded_fields() {
    const BOX: &[IndexDecl] = &[postings::<Trigrams>("grep.by_region", 7)];
    assert!(refused(FIELDS, BOX).contains("field `region` cannot feed an extractor"));
    const SET: &[IndexDecl] = &[postings::<Trigrams>("grep.by_tags", 4)];
    assert!(refused(FIELDS, SET).contains("field `tags` cannot feed an extractor"));
    let digests = ProgramParts {
        entities: &[Digest::ENTITY],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble("grep.digests", 1, &digests).is_ok());
}

/// An extractor's name is persisted with every posting it yields.
pub struct Unnamed;

impl WorthExtractor for Unnamed {
    const NAME: &'static str = "Grep Words";

    fn extract(content: &[u8]) -> Result<Vec<Value>, Error> {
        Words::extract(content)
    }
}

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

#[derive(WorthSchema)]
#[worth(entity = "grep.digest")]
pub struct Digest {
    #[worth(index(multikey = Trigrams))]
    pub raw: InlineBytes<32>,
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

#[derive(WorthSchema)]
#[worth(entity = "bounds.first")]
pub struct First {
    pub n: i64,
}
#[derive(WorthSchema)]
#[worth(entity = "bounds.last")]
pub struct Last {
    pub n: i64,
}
#[derive(WorthSchema)]
#[worth(entity = "bounds.span")]
pub struct Span {
    #[worth(index(interval = end))]
    #[worth(weak_ref = "recorded start of the interval")]
    pub start: worth_query_decl::EntityRef<First>,
    #[worth(weak_ref = "recorded end of the interval")]
    pub end: worth_query_decl::EntityRef<Last>,
}

worth_program! {
    pub struct Bounds;
    name: "bounds", entities: [First,Last,Span],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthSchema)]
#[worth(entity = "bounds.window")]
pub struct Window {
    #[worth(index(interval = end))]
    pub start: i64,
    #[worth(sensitive)]
    pub end: i64,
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
