/-
proof-mirror: workspaces/worth-query/crates/worth-query-execution-attempt/src/domain_computation/primary_graph/provider/application_attempt_state/successor_independence.rs:27-74 sha256:f5817731f0e24d828e1e92d8f7fac34dc273df6c7ebbd084772bf02b058385f1
proof-mirror: crates/worth-relational-publication/src/mvcc/publication/application_publication/coupled_assembly/touch_projection.rs:114-178 sha256:e2dd925c57d2b9cb1a25d2b5b6f42388bf6c1d4afbbc92b431ec5487782bba97
-/

import CoupledSuccession.Model

/-!
# Retraction (design §2.4; manifest T1–T3)

`retract b w` restores the chain's records `w` from the head image `b`
(`retract_chain_segment`). Round `k` is then applied as authored.
-/
namespace CoupledSuccession.Retraction

open CoupledSuccession

/-- T1: retraction undoes only the chain's own writes, beside a foreign write outside `w`. -/
theorem retract_cancels_chain_beside_foreign :
    ∀ (b : Store) (w : Dom) (e f : Eff), Sub e.dom w → Disj f.dom w →
      retract b w (apply f (apply e b)) = apply f b := by
  intro b w e f he hf
  funext r
  cases hw : w r with
  | true =>
    have hfr : f.dom r = false := disj_left hf hw
    simp [retract, apply, hw, hfr]
  | false =>
    have her : e.dom r = false := sub_false he hw
    simp [retract, apply, hw, her]

/-- T2: retract then re-apply round `k` equals the single-shot answer (Option A: `ek ⟂ f`). -/
theorem successor_eq_single_shot :
    ∀ (b : Store) (w : Dom) (e ek f : Eff), Sub e.dom w → Disj f.dom w → Disj ek.dom f.dom →
      apply ek (retract b w (apply f (apply e b))) = apply f (apply ek b) := by
  intro b w e ek f he hf hk
  rw [retract_cancels_chain_beside_foreign b w e f he hf]
  exact apply_comm_of_disj hk b

/-- T3: Query's overlay view equals Native's retracted image. -/
theorem view_eq_retracted :
    ∀ (b : Store) (w : Dom) (e f : Eff), Sub e.dom w → Disj f.dom w →
      overlay b w (apply f (apply e b)) = apply f b :=
  retract_cancels_chain_beside_foreign

/-- The retired relations must be in the certified write set just like
    directly-written entities or relation fields. Foreign writes survive in
    the image from which the successor takes its actual observation. -/
theorem successor_observation_is_independent {Answer : Type}
    (observe : Store → Answer) (base : Store) (written cascades : Dom)
    (own intervening : Eff)
    (coverage : Sub own.dom (unionDom written cascades))
    (separate : Disj intervening.dom (unionDom written cascades)) :
    observe (retract base (unionDom written cascades) (apply intervening (apply own base))) =
      observe (apply intervening base) := by
  rw [retract_cancels_chain_beside_foreign base _ own intervening coverage separate]

end CoupledSuccession.Retraction
