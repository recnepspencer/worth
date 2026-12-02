//! End-to-end Host court for Issue #614: transitive/cyclic ReBAC paths,
//! non-vacuous `throughAll`, `ne_actor`, mid-chain `SubjectReachCache`
//! invalidation, historical pin reads after head cache population, and
//! multi-branch cache isolation.
mod court;
mod program;
mod schema;
