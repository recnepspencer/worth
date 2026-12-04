# Query execution kernel

`src/candidate_validation.rs` owns staged candidate evaluation.
`src/specialized_publication.rs` owns the sealed receiver for specialized
publication. `src/commit_effects/` owns the commit effects for these phases.

- `records.rs` loans the original worker batch to a record contributor.
  Staging uses the resulting batch, so the original mutation and contributed
  records share native validation and durability.
- `publication.rs` emits the exact canonical touches and lineage, or an
  unavailable delivery, with the one native preflight that can seal derived
  state into that candidate.

`src/facade.rs` exposes the contracts to execution domains. Record encoding,
postings, marks, rule registration, and provider state live with their domain
owners.
