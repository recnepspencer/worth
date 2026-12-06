//! Predecessor reads through a fragment view.
//! A predecessor's view reads its own entities, and a current view its own.
//! ```no_run
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::*,
//! };
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! struct Sketch;
//! impl Entity for Sketch {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sketch";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Element;
//! impl Entity for Element {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "element";
//!     type Aspects = ();
//!     type Relations = (ElementOf,);
//! }
//! struct ElementOf;
//! impl Relation for ElementOf {
//!     const NAME: &'static str = "element_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for ElementOf {
//!     type From = Element;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch, Element);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn refused<S, O>(
//!     old: &mut BeforeDecisionReader<'_, '_, '_, S, O>,
//!     before: &BeforeEntity<S, Sketch>,
//!     current: &mut View<'_, Drawings, Reading<'_>>,
//!     now: &ObservedEntity<Sketch>,
//!     writing: &mut View<'_, Drawings, Writing<'_>>,
//!     target: &ObservedTarget<Sketch>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//! {
//!     let mut view = old.fragment(Drawings)?;
//!     let _: Vec<ObservedEntity<Element, BeforeBasis>> =
//!         view.owned_children(&before.for_fragment(), ElementOf)?;
//!     current.owned_children(now, ElementOf)?;
//!     current.target(now)?;
//!     writing.target(target)?;
//!     Ok(())
//! }
//! ```
//! A candidate view takes no predecessor entity as a writable target.
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::*,
//! };
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! struct Sketch;
//! impl Entity for Sketch {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sketch";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Element;
//! impl Entity for Element {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "element";
//!     type Aspects = ();
//!     type Relations = (ElementOf,);
//! }
//! struct ElementOf;
//! impl Relation for ElementOf {
//!     const NAME: &'static str = "element_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for ElementOf {
//!     type From = Element;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch, Element);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn refused<S, O>(
//!     old: &mut BeforeDecisionReader<'_, '_, '_, S, O>,
//!     before: &BeforeEntity<S, Sketch>,
//!     writing: &mut View<'_, Drawings, Writing<'_>>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//! {
//!     old.fragment(Drawings)?;
//!     writing.target(&before.for_fragment())?;
//!     Ok(())
//! }
//! ```
//! A current view issues no writable target from one.
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::*,
//! };
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! struct Sketch;
//! impl Entity for Sketch {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sketch";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Element;
//! impl Entity for Element {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "element";
//!     type Aspects = ();
//!     type Relations = (ElementOf,);
//! }
//! struct ElementOf;
//! impl Relation for ElementOf {
//!     const NAME: &'static str = "element_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for ElementOf {
//!     type From = Element;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch, Element);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn refused<S, O>(
//!     old: &mut BeforeDecisionReader<'_, '_, '_, S, O>,
//!     before: &BeforeEntity<S, Sketch>,
//!     current: &mut View<'_, Drawings, Reading<'_>>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//! {
//!     old.fragment(Drawings)?;
//!     current.target(&before.for_fragment())?;
//!     Ok(())
//! }
//! ```
//! Nor does a current view read one.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::*,
//! };
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! struct Sketch;
//! impl Entity for Sketch {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sketch";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Element;
//! impl Entity for Element {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "element";
//!     type Aspects = ();
//!     type Relations = (ElementOf,);
//! }
//! struct ElementOf;
//! impl Relation for ElementOf {
//!     const NAME: &'static str = "element_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for ElementOf {
//!     type From = Element;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch, Element);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn refused<S, O>(
//!     old: &mut BeforeDecisionReader<'_, '_, '_, S, O>,
//!     before: &BeforeEntity<S, Sketch>,
//!     current: &mut View<'_, Drawings, Reading<'_>>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//! {
//!     old.fragment(Drawings)?;
//!     current.owned_children(&before.for_fragment(), ElementOf)?;
//!     Ok(())
//! }
//! ```
//!
//! A predecessor's own view issues no writable target.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::*,
//! };
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! struct Sketch;
//! impl Entity for Sketch {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sketch";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Element;
//! impl Entity for Element {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "element";
//!     type Aspects = ();
//!     type Relations = (ElementOf,);
//! }
//! struct ElementOf;
//! impl Relation for ElementOf {
//!     const NAME: &'static str = "element_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for ElementOf {
//!     type From = Element;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch, Element);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn refused<S, O>(
//!     old: &mut BeforeDecisionReader<'_, '_, '_, S, O>,
//!     before: &BeforeEntity<S, Sketch>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//! {
//!     old.fragment(Drawings)?.target(&before.for_fragment())?;
//!     Ok(())
//! }
//! ```
//!
//! Another fragment's relation cannot be read through it.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::*,
//! };
//! struct Bindings;
//! impl BindingSet for Bindings {
//!     type Work<'a> = ValueDecodeAdmission<'a>;
//!     fn with_admission<T>(
//!         work: &mut Self::Work<'_>,
//!         run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
//!     ) -> T {
//!         run(work)
//!     }
//! }
//! struct Sketch;
//! impl Entity for Sketch {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "sketch";
//!     type Aspects = ();
//!     type Relations = ();
//! }
//! struct Element;
//! impl Entity for Element {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "element";
//!     type Aspects = ();
//!     type Relations = (ElementOf,);
//! }
//! struct ElementOf;
//! impl Relation for ElementOf {
//!     const NAME: &'static str = "element_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for ElementOf {
//!     type From = Element;
//! }
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch, Element);
//! }
//! struct Ledgers;
//! impl Fragment for Ledgers {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "ledgers";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn refused<S, O>(
//!     old: &mut BeforeDecisionReader<'_, '_, '_, S, O>,
//!     before: &BeforeEntity<S, Sketch>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//! {
//!     old.fragment(Ledgers)?
//!         .owned_children(&before.for_fragment(), ElementOf)?;
//!     Ok(())
//! }
//! ```
