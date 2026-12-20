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
        errors=3),
    Case("absolute paths, raw names and delimiters inside impl generics", {"src/lib.rs": (
        "use worth_query_decl::WorthBinaryValue as Codec;\n"
        "use worth_value::TypeFingerprint as Fp;\n"
        "pub struct Hand<T>(T);\n"
        "impl<T: From<[u8; 4]> + Into<[u8; 4]> + Copy> Codec for Hand<T> {}\n"
        "pub(crate) fn borrowed() -> ::worth_query_decl::TypeFingerprint { u8::FINGERPRINT }\n"
        "pub struct Raw;\n"
        "impl Raw { const r#FINGERPRINT: Fp = u8::FINGERPRINT; }\n"
        "impl Raw { const r#IDENTITY: u64 = 0; }\n"
        "pub struct Block<const N: usize>;\n"
        "impl<const N: usize> worth_query_decl::FieldType for Block<{ N }> {}\n"
        "pub struct Lazy<F>(F);\n"
        "impl<F: Fn() -> u8> ::worth_query_decl::r#FieldType for Lazy<F> {}\n")}, errors=6),
    Case("serde renamed, alone or in a grouped use, beside a column", {"src/codec.rs": (
        "use serde_json as json;\n"
        "use serde::{Serialize as Ser, Deserialize as De};\n"
        "use worth_value::InlineBytes;\n"
        "#[derive(Ser, De)]\nstruct Note { n: u8 }\n"
        "fn put(n: &Note) -> InlineBytes { InlineBytes::new(json::to_vec(n).unwrap()) }\n")},
        errors=3),
    Case("derived codecs, bounds and reading a derived fingerprint", {"src/lib.rs": (
        DERIVED + "pub fn tag() -> u64 { Reading::FINGERPRINT.wire_tag() }\n"
        "pub fn same<T: WorthBinaryValue>() -> bool { <T as FieldType>::IDENTITY.evolves() }\n"
        "pub fn field<T>(_: T) where T: FieldType {}\n"
        "impl<T: FieldType + Clone> std::fmt::Display for Wrap<T> {}\n"
        "pub struct Wrap<T>(T);\n"
        "pub fn each<T: FieldType>(items: &[T]) { for _ in items {} }\n"
        "impl<T> Wrap<T> { pub fn take(_: impl WorthBinaryValue) {} }\n"
        "pub fn made() -> impl FieldType + Send { for _ in 0..1 {} 0u8 }\n"
        "impl<T> Wrap<T> where T: for<'a> Fn(&'a [u8; 4]) {}\n")}),
    Case("serde away from columns, and codecs in comments, strings and tests", {
        "src/api.rs": ("#[derive(serde::Serialize)]\npub struct Reply { ok: bool }\n"
                       "pub fn body(r: &Reply) -> String { serde_json::to_string(r).unwrap() }\n"),
        "src/lib.rs": ("// impl WorthBinaryValue for Hand {} keeps a ColumnWriter\n"
                       "const S: &str = \"const FINGERPRINT: TypeFingerprint\";\n"
                       "#[cfg(test)]\nmod tests { impl worth_query_decl::FieldType for Probe {} }\n"),
        "tests/suite.rs": "impl worth_query_decl::WorthBinaryValue for Probe {}\n",
    }),
]
