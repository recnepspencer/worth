# `worth-foundational-identities`

This crate owns portable boundary artifact IDs, epochs, handles, equivalence
basis IDs, canonical digest IDs, and identifier grammar. Import them through
`worth_foundational_identities::facade`. Identifier validation is shared by
schema and naming callers. Canonical digest IDs retain their 32-byte binary
representation and 64-digit hexadecimal text representation.

Foundational owns canonical digest computation and the proof-bearing
identity admission, projection, and readmission contracts. The leaf depends
on Serde for the digest ID wire contract and has no WORTH dependencies.

Run the grammar and wire contract tests with
`cargo nextest run -p worth-foundational-identities --lib`.
