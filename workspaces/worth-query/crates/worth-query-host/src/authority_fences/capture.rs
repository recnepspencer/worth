//! Producer input reads through a capture's fragment view.
//!
//! A capture reads the children of a relation its fragment's entity declares.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     application_contribution::WorthQueryProducerInputReader,
//!     declaration::{
//!         application_operation::ApplicationMutationBinding,
//!         application_program::WorthQueryProducerInputCaptureDefinition,
//!         application_schema::{fragment::*, *},
//!     },
//!     primary_graph::{FragmentDenial, ObservedEntity},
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
//! fn read<S, B, C>(
//!     inputs: &mut WorthQueryProducerInputReader<'_, '_, '_, S, B, C>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//!     B: ApplicationMutationBinding<S>,
//!     C: WorthQueryProducerInputCaptureDefinition<S>,
//! {
//!     let _: Vec<ObservedEntity<Element>> =
//!         inputs.fragment(Drawings)?.owned_children(sketch, ElementOf)?;
//!     Ok(())
//! }
//! ```
//!
//! Another fragment's relation cannot be read through it.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     application_contribution::WorthQueryProducerInputReader,
//!     declaration::{
//!         application_operation::ApplicationMutationBinding,
//!         application_program::WorthQueryProducerInputCaptureDefinition,
//!         application_schema::{fragment::*, *},
//!     },
//!     primary_graph::{FragmentDenial, ObservedEntity},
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
//! fn read<S, B, C>(
//!     inputs: &mut WorthQueryProducerInputReader<'_, '_, '_, S, B, C>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//!     B: ApplicationMutationBinding<S>,
//!     C: WorthQueryProducerInputCaptureDefinition<S>,
//! {
//!     inputs.fragment(Ledgers)?.owned_children(sketch, ElementOf)?;
//!     Ok(())
//! }
//! ```
//!
//! A capture issues no writable target.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     application_contribution::WorthQueryProducerInputReader,
//!     declaration::{
//!         application_operation::ApplicationMutationBinding,
//!         application_program::WorthQueryProducerInputCaptureDefinition,
//!         application_schema::{fragment::*, *},
//!     },
//!     primary_graph::{FragmentDenial, ObservedEntity},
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
//! fn read<S, B, C>(
//!     inputs: &mut WorthQueryProducerInputReader<'_, '_, '_, S, B, C>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<(), FragmentDenial>
//! where
//!     S: ApplicationSchema,
//!     B: ApplicationMutationBinding<S>,
//!     C: WorthQueryProducerInputCaptureDefinition<S>,
//! {
//!     inputs.fragment(Drawings)?.target(sketch)?;
//!     Ok(())
//! }
//! ```
