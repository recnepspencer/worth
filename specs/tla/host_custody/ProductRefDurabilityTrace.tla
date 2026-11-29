--------------------- MODULE ProductRefDurabilityTrace ----------------------
EXTENDS ProductRefDurability, Sequences, TraceData

VARIABLE pc
traceVars == <<vars, pc>>

TraceInit == Init /\ pc = 1

Step(row) ==
    /\ CASE row.action = "Fork" -> Fork /\ expected' = row.expected
         [] row.action = "Advance" -> Advance
         [] row.action = "RefuseStale" -> RefuseStale
         [] row.action = "Integrate" -> IF Integrating THEN FlushIntegrate ELSE StageIntegrate
         [] row.action = "Discard" -> Discard
         [] row.action = "CloseBranch" -> CloseBranch(row.branch)
         [] row.action = "RefuseCloseBranch" -> RefuseCloseBranch(row.branch)
         [] row.action = "Restart" -> Restart
    /\ head' = row.head

TraceStep ==
    /\ pc <= Len(Trace)
    /\ Step(Trace[pc])
    /\ pc' = IF Trace[pc].action = "Integrate" /\ ~Integrating THEN pc ELSE pc + 1

TraceSpec == TraceInit /\ [][TraceStep]_traceVars /\ WF_traceVars(TraceStep)
TraceAccepted == <>(pc = Len(Trace) + 1)
=============================================================================
