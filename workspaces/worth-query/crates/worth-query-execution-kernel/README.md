# Query execution kernel

`src/candidate_validation.rs` owns the staged candidate evaluation contract.
`src/specialized_publication.rs` owns the sealed receiver for specialized
publication. `src/facade.rs` exports the contract for execution domain crates. Rule dispatch,
rule registration, and provider state belong to their owning domains.
