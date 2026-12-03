/** Whole-product naming/workflow changes and a consumer's impact preview.
 * proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/impact.rs:65-120 sha256:f035ebe6a054eced0fd7093cf983c58c77eab83af53f40a11fe4039716e0e797
 * proof-mirror: workspaces/worth-query/crates/worth-query-execution/src/domain_computation/primary_graph/product_operation/branch_merge/impact.rs:205-271 sha256:ce0bccf6e41824e5ea3174103dea05a6e71fdab020b3f37f94b114dfb8f8ca5a
 */
module MergeImpact {
  const DROP_NAMING: bool

  type State = {
    kind: str,
    changed: bool,
    whole: bool,
    extended: bool,
    declared: bool,
    reported: bool,
  }

  var sample: State

  pure val kinds = Set("Naming", "Workflow")
  pure val flags = Set(false, true)

  action start = sample' = {
    kind: "Naming", changed: false, whole: false,
    extended: false, declared: false, reported: false,
  }
  action init = start

  // A change to the state the caller reads is observable only through a
  // whole-product preview. Extended contracts may read either state.
  pure def relevant(s: State): bool =
    s.changed and s.whole and (s.extended or s.declared)

  action observe(s: State): bool = sample' = s.with("reported",
    relevant(s) and not(DROP_NAMING and s.kind == "Naming"))

  action step = {
    nondet kind = kinds.oneOf()
    nondet changed = flags.oneOf()
    nondet whole = flags.oneOf()
    nondet extended = flags.oneOf()
    nondet declared = flags.oneOf()
    observe({ kind: kind, changed: changed, whole: whole,
      extended: extended, declared: declared, reported: false })
  }

  val sound = relevant(sample) == sample.reported
  action replay(s: State): bool = all { kinds.contains(s.kind), observe(s) }
  def matches(s: State): bool = sample == s
}

module MergeImpactPreview {
  import MergeImpact(DROP_NAMING = false) as Model
  action start = Model::start
  action init = Model::init
  action step = Model::step
  val sound = Model::sound
  action replay(s: Model::State): bool = Model::replay(s)
  def matches(s: Model::State): bool = Model::matches(s)
}

module MergeImpactDropsNaming {
  import MergeImpact(DROP_NAMING = true).*
}
