---------------------------- MODULE WorldBranchArchive ----------------------------
EXTENDS Integers

\* One forked branch and its live descendant. Native and Signal state are
\* represented by the retained head, which archive never replaces or releases.
VARIABLES posture, head, durable, pending, running, active, checkout, writer

vars == <<posture, head, durable, pending, running, active, checkout, writer>>

Init ==
    /\ posture = "Live"
    /\ head = 1
    /\ durable = 0
    /\ pending = FALSE
    /\ running = TRUE
    /\ active = FALSE
    /\ checkout = FALSE
    /\ writer = FALSE

Serving == running /\ posture = "Live" /\ ~pending

AdoptRoot ==
    /\ Serving
    /\ active' = ~active
    /\ UNCHANGED <<posture, head, durable, pending, running, checkout, writer>>

Checkout ==
    /\ Serving
    /\ ~checkout
    /\ checkout' = TRUE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, writer>>

ReleaseCheckout ==
    /\ checkout
    /\ checkout' = FALSE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, writer>>

AdmitWriter ==
    /\ Serving
    /\ ~writer
    /\ writer' = TRUE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, checkout>>

FinishWriter ==
    /\ writer
    /\ head' \in head..2
    /\ writer' = FALSE
    /\ UNCHANGED <<posture, durable, pending, running, active, checkout>>

BeginArchive ==
    /\ Serving
    /\ ~active
    /\ ~checkout
    /\ ~writer
    /\ pending' = TRUE
    /\ UNCHANGED <<posture, head, durable, running, active, checkout, writer>>

CommitArchive ==
    /\ running /\ pending /\ durable = 0
    /\ durable' = head
    /\ UNCHANGED <<posture, head, pending, running, active, checkout, writer>>

FinalizeArchive ==
    /\ running /\ pending /\ durable # 0
    /\ posture' = "Archived"
    /\ pending' = FALSE
    /\ UNCHANGED <<head, durable, running, active, checkout, writer>>

Crash ==
    /\ running /\ ~writer
    /\ running' = FALSE
    /\ pending' = FALSE
    /\ checkout' = FALSE
    /\ UNCHANGED <<posture, head, durable, active, writer>>

Reopen ==
    /\ ~running
    /\ running' = TRUE
    /\ posture' = IF durable = 0 THEN "Live" ELSE "Archived"
    /\ UNCHANGED <<head, durable, pending, active, checkout, writer>>

Next == AdoptRoot \/ Checkout \/ ReleaseCheckout \/ AdmitWriter \/ FinishWriter
        \/ BeginArchive \/ CommitArchive \/ FinalizeArchive \/ Crash \/ Reopen

Spec == Init /\ [][Next]_vars

ArchivePreservesHead == durable # 0 => durable = head
ArchiveExcludesActiveUse ==
    (pending \/ posture = "Archived") => ~active /\ ~checkout /\ ~writer
AcknowledgedArchiveIsDurable == posture = "Archived" => durable # 0
ArchivedHeadDoesNotMove == [][posture = "Archived" => head' = head]_vars
=================================================================================
