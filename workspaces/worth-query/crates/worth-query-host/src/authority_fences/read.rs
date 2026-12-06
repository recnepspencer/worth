//! Read authority and graph member spaces on the ordinary host facade.
//!
//! An operation's decision reader can issue a mutation target.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     domain::ApplicationSchema,
//!     primary_graph::{WorthQueryApplicationOperationInvariantProjectionReader,
//!         WorthQueryInvariantEntityIdentity},
//! };
//! fn target<S: ApplicationSchema, O, E>(
//!     reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, S, O>,
//!     entity: &WorthQueryInvariantEntityIdentity<S, E>,
//! ) {
//!     let _ = reader.mutation_target(entity);
//! }
//! ```
//!
//! An inspection borrow cannot issue the same target.
//!
//! ```compile_fail,E0599
//! use worth_query_host::facade::{
//!     domain::ApplicationSchema,
//!     primary_graph::{InspectProjectionReader,
//!         WorthQueryInvariantEntityIdentity},
//! };
//! fn target<S: ApplicationSchema, O, E>(
//!     reader: &mut InspectProjectionReader<'_, '_, S, O>,
//!     entity: &WorthQueryInvariantEntityIdentity<S, E>,
//! ) {
//!     let _ = reader.mutation_target(entity);
//! }
//! ```
//!
//! An operation's decision fragment issues a writable target.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, ValueDecodeAdmission},
//!     domain::ApplicationSchema,
//!     primary_graph::{FragmentDenial, ObservedEntity,
//!         WorthQueryApplicationOperationInvariantProjectionReader},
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
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn target<S: ApplicationSchema, O>(
//!     reader: &mut WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, S, O>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<(), FragmentDenial> {
//!     reader.fragment(Drawings)?.target(sketch)?;
//!     Ok(())
//! }
//! ```
//!
//! A projection's fragment does not.
//!
//! ```compile_fail,E0599
//! use worth_query_host::facade::{
//!     declaration::application_schema::{fragment::*, ValueDecodeAdmission},
//!     domain::ApplicationSchema,
//!     primary_graph::{FragmentDenial, ObservedEntity,
//!         WorthQueryApplicationInvariantProjectionReader},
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
//! struct Drawings;
//! impl Fragment for Drawings {
//!     type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
//!     const NAME: &'static str = "drawings";
//!     type Bindings = Bindings;
//!     type Members = (Sketch,);
//! }
//! fn target<S: ApplicationSchema>(
//!     reader: &mut WorthQueryApplicationInvariantProjectionReader<'_, S>,
//!     sketch: &ObservedEntity<Sketch>,
//! ) -> Result<(), FragmentDenial> {
//!     reader.fragment(Drawings)?.target(sketch)?;
//!     Ok(())
//! }
//! ```
//!
//! A component-set read must be declared by the same operation as the relation read.
//!
//! ```no_run
//! use worth_query_host::facade::{
//!     declaration::{application_operation::ApplicationMutationBinding,
//!         application_schema::{ApplicationComponentSetRef, ApplicationDerivedRelationRef,
//!             ApplicationSchema, OperationReads}},
//!     primary_graph::{DecisionReader, WorthQueryInvariantGraphMember},
//! };
//! fn component<S: ApplicationSchema, B: ApplicationMutationBinding<S>, Set, Rel, M, Space>(
//!     reader: &mut DecisionReader<'_, '_, '_, S, B>,
//!     set: ApplicationComponentSetRef<S, Set, M, Space>,
//!     relation: ApplicationDerivedRelationRef<S, Rel, M, M>,
//!     member: &WorthQueryInvariantGraphMember<S, M>,
//! ) where Rel: OperationReads<B::Operation>, Set: OperationReads<B::Operation> {
//!     let _ = reader.graph_component_of(set, relation, member);
//! }
//! ```
//!
//! ```compile_fail,E0277
//! use worth_query_host::facade::{
//!     declaration::{application_operation::ApplicationMutationBinding,
//!         application_schema::{ApplicationComponentSetRef, ApplicationDerivedRelationRef,
//!             ApplicationSchema, OperationReads}},
//!     primary_graph::{DecisionReader, WorthQueryInvariantGraphMember},
//! };
//! fn component<S: ApplicationSchema, B: ApplicationMutationBinding<S>, Set, Rel, M, Space>(
//!     reader: &mut DecisionReader<'_, '_, '_, S, B>,
//!     set: ApplicationComponentSetRef<S, Set, M, Space>,
//!     relation: ApplicationDerivedRelationRef<S, Rel, M, M>,
//!     member: &WorthQueryInvariantGraphMember<S, M>,
//! ) where Rel: OperationReads<B::Operation> {
//!     let _ = reader.graph_component_of(set, relation, member);
//! }
//! ```
//!
//! The set's member space participates in the type even with identical markers.
//!
//! ```no_run
//! use worth_query_host::facade::declaration::application_schema::{
//!     ApplicationComponentSetRef, Projected, Stored,
//! };
//! fn projected<S, Set, D>(_: ApplicationComponentSetRef<S, Set, D, Projected<D>>) {}
//! fn select<S, Set, M>(set: ApplicationComponentSetRef<S, Set, M, Projected<M>>) {
//!     projected(set);
//! }
//! ```
//!
//! ```compile_fail,E0308
//! use worth_query_host::facade::declaration::application_schema::{
//!     ApplicationComponentSetRef, Projected, Stored,
//! };
//! fn projected<S, Set, D>(_: ApplicationComponentSetRef<S, Set, D, Projected<D>>) {}
//! fn select<S, Set, M>(set: ApplicationComponentSetRef<S, Set, M, Stored<M>>) {
//!     projected(set);
//! }
//! ```
