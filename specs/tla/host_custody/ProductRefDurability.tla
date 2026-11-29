------------------------ MODULE ProductRefDurability -----------------------
EXTENDS Integers

CONSTANT MaxRevision
VARIABLES head, durable, expected, fork, acked, replaced, closes
vars == <<head, durable, expected, fork, acked, replaced, closes>>
None == -1
Integrating == head # durable

Init ==
    /\ head = 0
    /\ durable = 0
    /\ expected = None
    /\ fork = None
    /\ acked = 0
    /\ replaced = {}
    /\ closes = [revision \in 0..MaxRevision |-> 0]

\* Versions are a bounded logical publication order. ProductRef carries
\* actual branch incarnation, reference generation, and commit identity.
Fork ==
    /\ ~Integrating
    /\ fork = None
    /\ head < MaxRevision
    /\ expected' = head
    /\ fork' = head + 1
    /\ UNCHANGED <<head, durable, acked, replaced, closes>>

Advance ==
    /\ ~Integrating
    /\ head < MaxRevision
    /\ head' = head + 1
    /\ durable' = head'
    /\ UNCHANGED <<expected, fork, acked, replaced, closes>>

RefuseStale ==
    /\ ~Integrating
    /\ fork # None
    /\ expected # head
    /\ UNCHANGED vars

StageIntegrate ==
    /\ ~Integrating
    /\ fork # None
    /\ expected = head
    /\ head' = fork
    /\ UNCHANGED <<durable, expected, fork, acked, replaced, closes>>

\* The flush acknowledges the staged head and makes its predecessor eligible
\* for retirement. Restart before this action discards the unacknowledged head.
FlushIntegrate ==
    /\ Integrating
    /\ durable' = head
    /\ acked' = head
    /\ replaced' = replaced \cup {durable}
    /\ expected' = None
    /\ fork' = None
    /\ UNCHANGED <<head, closes>>

Discard ==
    /\ ~Integrating
    /\ fork # None
    /\ expected' = None
    /\ fork' = None
    /\ UNCHANGED <<head, durable, acked, replaced, closes>>

CloseBranch(branch) ==
    /\ branch \in replaced
    /\ closes[branch] = 0
    /\ closes' = [closes EXCEPT ![branch] = @ + 1]
    /\ UNCHANGED <<head, durable, expected, fork, acked, replaced>>

RefuseCloseBranch(branch) ==
    /\ branch \in replaced
    /\ closes[branch] > 0
    /\ UNCHANGED vars

\* Reopening restores the published root. An abandoned fork loses its
\* live permit even if its component data was written before the crash.
Restart ==
    /\ head' = durable
    /\ expected' = None
    /\ fork' = None
    /\ UNCHANGED <<durable, acked, replaced, closes>>

Next == Fork \/ Advance \/ RefuseStale \/ Discard \/ Restart
        \/ StageIntegrate \/ FlushIntegrate
        \/ \E branch \in replaced : CloseBranch(branch) \/ RefuseCloseBranch(branch)
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ head \in 0..MaxRevision /\ durable \in 0..MaxRevision
    /\ expected \in {None} \cup (0..MaxRevision)
    /\ fork \in {None} \cup (1..MaxRevision)
    /\ acked \in 0..MaxRevision
    /\ replaced \subseteq 0..MaxRevision /\ closes \in [0..MaxRevision -> Nat]
    /\ (expected = None) = (fork = None)
    /\ IF Integrating THEN expected = durable /\ fork = head /\ head = durable + 1
                      ELSE expected = None \/ fork = expected + 1
RevisionMonotone == [][durable' >= durable]_vars
FastForwardOnly ==
    [][(head' > head /\ durable' = durable) => (expected = head /\ head' = head + 1)]_vars
AckedIntegrateSurvivesCrash == head >= acked /\ durable >= acked
BranchRetirementAtMostOnce == \A revision \in 0..MaxRevision : closes[revision] <= 1
NoForkRestart ==
    [][(fork = None /\ fork' # None) => (head' = head /\ durable' = durable)]_vars
RestartClearsFork == [][(head' < head) =>
    (expected' = None /\ fork' = None /\ head' = durable)]_vars
=============================================================================
