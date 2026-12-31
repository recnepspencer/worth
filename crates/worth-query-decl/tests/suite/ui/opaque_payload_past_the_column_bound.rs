use worth_query_decl::{lowering::TypeFingerprint, WorthBinaryValue};

// One byte more than a column can hold after its wire tag and length.
#[derive(WorthBinaryValue)]
#[worth(name = "acme.archive", opaque(layout = 1, max_bytes = 4294967279))]
pub struct Archive(pub Vec<u8>);

const ARCHIVE: TypeFingerprint = <Archive as WorthBinaryValue>::FINGERPRINT;

fn main() {
    let _ = ARCHIVE;
}
