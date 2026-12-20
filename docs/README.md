# WORTH documentation

| Document | For |
|---|---|
| [architecture.md](architecture.md) | Reviewers and new engineers: the ten primitives, the crate DAG, the fail-closed front door, merge and S8 non-interference, and the four-layer verification story |
| [build-an-application.md](build-an-application.md) | Application authors: declaring a program and running it through `worth-query-decl` and `worth-query-host`, then (section 11) a whole purchase desk on the edge facades, `packages/worth-workshop` |
| [codecs.md](codecs.md) | Application authors: evolving a stored value's layout with `#[worth(since = N)]`, opaque byte payloads, and what the derive refuses |

Contributor rules and verification commands are in [AGENTS.md](../AGENTS.md).
The review policy is in [REVIEW.md](../REVIEW.md).
