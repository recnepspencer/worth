//! An opaque payload is admitted against the whole column before any of it
//! is reserved or copied: refused past its own bound, and past the column
//! bound together with what the column already holds.

use worth_value::{ColumnWriter, Error, InlineBytes};

#[test]
fn a_payload_taking_the_column_past_its_bound_is_refused_before_it_is_copied() {
    let mut out = ColumnWriter::default();
    out.write_opaque(&[7; 16], 16)
        .expect("a payload within both bounds is written");
    // Zeroed and never touched, so it stays virtual: the refusal comes
    // before a byte of it is copied.
    let largest = vec![0u8; ColumnWriter::MAX_OPAQUE_BYTES];
    assert_eq!(
        out.write_opaque(&largest, ColumnWriter::MAX_OPAQUE_BYTES),
        Err(Error::TooLarge {
            length: (4 + 16) + 4 + ColumnWriter::MAX_OPAQUE_BYTES,
            maximum: InlineBytes::MAXIMUM_LENGTH,
        })
    );
    assert_eq!(
        out.write_opaque(&[0; 17], 16),
        Err(Error::TooLarge {
            length: 17,
            maximum: 16
        })
    );
    // The column bound leaves room for exactly a wire tag and a length.
    assert_eq!(
        ColumnWriter::MAX_OPAQUE_BYTES + 8 + 4,
        InlineBytes::MAXIMUM_LENGTH
    );
}
