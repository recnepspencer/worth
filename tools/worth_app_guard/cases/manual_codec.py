from worth_app_guard.cases import Case

DERIVED = ("use worth_query_decl::{FieldType, WorthBinaryValue};\n"
           "#[derive(WorthBinaryValue)]\n#[worth(namespace = \"acme.reading\")]\n"
           "pub struct Reading { pub celsius: i32 }\n")

CASES = [
    Case("a hand-written codec delegating another type's fingerprint", {"src/lib.rs": (
        DERIVED + "pub struct Alias;\n"
        "impl WorthBinaryValue for Alias {\n"
        "    const FINGERPRINT: worth_value::TypeFingerprint = <Reading as WorthBinaryValue>::FINGERPRINT;\n"
        "}\n")}, errors=1),
    Case("hand-written codec impls, renamed, qualified and generic", {"src/lib.rs": (
        "use worth_query_decl::WorthBinaryValue as Wbv;\n"
        "pub struct A; pub struct B<T>(T); pub struct C;\n"
        "impl ::worth_query_decl::WorthBinaryValue for A {}\n"
        "impl<T: Clone> worth_query_decl::FieldType for B<T> {}\n"
        "impl Wbv for C {}\n")}, errors=3),
    Case("derived codecs, bounds and reading a derived fingerprint", {"src/lib.rs": (
        DERIVED + "pub fn tag() -> u64 { Reading::FINGERPRINT.wire_tag() }\n"
        "pub fn same<T: WorthBinaryValue>() -> bool { <T as FieldType>::IDENTITY.evolves() }\n"
        "pub struct Wrap<T>(T);\n"
        "impl<T: FieldType + Clone> std::fmt::Display for Wrap<T> {}\n"
        "impl<T> Wrap<T> where T: FieldType { pub fn take(_: impl WorthBinaryValue) {} }\n"
        "mod other { pub trait Wbv {} pub struct D; impl Wbv for D {} }\n")}),
    Case("codecs in comments, strings and tests", {
        "src/lib.rs": ("// impl WorthBinaryValue for Hand {}\n"
                       "const S: &str = \"impl FieldType for Hand {}\";\n"
                       "#[cfg(test)]\nmod tests { impl worth_query_decl::FieldType for Probe {} }\n"),
        "tests/suite.rs": "impl worth_query_decl::WorthBinaryValue for Probe {}\n",
    }),
]
