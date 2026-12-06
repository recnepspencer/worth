//! Entity membership of a seeded one-of.
//!
//! A seed takes a one-of value of its own entity.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     declaration::application_schema::fragment::*,
//!     primary_graph::WorthQueryApplicationEntitySeed,
//! };
//! struct Sheet;
//! impl Entity for Sheet {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sheet";
//!     type Aspects = (Exclusive<KindCases>,);
//!     type Relations = ();
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = NoBindings;
//!     type Members = (Sheet,);
//! }
//! struct Kind;
//! struct KindCases;
//! impl OneOf for KindCases {
//!     type Row = Kind;
//!     type Cases = ();
//! }
//! impl DeclaredOneOf for KindCases {
//!     const NAME: &'static str = "KindCases";
//!     type Fragment = Drawings;
//!     type Entity = Sheet;
//! }
//! impl WorthQueryOneOfValue<Drawings, Sheet> for Kind {
//!     type Group = KindCases;
//!     fn visit_case<V: OneOfCaseVisitor<Drawings>>(&self, _: V) -> V::Output {
//!         unreachable!()
//!     }
//! }
//! fn seeded<S>(
//!     seed: WorthQueryApplicationEntitySeed<S, Sheet>,
//!     kind: &Kind,
//! ) -> WorthQueryApplicationEntitySeed<S, Sheet> {
//!     seed.one_of(kind)
//! }
//! ```
//!
//! It takes no value of another entity.
//!
//! ```compile_fail,E0277
//! use worth_query_host::facade::{
//!     declaration::application_schema::fragment::*,
//!     primary_graph::WorthQueryApplicationEntitySeed,
//! };
//! struct Sheet;
//! impl Entity for Sheet {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sheet";
//!     type Aspects = (Exclusive<KindCases>,);
//!     type Relations = ();
//! }
//! struct Ledger;
//! impl Entity for Ledger {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "ledger";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = NoBindings;
//!     type Members = (Sheet, Ledger);
//! }
//! struct Kind;
//! struct KindCases;
//! impl OneOf for KindCases {
//!     type Row = Kind;
//!     type Cases = ();
//! }
//! impl DeclaredOneOf for KindCases {
//!     const NAME: &'static str = "KindCases";
//!     type Fragment = Drawings;
//!     type Entity = Sheet;
//! }
//! impl WorthQueryOneOfValue<Drawings, Sheet> for Kind {
//!     type Group = KindCases;
//!     fn visit_case<V: OneOfCaseVisitor<Drawings>>(&self, _: V) -> V::Output {
//!         unreachable!()
//!     }
//! }
//! fn seeded<S>(
//!     seed: WorthQueryApplicationEntitySeed<S, Ledger>,
//!     kind: &Kind,
//! ) -> WorthQueryApplicationEntitySeed<S, Ledger> {
//!     seed.one_of(kind)
//! }
//! ```
