import Lean

-- proof-mirror: crates/worth-relational-branch/src/branch/root_regions/commitment.rs:3-21 sha256:1c9358c687e32899bbb4eb7abdad41bdcb7d9156d050897b44276f87f4fd9df3
-- proof-mirror: crates/worth-relational-branch/src/branch/root_regions/publication.rs:71-89 sha256:e24cbbfb9fd2ce47cc3916a7a1ae9081456ddc3e4951c404106e4c9e2511bfbc

/-!
Region-set replacement keeps kind routes if the exact immutable directory is
retained. A replacement with a different directory applies presence changes
by kind. Empty child commitments depend only on the fixed v5 domain.
-/
namespace RegionPublicationReuse

abbrev Presence := Nat → Bool

def updateRoutes (before after routes : Presence) : Presence :=
  fun kind => if before kind = after kind then routes kind else after kind

theorem changed_routes_match_directory (before after routes : Presence)
    (consistent : routes = before) : updateRoutes before after routes = after := by
  subst routes
  funext kind
  simp [updateRoutes]

theorem retained_directory_reuses_routes (directory routes : Presence) :
    updateRoutes directory directory routes = routes := by
  funext kind
  simp [updateRoutes]

def replacementHidesKind : Presence := fun kind => kind == 7

theorem skip_changed_directory_mutant :
    updateRoutes (fun _ => false) replacementHidesKind (fun _ => false) 7 ≠ false := by
  decide

def directCommitments (hash : List Nat → Nat) (domain : List Nat) (missing : Nat) :=
  List.replicate missing (hash domain)

def carriedCommitments (cached : Nat) (missing : Nat) :=
  List.replicate missing cached

theorem absent_children_keep_canonical_bytes (hash : List Nat → Nat) (domain : List Nat)
    (missing cached : Nat) (admitted : cached = hash domain) :
    carriedCommitments cached missing = directCommitments hash domain missing := by
  simp [carriedCommitments, directCommitments, admitted]

def newHashes (isCached : Bool) (missing : Nat) : Nat :=
  if isCached || missing == 0 then 0 else 1

theorem absent_child_hash_bound (isCached : Bool) (missing : Nat) :
    newHashes isCached missing ≤ 1 := by
  unfold newHashes
  split <;> omega

end RegionPublicationReuse
