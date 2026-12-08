# Worth Store Rebuild Workspace

The active integration plan is the
[Database Foundation Roadmap](../../plans/database-foundation/roadmap.md).
It connects canonical durable publication to Relational and the production
Query host, then closes database scale and complete runtime recovery.

Milestone 1 is in place: `ServingPhysicalRuntime::canonical_commits()` is the
canonical commit journal. It publishes owner payloads at the next position
under one durable root decision, resolves positions from durable state after
recovery, and serves point and range reads. Directory Home crash consistency is
exercised by the Query Host application court.
See the [Milestone 1 specification](../../plans/database-foundation/milestone-1.md).

`ServingPhysicalRuntime::anchored_records()` is the generic anchored-record
door (Milestone 2 D6): a named record holds one current value, replaced whole
at `generation + 1` under the same durable root decision and fates as the
journal, and read back verified against its anchor.

Milestone 2 made Store the durable medium for Relational. Its standalone
`RelationalStoreHome` door is deleted; `worth-store-relational` now supplies the
Relational section of the application Home. See the
[Milestone 2 specification](../../plans/database-foundation/milestone-2.md).

Milestone 3 adds the application Home (`worth-store-application`). Applications
never open it directly: Query Host's `WorthQueryApplicationHomeRequest` opens,
initializes, closes and discards it. Each runtime owner (Relational, World,
Signal, Bridge and Query) readmits its own durable state from it. How to use
it: [application Home guide](../../docs/application-home.md). Status:
[Milestone 3](../../plans/database-foundation/milestone-3.md).

Milestone 3 Phase 2 uses root schema 12: its 3,760-byte payload carries up to
32 inline anchors. Selected anchor tables survive ordinary, maintenance and
residue roots. Schema 11 is unsupported and is never migrated or reinitialized.
The independent offline integrity observer recognizes schema 12.

Each home declares a closed, versioned `OrderedJournalRegistry` on its physical
initialization and open requests. Names must be unique, valid and disjoint from
anchored records. An unregistered journal cannot be borrowed for publication;
anchored publications cannot take a registered journal's name.

The OS mutation lease stays held from physical recovery through serving. The
unified `PhysicalStore::open_or_recover` moves the admitted media owner into
the serving runtime. Initial record-family creation proves absence while holding this lease.
The `home` descriptor (format 2) records the stable Store-issued home identity
and an incarnation. Every writable open durably advances the incarnation before
service; failed or killed opens may have selected their in-flight advance.
`home_identity()` stays stable and `incarnation()` exposes the serving value.
Retired descriptor versions and the retired `relational.home` anchor refuse.
See [Relational home guidance](crates/worth-store-relational/README.md).

### Directory recovery reports

A successful physical open returns a versioned `RecoveryReportEnvelope` with
the Store identity and outcome (`CleanOpen`, `ReplayedWalTail`, or
`CreatedFresh`). The base and recovered generations show which root was
selected and where replay finished. The report also records the WAL frames
and bytes replayed, reclaimed WAL segments, discarded orphan files, blob
catalog verification, and elapsed microseconds. Store Application exposes the
report on the opened Directory Home.

A refusal carries a typed `RecoveryFailureKind`, a disposition, and the
partial report. For format, mode, configuration, or budget denials, correct
the requested format, location, mode, or limits before retrying. For a Store
identity mismatch, confirm the target directory belongs to the intended
Store. For selector, checkpoint, WAL, or media faults, preserve the directory
and inspect it offline with `worth-store-inspect` before further writes.

This workspace is the clean rebuild of Worth Store. It separates the semantic
durability roadmap from the physical database foundation so the new store does
not inherit the heap-shaped implementation boundary from the legacy crate.

Dependency direction:

- `worth-store-physical-format` is the bottom shared vocabulary: Store
  contracts, the aspect-native boundary, authority witnesses and WAL framing.
- Roadmap 2 physical foundation crates may depend on contracts and lower
  physical crates.
- Roadmap 1 semantic durable-program crates may consume physical contracts and
  facades, but physical foundation crates may not depend on semantic programs.
- `worth-store` is a thin public composition crate.
- certification crates sit at the top and consume evidence from lower crates.
