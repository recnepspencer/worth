//! Compile a canonical document codec using the declaration audience alone.
use crate::facade::application_schema::{
    decode_canonical_value, decode_canonical_value_with_admission, BoundaryProtocolIdentity,
    BoundaryProtocolVersion, CanonicalDocumentCodec, CanonicalRecordFormat, ValueCodecDenial,
    ValueDecodeAdmission, ValueDecodeBounds, WorthValue,
};

#[derive(WorthValue)]
#[worth_value(crate = "crate::facade::application_schema")]
struct Envelope {
    value: u32,
}

impl CanonicalDocumentCodec for Envelope {
    type Document = String;
    const FORMAT: CanonicalRecordFormat = CanonicalRecordFormat {
        record: BoundaryProtocolIdentity::new("test.declared-document"),
        version: BoundaryProtocolVersion::new(1),
    };
    const BOUNDS: ValueDecodeBounds = ValueDecodeBounds::wire_bytes(64);

    fn encoded(document: &String) -> &str {
        document
    }

    fn read(raw: &str) -> Result<String, ValueCodecDenial> {
        decode_canonical_value::<Self>(raw, Self::BOUNDS)?;
        Ok(raw.to_owned())
    }

    fn read_admitted(
        raw: &str,
        admission: &mut ValueDecodeAdmission<'_>,
    ) -> Result<String, ValueCodecDenial> {
        decode_canonical_value_with_admission::<Self>(raw, Self::BOUNDS, admission)?;
        Ok(raw.to_owned())
    }
}

#[test]
fn declaration_audience_can_define_and_read_a_native_document() {
    let text = r#"{"value":5}"#;
    let doc = Envelope::read(text).unwrap();
    assert_eq!(Envelope::encoded(&doc), text);
    assert_eq!(Envelope::FORMAT.version.get(), 1);
}
