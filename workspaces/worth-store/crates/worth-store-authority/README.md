# worth-store-authority

Owns the Store current-authority witness derived from an admitted aspect
boundary fact, and the comparison-only `StoreCurrentAuthorityIdentity` that
admitted capabilities retain.

This crate preserves the rule that `worth-relational` owns truth semantics and
Worth Store owns durable survival. It must not decide page layout, buffering,
WAL physics, or physical backend policy.
