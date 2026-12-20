//! A stored cell decodes within the depth its encoding spends: its fields
//! are one list, a level below the cell, on both sides. A cell nested as
//! deep as a writer admits reads back; one level deeper, which a writer
//! refuses, a reader refuses too, even with no field to read.

use worth_relational::{cell, StoredCell};
use worth_value::{
    decode_admitted, encode_column, ColumnReader, ColumnWriter, DecodeBudget, Error,
    TypeFingerprint, WorthBinaryValue,
};

/// An empty cell under `0` levels: a 1 per level, then a 0 and the cell.
#[derive(Debug, PartialEq)]
struct Nested(u32);

impl WorthBinaryValue for Nested {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("test.nested_cell", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write_tag_u8(u8::from(self.0 > 0));
        match self.0 {
            0 => out.write(&cell(Vec::new())),
            deeper => out.write(&Nested(deeper - 1)),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            0 => input.read::<StoredCell>().map(|_| Nested(0)),
            1 => Ok(Nested(input.read::<Nested>()?.0 + 1)),
            tag => Err(Error::UnknownTag { tag: tag.into() }),
        }
    }
}

#[test]
fn an_empty_cell_one_level_past_what_a_writer_admits_is_refused_by_its_reader() {
    let deepest = (0..)
        .find(|levels| encode_column(&Nested(levels + 1)).is_err())
        .unwrap();
    let written = encode_column(&Nested(deepest)).unwrap();
    assert_eq!(written.decode(), Ok(Nested(deepest)));
    let refused = Err(Error::OverBudget {
        what: "depth",
        maximum: u64::from(DecodeBudget::STORED.depth()),
    });
    assert_eq!(encode_column(&Nested(deepest + 1)).map(|_| ()), refused);

    // The same bytes one level deeper, as no writer produces them.
    let empty = encode_column(&cell(Vec::new())).unwrap().into_vec();
    let mut deeper = Nested::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    deeper.extend(std::iter::repeat_n(1, deepest as usize + 1));
    deeper.push(0);
    deeper.extend_from_slice(&empty[8..]);
    assert_eq!(
        decode_admitted::<Nested>(&deeper, DecodeBudget::STORED).map(|_| ()),
        refused
    );
}

#[test]
fn scalar_aspects_keep_their_wire_image_and_lists_share_the_column_budget() {
    use worth_value::Value;
    let scalar = cell(vec![Value::UInt(42)]);
    let mut image = StoredCell::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
    image.extend(1_u32.to_le_bytes());
    image.push(0); // inline
    image.extend_from_slice(&encode_column(&Value::UInt(42)).unwrap().as_bytes()[8..]);
    assert_eq!(encode_column(&scalar).unwrap().as_bytes(), image);
    let fields = cell(vec![Value::UInt(4), Value::UInt(2)]);
    let cells = vec![scalar, fields.clone(), fields];
    let bytes = encode_column(&cells).unwrap();
    let budget = |items| DecodeBudget::new(bytes.as_bytes().len(), 64, items);
    // Three cells and two variable-length pairs. The scalar has fixed arity.
    assert_eq!(decode_admitted(bytes.as_bytes(), budget(7)), Ok(cells));
    assert_eq!(
        decode_admitted::<Vec<StoredCell>>(bytes.as_bytes(), budget(6)),
        Err(Error::OverBudget {
            what: "items",
            maximum: 6
        })
    );
}
