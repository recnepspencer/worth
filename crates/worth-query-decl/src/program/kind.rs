//! The kinds of declaration a program makes in its `worth_program!`
//! `declare: [...]` list. Each is an uninhabited marker naming the `K` of
//! [`Declares<K, D>`](super::Declares): a type declared under one kind
//! declares nothing of another kind, even if it also implements that kind's
//! trait.

/// A declared entity table.
pub enum Entity {}
/// A declared settled-row emission type.
pub enum Settled {}
/// A declared settled path producer.
pub enum PathProducer {}
/// A declared settled pair producer.
pub enum PairProducer {}
/// A declared keyed record table.
pub enum Record {}
/// A declared graph relation.
pub enum Relation {}
/// A declared bounded precedence traversal.
pub enum Reach {}
/// A declared graph fold.
pub enum Fold {}
/// A declared write action.
pub enum Action {}
/// A declared keyset-paged query.
pub enum Query {}
/// A declared settled producer or demand recipe.
pub enum Producer {}
/// A declared managed or multikey index.
pub enum Index {}
/// A declared group reduction.
pub enum Reduction {}
/// A declared invariant, change rule, or bound rule.
pub enum Rule {}
/// A declared persistent naming scheme.
pub enum Naming {}
/// A declared observed channel.
pub enum Observed {}
/// A declared outbound effect payload.
pub enum Effect {}
/// A declared domain ability set.
pub enum AbilitySet {}
/// A declared branch protection rule.
pub enum Branch {}
/// A declared branch publication policy.
pub enum Policy {}
/// A pure host-bound answer check, shared calculation, or side binding.
pub enum Binding {}
