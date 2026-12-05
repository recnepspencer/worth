# `worth-store-ordered-journal`

Use `facade` to declare a closed journal namespace, frame records, and decode
journal headers, spine entries and chunk locators. This crate also owns the
committed head memo and the bounded group-commit cohort queue. Anchored-record
admission shares the namespace. Headers describe records and do not grant read or
mutation authority.

The Store runtime binds the registry during open and owns selected-root reads,
publication settlement, WAL coordination and durable pin replay.
