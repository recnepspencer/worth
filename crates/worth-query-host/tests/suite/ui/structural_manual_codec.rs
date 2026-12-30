use worth_query_decl::{ColumnReader, ColumnWriter, TypeFingerprint, ValueError, WorthBinaryValue};
pub struct Manual(u32);
impl WorthBinaryValue for Manual {
    const FINGERPRINT: TypeFingerprint = u32::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 4;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> { out.write(&self.0) }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> { input.read().map(Self) }
}
#[derive(WorthBinaryValue)]
#[worth(namespace = "stock.note", structural)]
pub struct Note {
    pub quantity: Manual,
}

fn main() {}
