# Query execution invariants

`src/application_invariant.rs` evaluates installed rules against staged candidates.
`src/facade.rs` exports the installed evaluator for composition. This crate
owns the validation route. Publication and transaction outcome custody belong
to the execution kernel.
