#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use worth_query_decl::facade::{
    application_schema::{
        fragment::Scalar, ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
        ApplicationValue, ApplicationValueDecodeDenial, ApplicationValueEncodeDenial,
        ValueCodecDenial,
    },
    InlineBytes, WorthBinaryValue,
};

#[derive(Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "dispatch.window")]
struct Window(u16, [i8; 2]);

#[derive(Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "dispatch.command", tag_repr = u16, max_bytes = 128)]
enum Command {
    #[worth_binary(tag = 300)]
    Cancel,
    #[worth_binary(tag = 8)]
    Dispatch(String, Option<Window>),
    #[worth_binary(tag = 3)]
    Schedule {
        flags: BTreeSet<u16>,
        revisions: BTreeMap<u16, u8>,
        labels: Vec<String>,
        context: InlineBytes,
    },
}

mod codecs {
    use super::{Command, Window};
    use worth_query_decl::facade::{worth_query_binary_bindings, worth_query_native_scalar_bindings};

    worth_query_native_scalar_bindings!(pub(super) Codecs);
    worth_query_binary_bindings!(Codecs; Command, Window);
}
use codecs::Codecs;

fn raw(bytes: &[u8]) -> ApplicationValue {
    ApplicationValue::InlineBytes(InlineBytes::try_new(bytes.to_owned()).unwrap())
}

fn refusal<T: std::fmt::Debug>(
    result: Result<T, ApplicationValueDecodeDenial>,
    expected: ValueCodecDenial,
) {
    assert!(matches!(
        result,
        Err(ApplicationValueDecodeDenial::Canonical { cause, .. }) if cause == expected
    ));
}

#[test]
fn registered_binary_columns_have_stable_tags_and_little_endian_fields() {
    type Binding = <Codecs as Scalar<Command>>::Binding;
    let entries = [
        (Command::Cancel, raw(&[0x2c, 0x01])),
        (
            Command::Dispatch("AB".into(), Some(Window(0x0201, [-1, 2]))),
            raw(&[8, 0, 2, 0, 0, 0, b'A', b'B', 1, 1, 2, 0xff, 2]),
        ),
        (
            Command::Schedule {
                flags: BTreeSet::from([1, 256]),
                revisions: BTreeMap::from([(7, 9), (8, 10)]),
                labels: vec!["Z".into()],
                context: InlineBytes::try_new(vec![0xff, 0]).unwrap(),
            },
            raw(&[
                3, 0, 2, 0, 0, 0, 1, 0, 0, 1, 2, 0, 0, 0, 7, 0, 9, 8, 0, 10, 1, 0, 0, 0, 1, 0, 0,
                0, b'Z', 2, 0, 0, 0, 0xff, 0,
            ]),
        ),
    ];
    for (value, bytes) in entries {
        assert_eq!(Binding::encode(&value).unwrap(), bytes);
        assert_eq!(Binding::decode(&bytes).unwrap(), value);
    }
}

#[derive(Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "dispatch.flags", max_bytes = 16)]
struct Flags(BTreeSet<u8>);

#[derive(Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "dispatch.revisions", max_bytes = 16)]
struct Revisions(BTreeMap<u8, u8>);

#[test]
fn ordered_collections_refuse_duplicate_and_descending_keys() {
    for (first, second) in [(4, 4), (4, 3)] {
        refusal(
            FlagsBinding::decode(&raw(&[2, 0, 0, 0, first, second])),
            ValueCodecDenial::NonCanonicalEncoding,
        );
        refusal(
            RevisionsBinding::decode(&raw(&[2, 0, 0, 0, first, 10, second, 11])),
            ValueCodecDenial::NonCanonicalEncoding,
        );
    }
    assert_eq!(
        FlagsBinding::decode(&raw(&[2, 0, 0, 0, 3, 4])).unwrap(),
        Flags(BTreeSet::from([3, 4]))
    );
    assert_eq!(
        RevisionsBinding::decode(&raw(&[2, 0, 0, 0, 3, 10, 4, 11])).unwrap(),
        Revisions(BTreeMap::from([(3, 10), (4, 11)])),
    );
}

#[derive(Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "dispatch.payload", max_bytes = 8)]
struct Payload(Vec<u8>);

#[test]
fn count_and_byte_ceiling_refuse_before_allocating_and_trailing_bytes_refuse() {
    let mut allocated = 0;
    refusal(
        PayloadBinding::decode_admitted(&raw(&[0xff; 4]), &mut |_, bytes| {
            allocated += bytes;
            Ok(())
        }),
        ValueCodecDenial::SequenceLength,
    );
    assert_eq!(allocated, 0);
    refusal(
        PayloadBinding::decode(&raw(&[1, 0, 0, 0, 6, 7])),
        ValueCodecDenial::TrailingBytes,
    );
    refusal(
        PayloadBinding::decode(&raw(&[5, 0, 0, 0, 1, 2, 3, 4, 5])),
        ValueCodecDenial::WireBytes,
    );
    assert!(matches!(
        PayloadBinding::encode(&Payload(vec![1, 2, 3, 4, 5])),
        Err(ApplicationValueEncodeDenial::Canonical {
            cause: ValueCodecDenial::WireBytes,
            ..
        })
    ));
    assert_eq!(
        PayloadBinding::decode(&raw(&[4, 0, 0, 0, 1, 2, 3, 4])).unwrap(),
        Payload(vec![1, 2, 3, 4])
    );
}

#[derive(Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "dispatch.empty")]
struct Empty;

#[test]
fn a_unit_struct_has_exactly_zero_wire_bytes() {
    assert_eq!(EmptyBinding::encode(&Empty).unwrap(), raw(&[]));
    assert_eq!(EmptyBinding::decode(&raw(&[])).unwrap(), Empty);
    refusal(
        EmptyBinding::decode(&raw(&[0])),
        ValueCodecDenial::WireBytes,
    );
}
