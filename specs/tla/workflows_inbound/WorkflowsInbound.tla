-------------------------- MODULE WorkflowsInbound --------------------------
EXTENDS Naturals

VARIABLES wall, tick, latched, prepared, sampled, samples, custody, effects
vars == <<wall, tick, latched, prepared, sampled, samples, custody, effects>>
Deadline == 1
NoSample == Deadline + 1
EvictionHorizon == 2
Terminal == custody \in {"Completed", "Compacted"}

Init ==
    /\ wall = 0
    /\ tick = 0
    /\ latched = FALSE
    /\ prepared = FALSE
    /\ sampled = NoSample
    /\ samples = 0
    /\ custody = "Pending"
    /\ effects = 0

\* Preparation observes the wall once. A latched refusal needs no fresh reading.
Prepare(reads) ==
    /\ ~prepared
    /\ reads \in (IF latched THEN 0..1 ELSE {1})
    /\ prepared' = TRUE
    /\ sampled' = IF reads = 1 THEN wall ELSE NoSample
    /\ samples' = reads
    /\ UNCHANGED <<wall, tick, latched, custody, effects>>

\* Settle uses the captured reading even if the wall has moved since preparation.
Settle ==
    /\ prepared
    /\ prepared' = FALSE
    /\ sampled' = NoSample
    /\ latched' = (latched \/ (sampled # NoSample /\ sampled >= Deadline))
    /\ UNCHANGED <<wall, tick, samples, custody, effects>>

Reopen ==
    /\ prepared' = FALSE
    /\ sampled' = NoSample
    /\ samples' = 0
    /\ UNCHANGED <<wall, tick, custody, effects>>
    /\ latched' = latched

\* The canonical World original publishes the edit and terminal together.
Complete ==
    /\ custody = "Pending"
    /\ custody' = "Completed"
    /\ effects' = effects + 1
    /\ tick' = 0
    /\ UNCHANGED <<wall, latched, prepared, sampled, samples>>

Duplicate ==
    /\ Terminal
    /\ UNCHANGED vars

SetWall(reading) ==
    /\ reading \in 0..Deadline
    /\ wall' = reading
    /\ UNCHANGED <<tick, latched, prepared, sampled, samples, custody, effects>>

Tick ==
    /\ tick < EvictionHorizon
    /\ tick' = tick + 1
    /\ UNCHANGED <<wall, latched, prepared, sampled, samples, custody, effects>>

\* Delivery custody compacts against monotonic time. The original remains.
Compact ==
    /\ custody = "Completed"
    /\ tick = EvictionHorizon
    /\ custody' = "Compacted"
    /\ UNCHANGED <<wall, tick, latched, prepared, sampled, samples, effects>>

Next ==
    \/ \E reading \in 0..Deadline : SetWall(reading)
    \/ Tick
    \/ \E reads \in 0..1 : Prepare(reads)
    \/ Settle
    \/ Reopen
    \/ Complete
    \/ Duplicate
    \/ Compact

Spec == Init /\ [][Next]_vars
TypeOK == /\ wall \in 0..Deadline /\ tick \in 0..EvictionHorizon
          /\ latched \in BOOLEAN /\ prepared \in BOOLEAN
          /\ sampled \in 0..NoSample /\ samples \in Nat
          /\ custody \in {"Pending", "Completed", "Compacted"} /\ effects \in Nat
DeadlineLatchMonotone == [][latched => latched']_vars
SingleSamplePerAttempt == samples <= 1
SampleCarriedDuringAttempt ==
    [][(prepared /\ prepared') => (sampled' = sampled /\ samples' = samples)]_vars
DeadlineDecisionUsesPreparation ==
    [][(prepared /\ ~prepared' /\ samples' = 1) =>
       (latched' = (latched \/ sampled >= Deadline))]_vars
InboundAtMostOneDomainEffect == /\ effects <= 1 /\ Terminal = (effects = 1)
=============================================================================
