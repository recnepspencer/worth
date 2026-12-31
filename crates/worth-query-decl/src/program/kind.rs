//! The kinds of declaration a program makes, one per `worth_program!`
//! list. Each is an uninhabited marker naming the `K` of
//! [`Declares<K, D>`](super::Declares): a type listed in one list declares
//! nothing of another kind, even if it also implements that kind's trait.

/// Listed in `entities`.
pub enum Entity {}
/// Listed in `settled`.
pub enum Settled {}
/// Listed in `path_producers`.
pub enum PathProducer {}
/// Listed in `pair_producers`.
pub enum PairProducer {}
/// Listed in `records`.
pub enum Record {}
/// Listed in `relations`.
pub enum Relation {}
/// A declared bounded precedence traversal.
pub enum Reach {}
/// Listed in `folds`.
pub enum Fold {}
/// Listed in `actions`.
pub enum Action {}
/// Listed in `queries`.
pub enum Query {}
/// Listed in `producers`.
pub enum Producer {}
/// Listed in `indexes`.
pub enum Index {}
/// Listed in reductions.
pub enum Reduction {}
/// Listed in `rules`.
pub enum Rule {}
/// Listed in `naming`.
pub enum Naming {}
/// Listed in `observed`.
pub enum Observed {}
/// Listed in `effects`: a message the program sends.
pub enum Effect {}
/// A declared domain ability set.
pub enum AbilitySet {}
/// A declared branch protection rule.
pub enum Branch {}
/// A declared branch publication policy.
pub enum Policy {}
/// A pure host-bound answer check or side binding.
pub enum Binding {}
