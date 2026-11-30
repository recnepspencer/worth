-------------------------- MODULE SemanticGitTrace --------------------------
EXTENDS SemanticGit, TraceData

VARIABLE pc
traceVars == <<vars, pc>>

TraceInit == Init /\ pc = 1

\* Each row names an action, the World parents it was given, and the receipt
\* parents Rust recorded for a new Relational commit.
Step(row) ==
    CASE row.action = "PublishOrdinary" ->
            /\ PublishOrdinary(row.parent)
            /\ receipt'[NextRelational] = row.receipt
      [] row.action = "AdvanceOtherComponent" -> AdvanceOtherComponent(row.parent)
      [] row.action = "PublishMergeCommit" ->
            /\ PublishMergeCommit(row.mainline, row.source)
            /\ receipt'[NextRelational] = row.receipt

TraceStep ==
    /\ pc <= Len(Trace)
    /\ Step(Trace[pc])
    /\ pc' = pc + 1

TraceSpec == TraceInit /\ [][TraceStep]_traceVars /\ WF_traceVars(TraceStep)
TraceAccepted == <>(pc = Len(Trace) + 1)
=============================================================================
