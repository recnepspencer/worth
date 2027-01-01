# Asking about a settled candidate

## Current contract

`Draft::request_answer` asks about an existing subject at the opening
parent. `question_basis` builds an isolated rehearsal pin at that commit.
The question and its child questions run under the acting reader. Their
recorded observations include missing rows, empty predicates and deadlines.
The answer row carries the parent stamp and the witnesses required to read
it. `Tx::require_answer_line` checks the final settlement against those
observations. An action that changes a dependency gets
`AskedThenChanged`. Write the inputs first and ask in a subsequent action.

Reading the draft halfway through the action would leave later edits,
derived outputs and grants unresolved. Marking those draft observations
with the parent stamp would give history a false starting point. Putting
the final commit ID inside the answer that determines that ID would also
make the identity circular.

## Proposed publication order

1. Collect a typed ask intent on the action subject. Allocate its identity
   from the branch, parent, durable movement generation, subject and
   declaration. Reject duplicate identities. The receipt grants no standing.
2. Finish authored writes and ordinary settlement. Freeze the candidate
   and its indexes. Resolve the subject and authorize the action on both
   the opening authority and the candidate. Evaluate each question on one
   isolated candidate pin. Use the ordinary recorded reader, including
   reverse witness prefixes, withheld fields, whole groups and child reads.
   Keep rehearsal answers out of the published memo cache.
3. Reject a question that observes its own pending answer, directly or
   through another question, a range, a group or a witness search. Reject
   cycles and any late write that crosses the recorded observations.
   Recheck grants, witness placements, membership and the earliest deadline
   under the publication fence. A moved parent restarts the whole attempt.
4. Store the evidence and any outbox intent atomically with the candidate.
   Bind evidence to the frozen input root and a versioned phase marker.
   Recover the containing commit from the answer's insertion in history.
   Start the ordinary standing walk immediately after that sealed phase.
   Preserve the existing intervening-change check even if inputs later
   return to their original values. Only a published ask can dispatch.

## Required evidence before changing the contract

Exercise same-action creation and asking, derived inputs, a late insertion
into an empty range, permission loss, expiry during settlement, concurrent
supersession and a question that indirectly selects its own ask. Reopen
after a crash on either side of publication and check undo, redo and merge
against the same identities. A reader missing any required witness must
observe the same result as in a world without the ask. Until those
properties hold, the parent-based path remains the sole implementation.
