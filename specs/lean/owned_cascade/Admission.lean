-- proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade.rs:81-105 sha256:a3fa5920b1924af930ae383e97a74669fa8bdbe4d1ce77d4a95cddb035f9f023
-- proof-mirror: crates/worth-relational-publication/src/publication/ownership/retirement_admission/owned_members.rs:52-130 sha256:8cd274f77140df5b9d95295c91c368c5643bde2864f1c6b202a2010cefb1fa64
-- proof-mirror: crates/worth-relational-mutation/src/mvcc/transaction/owned_cascade/contract_fold.rs:7-11 sha256:ace8e54b8fa9e4ac4d89a46da22cd7c668a05a88059439f0737185faceb363fa

namespace OwnedCascade

inductive EndpointPolicy where
  | cascade
  | restrict
  | sameCommit
  | retainForAudit
deriving DecidableEq

def requestsCascade (policy : EndpointPolicy) : Bool :=
  policy == .cascade

def admitsCascade (policy : EndpointPolicy) : Bool :=
  policy != .restrict

/-- The accumulated contract group carries both the trigger and every veto. -/
def classify : List EndpointPolicy → Bool × Bool
  | [] => (false, true)
  | p :: rest =>
    let (requested, admitted) := classify rest
    (requestsCascade p || requested, admitsCascade p && admitted)

theorem deletion_requires_every_governing_contract (policies : List EndpointPolicy) :
    ((classify policies).1 && (classify policies).2) = true ↔
      (∃ p ∈ policies, requestsCascade p = true) ∧
      (∀ p ∈ policies, admitsCascade p = true) := by
  have classified : (classify policies).1 = true ↔
      ∃ p ∈ policies, requestsCascade p = true := by
    induction policies with
    | nil => simp [classify]
    | cons p rest ih =>
      simp only [classify, Bool.or_eq_true, ih, List.mem_cons]
      constructor
      · intro h
        exact h.elim (fun hp => ⟨p, Or.inl rfl, hp⟩)
          (fun ⟨q, mem, hq⟩ => ⟨q, Or.inr mem, hq⟩)
      · intro ⟨q, mem, hq⟩
        exact mem.elim (fun eq => Or.inl (eq ▸ hq)) (fun mem => Or.inr ⟨q, mem, hq⟩)
  have admitted : (classify policies).2 = true ↔
      ∀ p ∈ policies, admitsCascade p = true := by
    clear classified
    induction policies <;> simp_all [classify]
  simp only [Bool.and_eq_true, classified, admitted]

structure AnchorEvidence where
  owned : Bool
  membersComplete : Bool

def acceptsAnchor (anchor : AnchorEvidence) : Bool :=
  anchor.owned && anchor.membersComplete

def accepts : List AnchorEvidence → Bool
  | [] => true
  | anchor :: rest => acceptsAnchor anchor && accepts rest

theorem retirement_checks_each_anchor (anchors : List AnchorEvidence) :
    accepts anchors = true ↔ ∀ anchor ∈ anchors,
      anchor.owned = true ∧ anchor.membersComplete = true := by
  induction anchors <;> simp_all [accepts, acceptsAnchor]

end OwnedCascade
