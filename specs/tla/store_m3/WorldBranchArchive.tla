---------------------------- MODULE WorldBranchArchive ----------------------------
EXTENDS Integers

\* One forked branch and its live descendant. Native and Signal state are
\* represented by the retained head, which archive never replaces or releases.
VARIABLES posture, head, durable, pending, running, active, checkout, writer, forking, forkHead

vars == <<posture, head, durable, pending, running, active, checkout, writer, forking, forkHead>>

Init ==
    /\ posture = "Live"
    /\ head = 1
    /\ durable = 0
    /\ pending = FALSE
    /\ running = TRUE
    /\ active = FALSE
    /\ checkout = FALSE
    /\ writer = FALSE
    /\ forking = FALSE
    /\ forkHead = 0

Serving == running /\ posture = "Live" /\ ~pending

AdoptRoot ==
    /\ Serving
    /\ active' = ~active
    /\ UNCHANGED <<posture, head, durable, pending, running, checkout, writer, forking, forkHead>>

Checkout ==
    /\ Serving
    /\ ~checkout
    /\ checkout' = TRUE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, writer, forking, forkHead>>

ReleaseCheckout ==
    /\ checkout
    /\ checkout' = FALSE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, writer, forking, forkHead>>

AdmitWriter ==
    /\ Serving
    /\ ~writer
    /\ writer' = TRUE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, checkout, forking, forkHead>>

FinishWriter ==
    /\ writer
    /\ head' \in head..2
    /\ writer' = FALSE
    /\ UNCHANGED <<posture, durable, pending, running, active, checkout, forking, forkHead>>

BeginArchive ==
    /\ Serving
    /\ ~active
    /\ ~checkout
    /\ ~writer
    /\ pending' = TRUE
    /\ UNCHANGED <<posture, head, durable, running, active, checkout, writer, forking, forkHead>>

CommitArchive ==
    /\ running /\ pending /\ durable = 0
    /\ durable' = head
    /\ UNCHANGED <<posture, head, pending, running, active, checkout, writer, forking, forkHead>>

FinalizeArchive ==
    /\ running /\ pending /\ durable # 0
    /\ posture' = "Archived"
    /\ pending' = FALSE
    /\ UNCHANGED <<head, durable, running, active, checkout, writer, forking, forkHead>>

BeginArchivedFork ==
    /\ running /\ posture = "Archived"
    /\ ~forking /\ forkHead = 0
    /\ forking' = TRUE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, checkout, writer, forkHead>>

CommitArchivedFork ==
    /\ running /\ forking
    /\ forkHead' = head
    /\ forking' = FALSE
    /\ UNCHANGED <<posture, head, durable, pending, running, active, checkout, writer>>

Crash ==
    /\ running /\ ~writer
    /\ running' = FALSE
    /\ pending' = FALSE
    /\ checkout' = FALSE
    /\ forking' = FALSE
    /\ UNCHANGED <<posture, head, durable, active, writer, forkHead>>

Reopen ==
    /\ ~running
    /\ running' = TRUE
    /\ posture' = IF durable = 0 THEN "Live" ELSE "Archived"
    /\ UNCHANGED <<head, durable, pending, active, checkout, writer, forking, forkHead>>

Next == AdoptRoot \/ Checkout \/ ReleaseCheckout \/ AdmitWriter \/ FinishWriter
        \/ BeginArchive \/ CommitArchive \/ FinalizeArchive \/ Crash \/ Reopen
        \/ BeginArchivedFork \/ CommitArchivedFork

Spec == Init /\ [][Next]_vars

ArchivePreservesHead == durable # 0 => durable = head
ArchiveExcludesActiveUse ==
    (pending \/ posture = "Archived") => ~active /\ ~checkout /\ ~writer
ArchivedForkUsesExactHead == forkHead # 0 => posture = "Archived" /\ forkHead = durable
AcknowledgedArchiveIsDurable == posture = "Archived" => durable # 0
ArchivedHeadDoesNotMove == [][posture = "Archived" => head' = head]_vars
=================================================================================
