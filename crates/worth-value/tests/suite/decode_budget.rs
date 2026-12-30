//! A decode spends a budget of input bytes, nesting depth and collection
//! items: past any of them it is refused before the work it would cost,
//! and its first refusal sticks however a decoder treats it. Items count
//! the elements of variable-length collections alone, and a writer refuses
//! a value past the stored depth or items as it writes it, so whatever it
//! writes reads back within the stored budget.

use worth_value::{
    decode_admitted, encode_column, BigInt, ColumnReader, ColumnWriter, DecodeBudget, Error,
    TypeFingerprint, WorthBinaryValue,
};

/// `T`'s wire tag followed by `payload`.
fn column<T: WorthBinaryValue>(payload: &[u8]) -> Vec<u8> {
    let mut bytes = T::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    bytes.extend_from_slice(payload);
    bytes
}

/// A value nested `0` levels deep: a 1 per level, then a 0, each level
/// read as its own value.
#[derive(Debug, PartialEq)]
struct Nest(u32);

impl WorthBinaryValue for Nest {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("test.nest", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write_tag_u8(u8::from(self.0 > 0));
        match self.0 {
            0 => Ok(()),
            deeper => out.write(&Nest(deeper - 1)),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            0 => Ok(Nest(0)),
            1 => Ok(Nest(input.read::<Nest>()?.0 + 1)),
            tag => Err(Error::UnknownTag { tag: tag.into() }),
        }
    }
}

/// A decoder that ignores a refused read and reads on.
#[derive(Debug, PartialEq)]
struct Lenient(u8);

impl WorthBinaryValue for Lenient {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("test.lenient", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write_tag_u8(self.0);
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let _ignored = input.read::<u64>();
        Ok(Lenient(input.read_tag_u8()?))
    }
}

#[test]
fn nesting_past_the_depth_budget_is_refused_before_its_decoder_runs() {
    let deepest = encode_column(&Nest(63)).unwrap();
    assert_eq!(
        decode_admitted::<Nest>(deepest.as_bytes(), DecodeBudget::STORED),
        Ok(Nest(63)),
        "64 levels fit the stored budget"
    );
    let mut past = vec![1; 64];
    past.push(0);
    let refused = Err(Error::OverBudget {
        what: "depth",
        maximum: 64,
    });
    assert_eq!(
        decode_admitted::<Nest>(&column::<Nest>(&past), DecodeBudget::STORED),
        refused
    );
    // A million levels would overflow the stack if each were entered.
    let mut hostile = vec![1; 1_000_000];
    hostile.push(0);
    assert_eq!(
        decode_admitted::<Nest>(&column::<Nest>(&hostile), DecodeBudget::STORED),
        refused
    );
}

#[test]
fn collection_items_past_the_budget_are_refused_across_nested_collections() {
    let budget = DecodeBudget::new(1024, 8, 10);
    let within = encode_column(&vec![vec![1u8; 3], vec![2u8; 4]]).unwrap();
    assert_eq!(
        decode_admitted::<Vec<Vec<u8>>>(within.as_bytes(), budget),
        Ok(vec![vec![1u8; 3], vec![2u8; 4]]),
        "2 lists and 7 bytes are 9 items"
    );
    let past = encode_column(&vec![vec![1u8; 5], vec![2u8; 4]]).unwrap();
    assert_eq!(
        decode_admitted::<Vec<Vec<u8>>>(past.as_bytes(), budget),
        Err(Error::OverBudget {
            what: "items",
            maximum: 10
        })
    );
}

#[test]
fn input_longer_than_the_byte_budget_is_refused_unread() {
    let bytes = encode_column(&5u64).unwrap();
    assert_eq!(bytes.as_bytes().len(), 16);
    assert_eq!(
        decode_admitted::<u64>(bytes.as_bytes(), DecodeBudget::new(16, 8, 0)),
        Ok(5)
    );
    assert_eq!(
        decode_admitted::<u64>(bytes.as_bytes(), DecodeBudget::new(15, 8, 0)),
        Err(Error::OverBudget {
            what: "bytes",
            maximum: 15
        })
    );
}

#[test]
fn the_first_refusal_sticks_when_a_decoder_ignores_it() {
    let refused = decode_admitted::<Lenient>(&column::<Lenient>(&[7]), DecodeBudget::STORED);
    assert_eq!(
        refused,
        Err(Error::Truncated {
            needed: 8,
            available: 1
        }),
        "the read after the ignored one answers the same refusal"
    );
}

#[test]
fn a_writer_refuses_a_value_past_the_stored_depth_or_items_as_it_writes_it() {
    let refused = Err(Error::OverBudget {
        what: "depth",
        maximum: 64,
    });
    assert_eq!(encode_column(&Nest(64)).map(|_| ()), refused);
    assert_eq!(
        encode_column(&Nest(1_000_000)).map(|_| ()),
        refused,
        "refused before a million levels would overflow the stack"
    );
    let items = usize::try_from(DecodeBudget::STORED.items()).unwrap();
    let most = encode_column(&vec![0u8; items]).unwrap();
    assert_eq!(
        decode_admitted::<Vec<u8>>(most.as_bytes(), DecodeBudget::STORED).map(|bytes| bytes.len()),
        Ok(items)
    );
    assert_eq!(
        encode_column(&vec![vec![0u8; items], vec![0u8]]).map(|_| ()),
        Err(Error::OverBudget {
            what: "items",
            maximum: DecodeBudget::STORED.items()
        }),
        "items count across nested collections"
    );
}

#[test]
fn fixed_width_arrays_and_big_integer_limbs_spend_no_items() {
    let digests = vec![[7u8; 32]; 32_768];
    let column = encode_column(&digests).unwrap();
    assert_eq!(
        decode_admitted::<Vec<[u8; 32]>>(column.as_bytes(), DecodeBudget::STORED),
        Ok(digests),
        "32768 items, not 32 more for each digest's bytes"
    );
    let limbs = usize::try_from(DecodeBudget::STORED.items()).unwrap() + 1;
    let wide = BigInt::from_limbs(false, vec![u32::MAX; limbs]).unwrap();
    let column = encode_column(&wide).unwrap();
    assert_eq!(
        decode_admitted::<BigInt>(column.as_bytes(), DecodeBudget::STORED),
        Ok(wide),
        "a big integer's limbs are bounded by its bytes"
    );
}

/// A list read on its own through `read_list`, then a tag read whatever the
/// list's read answered.
#[derive(Debug, PartialEq)]
struct Listed(Vec<u8>);

impl WorthBinaryValue for Listed {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("test.listed", 1);
    const MIN_WIRE_BYTES: usize = 5;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.0)?;
        out.write_tag_u8(7);
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let listed = input.read_list(|items: Vec<u8>| items, Vec::push);
        input.read_tag_u8()?;
        Ok(Listed(listed.unwrap_or_default()))
    }
}

/// The same list read as a `Vec<u8>`.
#[derive(Debug, PartialEq)]
struct Read(Vec<u8>);

impl WorthBinaryValue for Read {
    const FINGERPRINT: TypeFingerprint = Listed::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 5;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        Listed(self.0.clone()).encode(out)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let read = input.read::<Vec<u8>>()?;
        input.read_tag_u8()?;
        Ok(Read(read))
    }
}

#[test]
fn a_list_read_on_its_own_spends_the_depth_of_a_vector_and_its_refusal_sticks() {
    for items in [vec![], vec![1, 2, 3]] {
        let bytes = encode_column(&Listed(items.clone())).unwrap();
        for depth in 1..=3 {
            let budget = DecodeBudget::new(1024, depth, 16);
            // `Listed` sets a refusal aside and reads on: the decode
            // still answers it, as it does for the vector.
            assert_eq!(
                decode_admitted::<Listed>(bytes.as_bytes(), budget).map(|l| l.0),
                decode_admitted::<Read>(bytes.as_bytes(), budget).map(|r| r.0),
                "{} items within depth {depth}",
                items.len()
            );
        }
        let refused = Err(Error::OverBudget {
            what: "depth",
            maximum: 1,
        });
        let shallow = DecodeBudget::new(1024, 1, 16);
        assert_eq!(
            decode_admitted::<Listed>(bytes.as_bytes(), shallow).map(|l| l.0),
            refused
        );
        let deep = DecodeBudget::new(1024, 3, 16);
        assert_eq!(
            decode_admitted::<Listed>(bytes.as_bytes(), deep).map(|l| l.0),
            Ok(items)
        );
    }
}

/// The reservation `read_list` hands a decoder for a list of bytes.
#[derive(Debug, PartialEq)]
struct Reserved(usize);

impl WorthBinaryValue for Reserved {
    const FINGERPRINT: TypeFingerprint = Vec::<u8>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, _: &mut ColumnWriter) -> Result<(), Error> {
        Err(Error::OutOfRange {
            what: "a reservation",
        })
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let start = |items: Vec<u8>| (items.capacity(), items);
        let push = |(_, items): &mut (usize, Vec<u8>), item| items.push(item);
        input
            .read_list(start, push)
            .map(|(reserved, _)| Reserved(reserved))
    }
}

#[test]
fn a_list_read_on_its_own_starts_from_the_readers_bounded_reservation() {
    let reserved = |items: usize| {
        let bytes = encode_column(&vec![0u8; items]).unwrap();
        decode_admitted::<Reserved>(bytes.as_bytes(), DecodeBudget::STORED)
    };
    assert_eq!(reserved(3), Ok(Reserved(3)));
    assert_eq!(
        reserved(5_000),
        Ok(Reserved(1_024)),
        "a long list reserves no more than the verified ceiling up front"
    );
}

#[test]
fn a_single_stored_list_cannot_claim_more_than_the_stored_item_limit() {
    let count = u32::try_from(DecodeBudget::STORED.items()).unwrap() + 1;
    let mut forged = column::<Vec<u8>>(&count.to_le_bytes());
    assert!(matches!(
        decode_admitted::<Vec<u8>>(&forged, DecodeBudget::STORED),
        Err(Error::CountExceedsInput { .. })
    ));
    forged.resize(forged.len() + usize::try_from(count).unwrap(), 0);
    assert_eq!(
        decode_admitted::<Vec<u8>>(&forged, DecodeBudget::STORED),
        Err(Error::OverBudget {
            what: "items",
            maximum: 1 << 20
        })
    );
}
