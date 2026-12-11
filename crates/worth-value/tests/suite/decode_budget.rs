//! A decode spends a budget of input bytes, nesting depth and collection
//! items: past any of them it is refused before the work it would cost,
//! and its first refusal sticks however a decoder treats it.

use worth_value::{
    decode_admitted, encode_column, ColumnReader, ColumnWriter, DecodeBudget, Error,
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
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("test.nest", 1);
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
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("test.lenient", 1);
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
    let past = encode_column(&Nest(64)).unwrap();
    let refused = Err(Error::OverBudget {
        what: "depth",
        maximum: 64,
    });
    assert_eq!(
        decode_admitted::<Nest>(past.as_bytes(), DecodeBudget::STORED),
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
