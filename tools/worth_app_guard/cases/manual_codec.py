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
    Case("the fingerprint and serde renamed to raw names, used raw or plain", {
        "src/lib.rs": ("use worth_query_decl::{TypeFingerprint as r#Fp};\n"
                       "pub fn borrowed() -> Fp { u8::FINGERPRINT }\n"
                       "pub fn raw() -> r#Fp { u8::FINGERPRINT }\n"
                       "type r#Tf = worth_value::TypeFingerprint;\n"
                       "static COPY: Tf = u8::FINGERPRINT;\n"
                       "const AGAIN: Tf = u8::FINGERPRINT;\n"
                       "type Tf2 = ::worth_value::r#TypeFingerprint;\n"
                       "static TWO: Tf2 = u8::FINGERPRINT;\n"),
        "src/codec.rs": ("use serde_json as r#json;\n"
                         "use serde::{Serialize as r#Ser};\n"
                         "use worth_value::InlineBytes;\n"
                         "#[derive(Ser)]\nstruct Note { n: u8 }\n"
                         "fn put(n: &Note) -> InlineBytes { InlineBytes::new(json::to_vec(n).unwrap()) }\n"
                         "fn raw(n: &Note) -> Vec<u8> { r#json::to_vec(n).unwrap() }\n"),
    }, errors=8),
    Case("shifts inside impl generics, and fingerprint types parenthesized or after a long comment", {
        "src/lib.rs": (
            "use worth_query_decl::WorthBinaryValue;\n"
            "use worth_value::TypeFingerprint as Fp;\n"
            "pub struct Hand<T>(T);\n"
            "impl<T: From<[u8; 1 << 2]> + Into<[u8; 4]> + Copy> WorthBinaryValue for Hand<T> {}\n"
            "pub struct Pair<T>(T);\n"
            "impl<T: From<[[u8; 2 >> 1]; 4]>> worth_query_decl::FieldType for Pair<T> {}\n"
            "pub fn borrowed() -> (TypeFingerprint) { u8::FINGERPRINT }\n"
            "pub fn twice() -> ((Fp)) { u8::FINGERPRINT }\n"
            "pub fn commented() -> /* " + "a comment well past two hundred characters " * 6 + "*/\n"
            "    TypeFingerprint { u8::FINGERPRINT }\n"
            "static SPACED: // " + "a line comment well past two hundred characters " * 5 + "\n"
            "    Fp = u8::FINGERPRINT;\n"
            "type r#for = u8;\n"
            "pub struct W<F>(F);\n"
            "impl<F: Fn() -> r#for + Default> WorthBinaryValue for W<F> {}\n")}, errors=7),
    Case("a fn's own return type, tupled, parenthesized or past bracketed parameters", {"src/lib.rs": (
        "use worth_query_decl::TypeFingerprint as r#Fp;\n"
        "pub fn pair() -> (Fp, u8) { (u8::FINGERPRINT, 0) }\n"
        "pub fn twice() -> ((TypeFingerprint)) { u8::FINGERPRINT }\n"
        "pub fn sized(_: [u8; 4]) -> Fp { u8::FINGERPRINT }\n"
        "pub fn generic<F: Fn() -> u8>(_: F) -> /* " + "a comment well past two hundred characters " * 5
        + "*/ Fp { u8::FINGERPRINT }\n"
        "pub fn wrapped<F: Fn() -> (u8)>(_: F) -> Fp { u8::FINGERPRINT }\n"
        "pub trait Made { fn made() -> Fp; }\n")}, errors=6),
    Case("a fingerprint anywhere in a declared type: tuples, nesting, options and arrays", {"src/lib.rs": (
        "use worth_query_decl::TypeFingerprint as r#Fp;\n"
        "pub fn pair() -> (u8, Fp) { (0, u8::FINGERPRINT) }\n"
        "pub const PAIR: (u8, Fp) = (0, u8::FINGERPRINT);\n"
        "pub static COPY: (u8, Fp) = (0, u8::FINGERPRINT);\n"
        "pub fn nested() -> Option<(u8, Fp)> { None }\n"
        "pub fn deeper() -> (u8, (u8, worth_value::TypeFingerprint)) { (0, (0, u8::FINGERPRINT)) }\n"
        "pub static TWO: [Fp; 2] = [u8::FINGERPRINT; 2];\n"
        "pub fn both() -> (Fp, impl Fn() -> u8) { (u8::FINGERPRINT, || 0) }\n")}, errors=7),
    Case("a fingerprint static named like a constant, and names raw as keywords", {"src/lib.rs": (
        "use worth_value::TypeFingerprint as Fp;\n"
        "pub static FINGERPRINT: Fp = u8::FINGERPRINT;\n"
        "pub static IDENTITY: (u8, Fp) = (0, u8::FINGERPRINT);\n"
        "use worth_query_decl::TypeFingerprint as r#where;\n"
        "pub fn borrowed() -> r#where { u8::FINGERPRINT }\n"
        "pub fn bounded<T: Into<u8>>(t: T) -> (u8, r#where) where T: Copy { (t.into(), u8::FINGERPRINT) }\n"
        "use worth_query_decl::WorthBinaryValue as r#for;\n"
        "pub struct Hand;\n"
        "impl r#for for Hand {}\n"
        "pub fn sized<const N: usize>() -> [Fp; N] { [u8::FINGERPRINT; N] }\n"
        "use worth_query_decl::TypeFingerprint as r#impl;\n"
        "pub fn raw() -> r#impl { u8::FINGERPRINT }\n"
        "pub fn plain() -> impl Copy { 0u8 }\n")}, errors=7),
    Case("constants inside macro calls and blocks are items", {"src/lib.rs": (
        "use worth_value::TypeFingerprint as Fp;\n"
        "emit!(copy, const FOO: Fp = u8::FINGERPRINT;);\n"
        "emit!(copy, const FINGERPRINT: Fp = u8::FINGERPRINT;);\n"
        "emit!([copy, const IDENTITY: u64 = 0;]);\n"
        "emit! { copy, const BAR: (u8, Fp) = (0, u8::FINGERPRINT); }\n"
        "pub fn wrapped<F: Fn(u8, u8) -> u8, const N: usize>(_: F) -> [Fp; N] { [u8::FINGERPRINT; N] }\n"
        "pub fn compared(a: u8, b: u8) -> bool {\n"
        "    a < b && { if a > b {} const Z: Fp = u8::FINGERPRINT; true }\n"
        "}\n")}, errors=6),
    Case("const generic parameters declare no constant", {"src/lib.rs": (
        "use worth_value::TypeFingerprint as Fp;\n"
        "pub fn tag<T, const N: usize>(t: T, _: [u8; N]) -> u64 where T: Into<Fp> { t.into().wire_tag() }\n"
        "pub struct Rows<T, #[cfg(all())] const N: usize>(T) where T: Into<Fp>;\n"
        "pub struct Wrap<const FINGERPRINT: u8, T>(T) where T: Into<Fp>;\n"
        "impl<const N: usize, T: Into<Fp>> Rows<T, N> { pub fn tag(self) -> u64 { 0 } }\n"
        "pub trait Tagged<const N: usize> { fn tag(&self, _: impl Into<Fp>) -> u64; }\n"
        "pub fn spaced<T, # [cfg(all())] const N: usize>(t: T, _: [u8; N]) -> u64 where T: Into<Fp> { t.into().wire_tag() }\n"
        "pub fn noted<T, #/* why */[cfg(all())] const N: usize>(t: T) -> u64 where T: Into<Fp> { t.into().wire_tag() }\n"
        "pub fn bounded<F: Fn(u8, u8) -> u8, const N: usize>(f: F) -> u64 where F: Into<Fp> { 0 }\n"
        "pub fn shifted<T: From<[u8; 1 << 2]>, const N: usize>(t: T) -> u64 where T: Into<Fp> { 0 }\n"
        "pub trait Pair<T, const N: usize> where T: Into<Fp> {}\n"
        "impl<T, const N: usize> Pair<T, N> for Rows<T, N> where T: Into<Fp> {}\n")}),
    Case("aliases spaced, parenthesized, or renamed through a grouped self", {"src/lib.rs": (
        "type r#Tf = ::worth_query_decl :: r#TypeFingerprint;\n"
        "static A: Tf = u8::FINGERPRINT;\n"
        "use worth_value::TypeFingerprint as r#Fp;\n"
        "type r#Tw = ((r#Fp));\n"
        "static B: Tw = u8::FINGERPRINT;\n"
        "use worth_query_decl::{TypeFingerprint::{self as r#Tfp}, FieldType};\n"
        "static C: Tfp = u8::FINGERPRINT;\n")}, errors=3),
    Case("callbacks returning a fingerprint, as parameters, bounds and types", {"src/lib.rs": (
        "use worth_query_decl::TypeFingerprint as r#Fp;\n"
        "pub fn tag(f: fn() -> (Fp, u8)) -> u64 { f().0.wire_tag() }\n"
        "pub fn tag2(f: impl Fn() -> (Fp)) -> u64 { f().wire_tag() }\n"
        "pub fn tag3<F>(f: F) -> u64 where F: Fn() -> Fp { f().wire_tag() }\n"
        "pub fn tag4<F: Fn() -> Fp>(f: F) -> u64 { f().wire_tag() }\n"
        "pub type Make = fn() -> Fp;\n"
        "type Tuple = (Fp, u8);\n"
        "pub fn maker() -> impl Fn() -> Fp { || u8::FINGERPRINT }\n"
        "pub fn consumer() -> impl Fn(Fp) -> u64 { |f| f.wire_tag() }\n"
        "pub const MAKE: fn() -> (u8, Fp) = || (0, u8::FINGERPRINT);\n"
        "pub fn boxed() -> Box<dyn Fn() -> Vec<Fp> + Send> { Box::new(Vec::new) }\n"
        "pub fn tag5<T>(t: T) -> u64 where T: Into<Fp> { t.into().wire_tag() }\n"
        "pub fn raw_maker() -> impl r#Fn() -> Fp { || u8::FINGERPRINT }\n"
        "pub fn raw_mut() -> impl r#FnMut(Fp) -> u8 { |_| 0 }\n"
        "pub fn raw_once() -> Box<dyn r#FnOnce() -> (u8, Fp)> { Box::new(|| (0, u8::FINGERPRINT)) }\n"
        "pub fn raw_arg(f: impl r#Fn() -> Fp) -> (u64, impl r#Fn(Fp) -> u8) { (f().wire_tag(), |_| 0) }\n")}),
    Case("derived codecs, bounds and reading a derived fingerprint", {"src/lib.rs": (
        DERIVED + "pub fn tag() -> u64 { Reading::FINGERPRINT.wire_tag() }\n"
        "pub fn same<T: WorthBinaryValue>() -> bool { <T as FieldType>::IDENTITY.evolves() }\n"
        "pub fn field<T>(_: T) where T: FieldType {}\n"
        "impl<T: FieldType + Clone> std::fmt::Display for Wrap<T> {}\n"
        "pub struct Wrap<T>(T);\n"
        "pub fn each<T: FieldType>(items: &[T]) { for _ in items {} }\n"
        "impl<T> Wrap<T> { pub fn take(_: impl WorthBinaryValue) {} }\n"
        "pub fn made() -> impl FieldType + Send { for _ in 0..1 {} 0u8 }\n"
        "impl<T> Wrap<T> where T: for<'a> Fn(&'a [u8; 4]) {}\n"
        "impl<T: From<[u8; 1 << 2]>> std::fmt::Debug for Wrap<T> {}\n"
        "use std::sync::Arc as r#Shared;\n"
        "pub fn shared() -> (Shared<u8>, u64) { (Shared::new(0), Reading::FINGERPRINT.wire_tag()) }\n")}),
    Case("serde away from columns, and codecs in comments, strings and tests", {
        "src/api.rs": ("#[derive(serde::Serialize)]\npub struct Reply { ok: bool }\n"
                       "pub fn body(r: &Reply) -> String { serde_json::to_string(r).unwrap() }\n"),
        "src/lib.rs": ("// impl WorthBinaryValue for Hand {} keeps a ColumnWriter\n"
                       "const S: &str = \"const FINGERPRINT: TypeFingerprint\";\n"
                       "#[cfg(test)]\nmod tests { impl worth_query_decl::FieldType for Probe {} }\n"),
        "tests/suite.rs": "impl worth_query_decl::WorthBinaryValue for Probe {}\n",
    }),
]
