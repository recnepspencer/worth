import Lean

-- proof-mirror: crates/worth-relational-contracts/src/schema/data/mod.rs:202-212 sha256:1a99ca0243b2fa043b95e9ea603334ef10b41ff1a1d10290cc04857f8f76a478
-- proof-mirror: crates/worth-relational-contracts/src/schema/data/registry_fields.rs:55-67 sha256:d8a6094e9969de33a159d71b7f29e9f1b2c7a4a67a56ab7ad6f0be00c02426f7
-- proof-mirror: crates/worth-relational-branch/src/branch/root_schema/compilation.rs:58-77 sha256:da0e0fd884a3885cf5bbb3fc6fc7e210e1499bc2c8d66f85f6acddab7673f70e
-- proof-mirror: crates/worth-relational-branch/src/branch/root_schema.rs:147-149 sha256:4d39a787774779c9993032c0a1426c72a9da3d7e10198d73d31f21fcf003b99c
-- proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade.rs:52-54 sha256:b2b643c9a645f9ff4dfc6652c90037fefd93426dd44a7d6744495d65ea55aab0

namespace CommitSchemaSelection

/-- A canonical relation directory entry. The recorded key fixes ordering.
    A private kind may have no aggregate declaration, as with a lineage link. -/
structure Relation where
  kind : Nat
  privateKind : Bool
  aggregate : Option Nat
  deletionModes : List Bool

def aggregateContracts (relations : List Relation) : List Nat :=
  relations.filterMap Relation.aggregate

/-- Looking up each key of the installed private-kind directory observes
    exactly this subsequence of the ordered relation directory. Extra private
    entity keys do not have a relation and contribute nothing. -/
def privateRelations (relations : List Relation) : List Relation :=
  relations.filter Relation.privateKind

def privateAggregateContracts (relations : List Relation) : List Nat :=
  (privateRelations relations).filterMap Relation.aggregate

def Installed (relations : List Relation) : Prop :=
  ∀ relation ∈ relations, relation.aggregate.isSome = true → relation.privateKind = true

theorem private_contract_order (relations : List Relation) (installed : Installed relations) :
    privateAggregateContracts relations = aggregateContracts relations := by
  induction relations with
  | nil => rfl
  | cons relation tail ih =>
    have rest : Installed tail := by
      intro entry seen active
      exact installed entry (List.mem_cons_of_mem _ seen) active
    have head := installed relation (by simp)
    unfold privateAggregateContracts aggregateContracts privateRelations at *
    cases payload : relation.aggregate with
    | none =>
      cases flag : relation.privateKind <;> simp [flag, payload, ih rest]
    | some contract =>
      have flag : relation.privateKind = true := head (by simp [payload])
      simp [flag, payload, ih rest]

/-- Count authoritative relation-map lookups, including misses for private
    entity keys. Each lookup retains the map's own search complexity. -/
def aggregateLookups : List Nat → Nat
  | [] => 0
  | _ :: keys => 1 + aggregateLookups keys

theorem one_lookup_per_private_key (keys : List Nat) :
    aggregateLookups keys = keys.length := by
  induction keys with
  | nil => rfl
  | cons key keys ih => simp [aggregateLookups, ih, Nat.add_comm]

def declaresCascade (relations : List Relation) : Bool :=
  relations.any (fun relation => relation.deletionModes.any id)

/-- The owner compiles the registry once and ordinary preparation reads one flag. -/
structure Compiled where
  ownedCascade : Bool

def compile (relations : List Relation) : Compiled := ⟨declaresCascade relations⟩

def decideExpansion (installed : Compiled) : Bool × Nat := (installed.ownedCascade, 1)

theorem cascade_same_decision (relations : List Relation) :
    (decideExpansion (compile relations)).1 = declaresCascade relations := rfl

theorem cascade_one_step (relations : List Relation) :
    (decideExpansion (compile relations)).2 = 1 := rfl

def mixed : List Relation :=
  [⟨1, false, none, [false]⟩, ⟨4, true, some 5, [false, true]⟩,
    ⟨8, true, none, [false]⟩, ⟨9, true, some 3, []⟩]

example : privateAggregateContracts mixed = [5, 3] := by decide
example : decideExpansion (compile mixed) = (true, 1) := by decide
example : decideExpansion (compile [⟨1, false, none, [false, false]⟩]) = (false, 1) := by decide

/-- Losing a membership key drops its law; that state must fail installation. -/
example : privateAggregateContracts [⟨4, false, some 5, []⟩] ≠
    aggregateContracts [⟨4, false, some 5, []⟩] := by decide

end CommitSchemaSelection
