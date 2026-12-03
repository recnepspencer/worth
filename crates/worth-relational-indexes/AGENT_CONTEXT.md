# worth-relational-indexes

Generated from the machine-owned Road 1 boundary model. Do not edit by hand.
Canonical machine constitution: `tools/boundary-check/config/road1.toml`

- Constitutional class: `worth/relational layer 3`
- Domain noun: `indexes`
- Crate root: `crates/worth-relational-indexes`
- Road 1 exemplar role: Owns the physical Relational indexes layer.
- Deferred next homes:

- Public surface: Consumer code uses worth-relational::facade. The internal_port serves Relational owners.
- Declared facade exports (glob routes remain explicit): `none`
- Owned internal modules: `augmented_tree, authority, avl_balance, checked_summary_tree, indexes, internal_port, inverse_predicate_tree, multikey_postings, node_pages, occurrence_postings, runtime, stock_domains`
- Allowed in-tree dependency bands: `worth-relational-contracts, worth-relational-storage, worth-relational-branch`

Boundary guidance (the compiler and retained checks own enforcement):
- Relational dependencies must follow the Relational owner map.
- Workspace dependency denials seal the package to admitted Relational callers.

Skeleton fence:
- The Relational DAG audit checks physical ownership and source placement.
