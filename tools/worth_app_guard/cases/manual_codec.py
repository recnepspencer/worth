from worth_app_guard.cases import Case

DERIVED = ("use worth_query_decl::{FieldType, WorthBinaryValue};\n"
           "#[derive(WorthBinaryValue)]\n#[worth(namespace = \"acme.reading\")]\n"
           "pub struct Reading { pub celsius: i32 }\n")

CASES = [
    Case("hand-written codec impls, renamed, qualified and generic", {"src/lib.rs": (
        "use worth_query_decl::WorthBinaryValue as Codec;\n"
        "struct A; struct B<T>(T); struct C;\n"
        "impl worth_query_decl::WorthBinaryValue for A {}\n"
        "impl<T: Clone> worth_query_decl::FieldType for B<T> {}\n"
        "impl Codec for C {}\n")}, errors=3),
    Case("a fingerprint delegated to another type, as a constant or a function", {"src/lib.rs": (
        DERIVED + "pub struct Alias;\n"
        "impl WorthBinaryValue for Alias {\n"
        "    const FINGERPRINT: worth_value::TypeFingerprint = <Reading as WorthBinaryValue>::FINGERPRINT;\n"
        "}\n"
        "use worth_value::TypeFingerprint as Fp;\n"
        "pub fn borrowed() -> Fp { <Reading as WorthBinaryValue>::FINGERPRINT }\n"
        "static COPY: TypeFingerprint = Reading::FINGERPRINT;\n")}, errors=4),
    Case("serde bytes written beside a column", {"src/codec.rs": (
        "use worth_value::{ColumnWriter, InlineBytes};\n"
        "#[derive(serde::Serialize, serde::Deserialize)]\nstruct Wire { a: u8 }\n"
        "fn put(w: &Wire) -> InlineBytes { InlineBytes::new(bincode::serialize(w).unwrap()) }\n")},
        errors=2),
    Case("derived codecs, bounds and reading a derived fingerprint", {"src/lib.rs": (
        DERIVED + "pub fn tag() -> u64 { Reading::FINGERPRINT.wire_tag() }\n"
        "pub fn same<T: WorthBinaryValue>() -> bool { <T as FieldType>::IDENTITY.evolves() }\n"
        "pub fn field<T>(_: T) where T: FieldType {}\n"
        "impl<T: FieldType + Clone> std::fmt::Display for Wrap<T> {}\n"
        "pub struct Wrap<T>(T);\n"
        "pub fn each<T: FieldType>(items: &[T]) { for _ in items {} }\n")}),
    Case("serde away from columns, and codecs in comments, strings and tests", {
        "src/api.rs": ("#[derive(serde::Serialize)]\npub struct Reply { ok: bool }\n"
                       "pub fn body(r: &Reply) -> String { serde_json::to_string(r).unwrap() }\n"),
        "src/lib.rs": ("// impl WorthBinaryValue for Hand {} keeps a ColumnWriter\n"
                       "const S: &str = \"const FINGERPRINT: TypeFingerprint\";\n"
                       "#[cfg(test)]\nmod tests { impl worth_query_decl::FieldType for Probe {} }\n"),
        "tests/suite.rs": "impl worth_query_decl::WorthBinaryValue for Probe {}\n",
    }),
]
