----------------------- MODULE WorkflowsInboundTrace ------------------------
EXTENDS WorkflowsInbound, Sequences, TraceData

VARIABLE pc
traceVars == <<vars, pc>>

TraceInit == Init /\ pc = 1

Step(row) ==
    CASE row.action = "SetWall" -> SetWall(row.reading)
      [] row.action = "Attempt" ->
            IF prepared
            THEN Settle /\ latched' = row.latched
            ELSE \E reads \in 0..1 : Prepare(reads)
      [] row.action = "ReopenWorkflow" ->
            /\ Reopen
            /\ latched' = row.latched
      [] row.action = "ReopenInbound" ->
            /\ Reopen
            /\ Terminal' = row.terminal
            /\ effects' = row.effects
      [] row.action = "Complete" ->
            /\ Complete
            /\ Terminal' = row.terminal
            /\ effects' = row.effects
      [] row.action = "Duplicate" ->
            /\ Duplicate
            /\ Terminal' = row.terminal
            /\ effects' = row.effects

TraceStep ==
    /\ pc <= Len(Trace)
    /\ Step(Trace[pc])
    /\ pc' = IF Trace[pc].action = "Attempt" /\ ~prepared THEN pc ELSE pc + 1

TraceSpec == TraceInit /\ [][TraceStep]_traceVars /\ WF_traceVars(TraceStep)
TraceAccepted == <>(pc = Len(Trace) + 1)
=============================================================================
