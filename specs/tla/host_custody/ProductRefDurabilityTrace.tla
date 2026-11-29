--------------------- MODULE ProductRefDurabilityTrace ----------------------
EXTENDS ProductRefDurability, Sequences, TraceData

VARIABLE pc
traceVars == <<vars, pc>>

TraceInit == Init /\ pc = 1

Step(row) ==
    /\ CASE row.action = "Fork" -> Fork
         [] row.action = "Advance" -> Advance
         [] row.action = "RefuseStale" -> RefuseStale
         [] row.action = "Integrate" -> Integrate
         [] row.action = "Discard" -> Discard
         [] row.action = "Reclaim" -> Reclaim(row.branch)
         [] row.action = "RefuseReclaim" -> RefuseReclaim(row.branch)
         [] row.action = "Restart" -> Restart
    /\ head' = row.head
    /\ Cardinality(Reclaimed') = row.reclaims

TraceStep ==
    /\ pc <= Len(Trace)
    /\ Step(Trace[pc])
    /\ pc' = pc + 1

TraceSpec == TraceInit /\ [][TraceStep]_traceVars /\ WF_traceVars(TraceStep)
TraceAccepted == <>(pc = Len(Trace) + 1)
=============================================================================
