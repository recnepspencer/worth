/- Assumptions & Code-Path Map
System guarantee: current_key. Only a successful reply for the current
question, view and launch can be served.
Modeled Rust paths: crates/worth-query-host/src/memo/answers/display.rs
DisplayQuestion::want replaces the claim, finish addresses the original claim and
standing reads the current one. Phase 4 models scheduling in Quint under latest_answer_matches_current_key. Here an
attempt number denotes the pool's unique ticket, including retries at one key.
Assumptions: the pool matches ticket to claim, the host binds the view
when starting or carrying a claim. Mutants drop the ticket or the question. The Rust replay of
jobVector in ShownSnapshot exercises supersession and completion.
Unmodeled Rust paths: allocation, worker scheduling, timeouts, cancellation timing.
Rust witnesses:
  crates/worth-query-host/tests/suite/display_question.rs::edit_while_screening
-/
namespace DisplayQuestion

structure Claim (α : Type) where
  view : α
  question : Nat
  launch : Nat
  deriving DecidableEq

def standing {α : Type} [DecidableEq α] (wanted reply : Claim α) (result : Option Nat) : Option Nat :=
  if reply.launch = wanted.launch ∧ reply.view = wanted.view ∧
      reply.question = wanted.question then result else none

theorem current_key {α : Type} [DecidableEq α] (wanted reply : Claim α) (result : Option Nat) (v : Nat)
    (served : standing wanted reply result = some v) :
    reply = wanted ∧ result = some v := by
  cases wanted
  cases reply
  simp only [standing] at served
  split at served <;> simp_all
theorem superseded_replies :
    standing ⟨2,4,3⟩ ⟨2,4,1⟩ (some 8) = none ∧
    standing ⟨2,4,3⟩ ⟨2,5,3⟩ (some 8) = none ∧
    standing ⟨2,4,3⟩ ⟨1,4,3⟩ (some 8) = none := by decide
end DisplayQuestion
