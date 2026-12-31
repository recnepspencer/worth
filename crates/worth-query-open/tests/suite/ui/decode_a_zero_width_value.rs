use worth_query_decl::{lowering::decode_evolved};
use worth_query_decl::lowering::{decode_admitted, DecodeBudget};

// A value that could decode from no bytes would let a length prefix claim
// unbounded work.
fn main() {
    let _ = decode_admitted::<[u8; 0]>(&[], DecodeBudget::STORED);
    let _ = decode_evolved::<[u8; 0]>(&[], DecodeBudget::STORED);
}
