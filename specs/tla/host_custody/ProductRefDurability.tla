------------------------ MODULE ProductRefDurability -----------------------
EXTENDS Integers, FiniteSets

CONSTANT MaxRevision
VARIABLES head, durable, expected, fork, acked, retired, claims
vars == <<head, durable, expected, fork, acked, retired, claims>>
None == -1
Reclaimed == {revision \in retired : claims[revision] > 0}

Init ==
    /\ head = 0
    /\ durable = 0
    /\ expected = None
    /\ fork = None
    /\ acked = 0
    /\ retired = {}
    /\ claims = [revision \in 0..MaxRevision |-> 0]

\* Versions are a bounded logical publication order. ProductRef carries
\* actual branch incarnation, reference generation, and commit identity.
Fork ==
    /\ fork = None
    /\ head < MaxRevision
    /\ expected' = head
    /\ fork' = head + 1
    /\ UNCHANGED <<head, durable, acked, retired, claims>>

Advance ==
    /\ head < MaxRevision
    /\ head' = head + 1
    /\ durable' = head'
    /\ UNCHANGED <<expected, fork, acked, retired, claims>>

RefuseStale ==
    /\ fork # None
    /\ expected # head
    /\ UNCHANGED vars

Integrate ==
    /\ fork # None
    /\ expected = head
    /\ head' = fork
    /\ durable' = head'
    /\ acked' = head'
    /\ retired' = retired \cup {head}
    /\ expected' = None
    /\ fork' = None
    /\ UNCHANGED claims

Discard ==
    /\ fork # None
    /\ expected' = None
    /\ fork' = None
    /\ UNCHANGED <<head, durable, acked, retired, claims>>

Reclaim(branch) ==
    /\ branch \in retired
    /\ claims[branch] = 0
    /\ claims' = [claims EXCEPT ![branch] = @ + 1]
    /\ UNCHANGED <<head, durable, expected, fork, acked, retired>>

RefuseReclaim(branch) ==
    /\ branch \in Reclaimed
    /\ UNCHANGED vars

\* Reopening restores the published root. An abandoned fork loses its
\* live permit even if its component data was written before the crash.
Restart ==
    /\ head' = durable
    /\ expected' = None
    /\ fork' = None
    /\ UNCHANGED <<durable, acked, retired, claims>>

Next == Fork \/ Advance \/ RefuseStale \/ Integrate \/ Discard \/ Restart
        \/ \E branch \in retired : Reclaim(branch) \/ RefuseReclaim(branch)
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ head \in 0..MaxRevision /\ durable \in 0..MaxRevision
    /\ expected \in {None} \cup (0..MaxRevision)
    /\ fork \in {None} \cup (1..MaxRevision)
    /\ acked \in 0..MaxRevision
    /\ retired \subseteq 0..MaxRevision /\ claims \in [0..MaxRevision -> Nat]
RevisionMonotone == [][head' >= head]_vars
FastForwardOnly == [][acked' # acked => (expected = head /\ head' > head)]_vars
AckedIntegrateSurvivesCrash == head >= acked /\ durable >= acked
ReclaimAtMostOnce == \A revision \in 0..MaxRevision : claims[revision] <= 1
NoForkRestart ==
    [][(fork = None /\ fork' # None) => (head' = head /\ durable' = durable)]_vars
RestartClearsFork == [][Restart => (expected' = None /\ fork' = None /\ head' = durable)]_vars
=============================================================================
