//! Owned-child reads through a reading view.
//!
//! A view reads the children of a relation its own fragment's entity declares.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::{FragmentDenial, ObservedEntity, Reading, View},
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
//! impl Scalar<u64> for Bindings {
//!     type Binding = U64ApplicationValueBinding;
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
//! struct Entry;
//! impl Entity for Entry {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "entry";
//!     type Aspects = ();
//!     type Relations = (EntryOf,);
//! }
//! struct EntryOf;
//! impl Relation for EntryOf {
//!     const NAME: &'static str = "entry_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for EntryOf {
//!     type From = Entry;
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
//!     type Members = (Sketch, Entry);
//! }
//! fn read(
//!     view: &mut View<'_, Drawings, Reading<'_>>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<bool, FragmentDenial> {
//!     let child: Option<ObservedEntity<Element>> =
//!         view.owned_child_by_key(sketch, ElementOf, &7_u64)?;
//!     let children: Vec<ObservedEntity<Element>> = view.owned_children(sketch, ElementOf)?;
//!     Ok(child.is_some() || children.is_empty())
//! }
//! ```
//!
//! A relation another fragment declares cannot be looked up by key through this
//! view, though its owner is an entity of both fragments.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::{FragmentDenial, ObservedEntity, Reading, View},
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
//! impl Scalar<u64> for Bindings {
//!     type Binding = U64ApplicationValueBinding;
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
//! struct Entry;
//! impl Entity for Entry {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "entry";
//!     type Aspects = ();
//!     type Relations = (EntryOf,);
//! }
//! struct EntryOf;
//! impl Relation for EntryOf {
//!     const NAME: &'static str = "entry_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for EntryOf {
//!     type From = Entry;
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
//!     type Members = (Sketch, Entry);
//! }
//! fn read(
//!     view: &mut View<'_, Drawings, Reading<'_>>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<bool, FragmentDenial> {
//!     Ok(view.owned_child_by_key(sketch, EntryOf, &7_u64)?.is_some())
//! }
//! ```
//!
//! Nor can its children be listed.
//!
//! ```compile_fail
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, *},
//!     primary_graph::{FragmentDenial, ObservedEntity, Reading, View},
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
//! impl Scalar<u64> for Bindings {
//!     type Binding = U64ApplicationValueBinding;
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
//! struct Entry;
//! impl Entity for Entry {
//!     type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
//!     const NAME: &'static str = "entry";
//!     type Aspects = ();
//!     type Relations = (EntryOf,);
//! }
//! struct EntryOf;
//! impl Relation for EntryOf {
//!     const NAME: &'static str = "entry_of";
//!     type To = Sketch;
//! }
//! impl RelationFrom for EntryOf {
//!     type From = Entry;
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
//!     type Members = (Sketch, Entry);
//! }
//! fn read(
//!     view: &mut View<'_, Drawings, Reading<'_>>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<bool, FragmentDenial> {
//!     Ok(view.owned_children(sketch, EntryOf)?.is_empty())
//! }
//! ```
