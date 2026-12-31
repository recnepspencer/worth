// A long field's reference is minted only where a row's bytes are
// classified: no embedder names a blob as the bytes of a field.
use worth_query_decl::lowering::BlobRef;
use worth_relational::{SpillKind, SpillRef};

fn main() {
    let blob = BlobRef::new([1; 32], [1; 32], 16_384);
    let _ = SpillRef {
        kind: SpillKind::Bytes,
        blob,
    };
}
