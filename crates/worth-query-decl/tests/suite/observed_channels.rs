//! The channel identity binds its shape, name and capacity to one program.
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, Error, ObservedChannelDecl, ProgramDecl,
    RebacPolicy, WorthBinaryValue, WorthObservedChannel,
};

#[derive(Debug, PartialEq, WorthObservedChannel)]
#[worth(
    observed = "cell.health",
    max_entries = 16384,
    max_bytes = 64,
    stale_after_micros = 15000000
)]
struct Health {
    free_millis: u32,
    ready: bool,
}

#[derive(WorthObservedChannel)]
#[worth(
    observed = "cell.health",
    max_entries = 1,
    max_bytes = 16,
    stale_after_micros = 10
)]
struct Label(BoundedString<32>);

#[test]
fn reports_are_canonical_bounded_columns_and_names_are_unique() {
    let value = Health {
        free_millis: 0x1234,
        ready: true,
    };
    let mut expected = Health::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    expected.extend([0x34, 0x12, 0, 0, 1]);
    assert_eq!(value.encode_report().unwrap(), expected);
    assert_eq!(Health::decode_report(&expected).unwrap(), value);
    assert!(Label::decode_report(&expected).is_err());
    expected.push(0);
    assert!(Health::decode_report(&expected).is_err());
    let label = Label(BoundedString::new("abcde").unwrap());
    let oversized = worth_query_decl::encode_column(&label).unwrap();
    assert_eq!(oversized.as_bytes().len(), Label::MAX_BYTES + 1);
    assert!(label.encode_report().is_err());
    assert!(Label::decode_report(oversized.as_bytes()).is_err());

    worth_program! {
        struct Duplicate;
        name: "cell.program", observed: [Health, Label],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    assert_ne!(
        ObservedChannelDecl::of::<Health>(),
        ObservedChannelDecl::of::<Label>()
    );
    assert!(
        matches!(ProgramDecl::of::<Duplicate>(), Err(Error::DuplicateName { name }) if name == Health::NAME)
    );
}

#[test]
fn assembly_rejects_an_impossible_width_or_interval() {
    #[derive(WorthObservedChannel)]
    #[worth(
        observed = "cell.narrow",
        max_entries = 1,
        max_bytes = 8,
        stale_after_micros = 1
    )]
    struct Narrow(bool);
    #[derive(WorthObservedChannel)]
    #[worth(
        observed = "cell.long",
        max_entries = 1,
        max_bytes = 9,
        stale_after_micros = 9223372036854775808
    )]
    struct Long(bool);
    const NARROW: &[ObservedChannelDecl] = &[ObservedChannelDecl::of::<Narrow>()];
    const LONG: &[ObservedChannelDecl] = &[ObservedChannelDecl::of::<Long>()];
    for entries in [NARROW, LONG] {
        let parts = worth_query_decl::ProgramParts {
            observed: entries,
            ..worth_query_decl::ProgramParts::EMPTY
        };
        let result = worth_query_decl::ProgramDecl::assemble("cell.program", 1, &parts);
        assert!(matches!(result, Err(Error::InvalidDeclaration { .. })));
    }
}
