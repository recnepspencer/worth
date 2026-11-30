---------------------------- MODULE SemanticGit ----------------------------
(***************************************************************************)
(* Phase 1 of the Semantic Git model: World merge history and the parents  *)
(* Relational records for it.                                              *)
(*                                                                         *)
(* A World commit names zero, one or two distinct World parents and        *)
(* selects one Relational commit. A World commit that changes only another *)
(* component selects its mainline's Relational commit again, so two        *)
(* distinct World parents can select the same one. The receipt of a        *)
(* Relational commit then records it once. This module is the merge-       *)
(* history owner that later phases compose with StoreDurability,           *)
(* ProductRefDurability and PersistentNaming; README.md names the shared   *)
(* actions and what each still has to bind.                                *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, TLC

CONSTANT MaxCommits

VARIABLES
    worldParents,   \* World commit -> sequence of World parents
    selected,       \* World commit -> Relational commit it selects
    receipt         \* Relational commit -> recorded receipt parents

vars == <<worldParents, selected, receipt>>

WorldCommits == DOMAIN worldParents
Receipts == DOMAIN receipt
NextWorld == Cardinality(WorldCommits) + 1
NextRelational == Cardinality(Receipts) + 1

ValidParents(parents) ==
    /\ Len(parents) <= 2
    /\ \A i, j \in 1..Len(parents) : i # j => parents[i] # parents[j]

\* `ReceiptParents::from_world_parents`.
FromWorldParents(mainline, source) ==
    IF mainline = source THEN <<mainline>> ELSE <<mainline, source>>

\* A new Relational commit whose receipt records `relational`.
Record(world, relational) ==
    /\ worldParents' = worldParents @@ (NextWorld :> world)
    /\ selected' = selected @@ (NextWorld :> NextRelational)
    /\ receipt' = receipt @@ (NextRelational :> relational)

Init ==
    /\ worldParents = (1 :> <<>>)
    /\ selected = (1 :> 1)
    /\ receipt = (1 :> <<>>)

PublishOrdinary(parent) ==
    /\ NextWorld <= MaxCommits
    /\ parent \in WorldCommits
    /\ Record(<<parent>>, <<selected[parent]>>)

\* Advances another component and selects the same Relational commit.
AdvanceOtherComponent(parent) ==
    /\ NextWorld <= MaxCommits
    /\ parent \in WorldCommits
    /\ worldParents' = worldParents @@ (NextWorld :> <<parent>>)
    /\ selected' = selected @@ (NextWorld :> selected[parent])
    /\ UNCHANGED receipt

PublishMergeCommit(mainline, source) ==
    /\ NextWorld <= MaxCommits
    /\ mainline \in WorldCommits
    /\ source \in WorldCommits
    /\ mainline # source
    /\ Record(<<mainline, source>>,
              FromWorldParents(selected[mainline], selected[source]))

Next ==
    \/ \E parent \in WorldCommits : PublishOrdinary(parent)
    \/ \E parent \in WorldCommits : AdvanceOtherComponent(parent)
    \/ \E mainline, source \in WorldCommits : PublishMergeCommit(mainline, source)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------

TypeOK ==
    /\ WorldCommits = 1..Cardinality(WorldCommits)
    /\ Receipts = 1..Cardinality(Receipts)
    /\ DOMAIN selected = WorldCommits
    /\ \A commit \in WorldCommits : selected[commit] \in Receipts

\* Both layers hold at most two distinct parents.
WorldParentsValid == \A commit \in WorldCommits : ValidParents(worldParents[commit])
ReceiptParentsValid == \A commit \in Receipts : ValidParents(receipt[commit])

\* Every recorded parent is an earlier commit.
NoDanglingParent ==
    /\ \A commit \in WorldCommits : \A i \in 1..Len(worldParents[commit]) :
        worldParents[commit][i] < commit
    /\ \A commit \in Receipts : \A i \in 1..Len(receipt[commit]) :
        receipt[commit][i] < commit

\* A receipt continues the commit its World mainline selected, and forgets a
\* merge source only when that source selected the same commit.
ProjectionFaithful ==
    \A commit \in WorldCommits :
        LET parents == worldParents[commit]
            recorded == receipt[selected[commit]]
            fresh == \A earlier \in WorldCommits :
                earlier < commit => selected[earlier] # selected[commit]
        IN (Len(parents) > 0 /\ fresh) =>
            /\ recorded[1] = selected[parents[1]]
            /\ {recorded[i] : i \in 1..Len(recorded)} =
               {selected[parents[i]] : i \in 1..Len(parents)}

\* Reachability witness, checked as a violated invariant by
\* SemanticGitWitnessSharedProjection: two distinct World parents select
\* one Relational commit and the merge records it once.
NoSharedProjection ==
    \A commit \in WorldCommits :
        Len(worldParents[commit]) = 2 =>
            selected[worldParents[commit][1]] # selected[worldParents[commit][2]]
=============================================================================
