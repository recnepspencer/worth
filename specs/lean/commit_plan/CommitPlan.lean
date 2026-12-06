/-
The managed compare-and-commit boundary. Lane admission includes the installed
occurrence checks and attachment of the original program. The trace records the
guards a candidate must pass, ending at preparation, provider progression, and
settlement. Funding, readmission, and preparation's internal checks retain
their own contracts. The lifecycle currentness marker stands for the check
during candidate admission, after retained replay can settle the attempt.

The historical table starts where each caller has its phase and the appropriate
lane custody. An inner ordinary continuation is reachable after the ordinary
guards. The unguarded inner entrances used by governance map to sealed
lifecycle plans. An unchecked direct use of those inner entrances has no plan.
-/

-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/commit_plan/lowering.rs:30-97 sha256:bd7b96c1e5a193375127ffb97541b022d3df3990d97f1ff405ec517e6edde127
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/progression.rs:16-65 sha256:45e09a39fbc40b44a21d7caa773e8911e34bca66f32fb8638ebf8bd4dc38482a
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/publication_guards.rs:6-57 sha256:351e54704bb2c49231a4fd6dab6b086edb2d65fb01c7d511b3d975865af4996c
-- proof-mirror: workspaces/worth-query/crates/worth-query-execution-query/src/domain_computation/primary_graph/application_attempt/provider_execution/phase/prepared/entry_custody/commit_plan.rs:202-222 sha256:aae8a47931e3bda16a1804758bb3838816ee78afd16ec0418efcd458af8218ff

namespace CommitPlan

inductive Lane where
  | direct | conditional | action | producer | requiredSource | editEnvelope
  deriving DecidableEq

inductive Causality where
  | ordinary | dryRun | correction
  deriving DecidableEq

inductive Currentness where
  | none | window | close
  deriving DecidableEq

structure OrdinaryOptions where
  lane : Lane
  causality : Causality
  observeOutput : Bool
  observeClient : Bool
  deriving DecidableEq

inductive Plan where
  | ordinary (options : OrdinaryOptions)
  | lifecycle (currentness : Currentness)

inductive Phase where
  | admitLane (lane : Lane)
  | posture
  | disclosure
  | retainClient
  | retainOutput
  | admitCausality (causality : Causality)
  | currentness (currentness : Currentness)
  | prepare
  | progress (publish : Bool)
  | settle
  deriving DecidableEq

def retain (keep : Bool) (phase : Phase) : List Phase :=
  if keep then [phase] else []

def clockGuard : Currentness → List Phase
  | .none => []
  | .window => [.currentness .window]
  | .close => [.currentness .close]

def lower : Plan → List Phase
  | .ordinary o =>
    [.admitLane o.lane, .posture, .disclosure] ++
      retain o.observeClient .retainClient ++ retain o.observeOutput .retainOutput ++
      [.admitCausality o.causality, .prepare, .progress (o.causality != .dryRun), .settle]
  | .lifecycle c => clockGuard c ++ [.prepare, .progress true, .settle]

def isEffect : Phase → Bool
  | .prepare | .progress _ | .settle => true
  | _ => false

theorem ordinary_guards_before_effect (o : OrdinaryOptions) :
    let preflight := (lower (.ordinary o)).takeWhile (fun p => !isEffect p)
    .posture ∈ preflight ∧ .disclosure ∈ preflight := by
  cases o with
  | mk lane causality output client =>
    cases output <;> cases client <;> simp [lower, retain, isEffect]

theorem all_guards_and_rejections_precede_preparation (p : Plan) :
    ((lower p).dropWhile (fun phase => !isEffect phase)) =
      match p with
      | .ordinary o => [.prepare, .progress (o.causality != .dryRun), .settle]
      | .lifecycle _ => [.prepare, .progress true, .settle] := by
  cases p with
  | ordinary options =>
    cases options with
    | mk lane causality output client =>
      cases output <;> cases client <;> simp [lower, retain, isEffect]
  | lifecycle currentness => cases currentness <;> rfl

inductive Refusal where
  | elevationTransitionRequired | lane | publicationPosture | originalProgram | causality
  deriving DecidableEq

structure Admission where
  elevationBound : Bool
  laneAdmitted : Bool
  publicationPosture : Bool
  originalProgram : Bool
  causalityAdmitted : Bool

def refusalAt (a : Admission) : Phase → Option Refusal
  | .admitLane _ => if a.laneAdmitted then none else some .lane
  | .posture => if a.publicationPosture then none else some .publicationPosture
  | .disclosure => if a.originalProgram then none else some .originalProgram
  | .admitCausality _ => if a.causalityAdmitted then none else some .causality
  | _ => none

def firstRefusal (a : Admission) : List Phase → Option Refusal
  | [] => none
  | phase :: tail =>
    match refusalAt a phase with
    | some cause => some cause
    | none => firstRefusal a tail

/-- Elevation has priority over lane-specific rejection. Other posture denials
    are applied after lane admission. -/
def runAdmission (a : Admission) (trace : List Phase) : Option Refusal :=
  if trace.contains .posture && a.elevationBound then some .elevationTransitionRequired
  else firstRefusal a trace

theorem elevation_refused_for_every_ordinary_option
    (o : OrdinaryOptions) (a : Admission) (bound : a.elevationBound = true) :
    runAdmission a (lower (.ordinary o)) = some .elevationTransitionRequired := by
  cases o.lane <;> simp [runAdmission, lower, bound]

theorem skipping_posture_allows_an_elevation_bound_program :
    let trace := lower (.ordinary ⟨.direct, .dryRun, true, true⟩)
    let a : Admission := ⟨true, true, true, true, true⟩
    runAdmission a trace = some .elevationTransitionRequired ∧
    runAdmission a (trace.filter (· != .posture)) = none := by
  decide

theorem skipping_disclosure_allows_an_undisclosed_correction :
    let trace := lower (.ordinary ⟨.action, .correction, false, false⟩)
    let a : Admission := ⟨false, true, true, false, true⟩
    runAdmission a trace = some .originalProgram ∧
    runAdmission a (trace.filter (· != .disclosure)) = none := by
  decide

/-- Facts supplied by callers at the historical low-level entrances. The two
    histories of the central inner entrance have different custody. -/
inductive InnerCustody where
  | ordinary (options : OrdinaryOptions)
  | lifecycle (currentness : Currentness)

inductive Entrance where
  | application
  | programAction (cause : Causality)
  | outputProducer
  | requiredOutputSource (cause : Causality)
  | inAdvancement
  | inEditEnvelope (cause : Causality)
  | retainedInAdvancement
  | withOutputObservation (lane : Lane) (output : Bool)
  | withCausality (lane : Lane) (output : Bool) (cause : Causality)
  | withCausalityUnderCoordination (lane : Lane) (output : Bool) (cause : Causality)
  | inner
  | innerWithCurrentness (currentness : Currentness)
  | innerWithCurrentnessAndAftermath (currentness : Currentness)
  | innerUnderCoordination (custody : InnerCustody)

def migrate : Entrance → Plan
  | .application | .inAdvancement => .ordinary ⟨.direct, .ordinary, false, false⟩
  | .programAction cause => .ordinary ⟨.action, cause, false, false⟩
  | .outputProducer => .ordinary ⟨.producer, .ordinary, true, false⟩
  | .requiredOutputSource cause => .ordinary ⟨.requiredSource, cause, true, false⟩
  | .inEditEnvelope cause => .ordinary ⟨.editEnvelope, cause, false, false⟩
  | .retainedInAdvancement => .ordinary ⟨.direct, .ordinary, false, true⟩
  | .withOutputObservation lane output => .ordinary ⟨lane, .ordinary, output, false⟩
  | .withCausality lane output cause
  | .withCausalityUnderCoordination lane output cause => .ordinary ⟨lane, cause, output, false⟩
  | .inner => .lifecycle .none
  | .innerWithCurrentness c | .innerWithCurrentnessAndAftermath c => .lifecycle c
  | .innerUnderCoordination (.ordinary options) => .ordinary options
  | .innerUnderCoordination (.lifecycle c) => .lifecycle c

/-- Steps of the old inner path that were common to all callers; the mode
    was passed in, and currentness was present only on the lifecycle lane. -/
def legacyInner (publish : Bool) : Currentness → List Phase
  | .none => [.prepare, .progress publish, .settle]
  | .window => [.currentness .window, .prepare, .progress publish, .settle]
  | .close => [.currentness .close, .prepare, .progress publish, .settle]

def legacyOrdinary (lane : Lane) (output client : Bool) (cause : Causality) : List Phase :=
  .admitLane lane :: .posture :: .disclosure ::
    (if client then [.retainClient] else []) ++
    (if output then [.retainOutput] else []) ++
    [.admitCausality cause] ++ legacyInner (cause != .dryRun) .none

def legacyTrace : Entrance → List Phase
  | .application => legacyOrdinary .direct false false .ordinary
  | .programAction cause => legacyOrdinary .action false false cause
  | .outputProducer => legacyOrdinary .producer true false .ordinary
  | .requiredOutputSource cause => legacyOrdinary .requiredSource true false cause
  | .inAdvancement => legacyOrdinary .direct false false .ordinary
  | .inEditEnvelope cause => legacyOrdinary .editEnvelope false false cause
  | .retainedInAdvancement => legacyOrdinary .direct false true .ordinary
  | .withOutputObservation lane output => legacyOrdinary lane output false .ordinary
  | .withCausality lane output cause => legacyOrdinary lane output false cause
  | .withCausalityUnderCoordination lane output cause => legacyOrdinary lane output false cause
  | .inner => legacyInner true .none
  | .innerWithCurrentness c => legacyInner true c
  | .innerWithCurrentnessAndAftermath c => legacyInner true c
  | .innerUnderCoordination (.ordinary o) => legacyOrdinary o.lane o.observeOutput o.observeClient o.causality
  | .innerUnderCoordination (.lifecycle c) => legacyInner true c

private theorem ordinary_trace (o : OrdinaryOptions) :
    lower (.ordinary o) = legacyOrdinary o.lane o.observeOutput o.observeClient o.causality := by
  simp [lower, legacyOrdinary, legacyInner, retain, List.append_assoc]

private theorem lifecycle_trace (c : Currentness) :
    lower (.lifecycle c) = legacyInner true c := by
  cases c <;> rfl

theorem each_legacy_entrance_preserves_its_lowered_sequence (entrance : Entrance) :
    lower (migrate entrance) = legacyTrace entrance := by
  cases entrance with
  | innerUnderCoordination custody =>
    cases custody
    · exact ordinary_trace _
    · exact lifecycle_trace _
  | inner => exact lifecycle_trace _
  | innerWithCurrentness c | innerWithCurrentnessAndAftermath c => exact lifecycle_trace c
  | _ => exact ordinary_trace _

/-- Totality includes progress and settlement for every typed combination,
    with a unique preparation phase after the guards. -/
theorem lowering_total (p : Plan) :
    ∃ guards publish,
      lower p = guards ++ [.prepare, .progress publish, .settle] ∧
      (guards.all fun phase => !isEffect phase) = true := by
  cases p with
  | ordinary o =>
    refine ⟨[.admitLane o.lane, .posture, .disclosure] ++
      retain o.observeClient .retainClient ++ retain o.observeOutput .retainOutput ++
      [.admitCausality o.causality], o.causality != .dryRun, ?_, ?_⟩
    · simp [lower, List.append_assoc]
    · cases o.observeClient <;> cases o.observeOutput <;> rfl
  | lifecycle c =>
    exact ⟨clockGuard c, true, rfl, by cases c <;> rfl⟩

end CommitPlan
