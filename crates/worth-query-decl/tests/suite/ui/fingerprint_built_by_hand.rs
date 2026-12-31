use worth_query_decl::lowering::TypeFingerprint;

const POINT: TypeFingerprint = TypeFingerprint::new("acme.point", 1);

fn main() {
    let _ = POINT;
}
