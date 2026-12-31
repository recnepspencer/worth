use worth_query_decl::{lowering::ColumnReader, lowering::ColumnWriter, lowering::TypeFingerprint, WorthBinaryValue};
use worth_query_decl::lowering::{ValueError};
pub struct Manual(u32);
impl WorthBinaryValue for Manual {
    const FINGERPRINT: TypeFingerprint = u32::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 4;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> { out.write(&self.0) }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> { input.read().map(Self) }
}
#[derive(WorthBinaryValue)]
#[worth(name = "stock.note", structural)]
pub struct Note {
    pub quantity: Manual,
}

fn main() {}
