# WORTH Documentation

This directory holds the public documentation for the WORTH platform. Start
here to find the right document for your question.

Internal milestone plans live in [`plans/`](../plans/). They record what the
team intends to build and what is complete. They are not consumer
documentation.

## Reading order

Read these in order the first time. Keep the Glossary open as a reference while you read the others.

| # | Document | Answers |
|---|---|---|
| 1 | [Platform README](../README.md) | What is WORTH? Which crates exist, and what does each one do? |
| 2 | [Features & Capabilities](../features.md) | What can WORTH do, and how do the capabilities fit together? |
| 3 | [Philosophy](philosophy.md) | Why is the platform shaped this way? Why are truth, state, and authority kept apart? |
| 4 | [How WORTH Works](how-it-works.md) | What happens to a request, from declaration to publication? What do the runtimes guarantee? |
| 5 | [Glossary](glossary.md) | What exactly does a term such as *basis*, *admission*, *performed*, or *settled* mean? |
| 6 | [Build an Application](build-an-application.md) | What exactly do I call to declare features and a program, install the application graph, author and run workflows, and adopt a new program? |
| 7 | [API Map](api.md) | Which crate do I import for my job? Where is the reference documentation? |
| 8 | [Capability Index](capability-index.md) | Is this supported, and what is the one way to do it? What are the known gaps? |
| 9 | [Use an Application Home](application-home.md) | How do I keep data on disk: open, initialize, write, retry, close, reopen, recover and discard a Home? |

## Find a document by task

| I want to... | Read |
|---|---|
| Browse what WORTH can do in plain language | [Features & Capabilities](../features.md) |
| Understand the platform in five minutes | [Platform README](../README.md) |
| Understand the reasons behind a rule | [Philosophy](philosophy.md) |
| Build an application on WORTH | [Build an Application](build-an-application.md) |
| Explain a query result or an authored operation | [Inspect original evidence](build-an-application.md#inspect-original-source-and-query-evidence) |
| Check whether a capability exists before building one | [Capability Index](capability-index.md) |
| Declare features and a program | [Build an Application §3](build-an-application.md#3-declare-features-and-the-program) |
| Add a feature without repeating registration and runtime wiring | [Complete feature definitions](build-an-application.md#complete-feature-definitions) |
| Declare operation reads, writes and preconditions once | [Operation access](build-an-application.md#21-declare-operation-access-once) |
| Run pure computation with tracked inputs and owner completion | [Managed and partitioned computation](build-an-application.md#36-declare-and-install-a-partitioned-managed-computation) |
| Preserve authored source while regenerating output after a code change | [Application build identity](build-an-application.md#application-build-identity) |
| Retain an original action through refusal, delivery and close | [Owning actions](build-an-application.md#53-execute-through-the-program) |
| Install the application graph | [Build an Application §4](build-an-application.md#4-install-or-reopen) |
| Store application data durably (open, close, retry, crash behavior, discard) | [Use an Application Home](application-home.md) |
| Author, publish, and run workflows | [Build an Application §6](build-an-application.md#6-author-publish-and-run-workflows) |
| Move a branch to a new program revision | [Build an Application §7](build-an-application.md#7-adopt-a-new-program-on-a-branch) |
| Find which crate to import for any other job | [API Map](api.md) |
| Understand what the runtimes guarantee to my code | [How WORTH Works](how-it-works.md) |
| Look up a term | [Glossary](glossary.md) |
| Contribute code to the platform | [Coding Guidelines](coding-guidelines/) and [AGENTS.md](../AGENTS.md) |
| Set up native Windows development and sccache | [Windows development setup](development/windows.md) (iteration migration destination and current prerequisites) |
| Understand the iteration refactor and first crate migration | [Iteration architecture migration](../plans/cross-runtime/iteration-speed.md) and [Relational cutover](../plans/WORTH-relational/iteration-cutover.md) |
| See what is planned or in progress | [`plans/`](../plans/) |

## Coding guidelines

The engineering laws that bind every change to the platform:

| Document | Scope |
|---|---|
| [MENTALITY.md](coding-guidelines/MENTALITY.md) | The foundational mindset: build order, enforcement, authority before derivation |
| [arch_laws.md](coding-guidelines/arch_laws.md) | Facades, typed phase progression, envelopes, precedence |
| [composition_laws.md](coding-guidelines/composition_laws.md) | One named responsibility per file |
| [domain_structure_laws.md](coding-guidelines/domain_structure_laws.md) | Physical boundaries preserve meaning and authority |
| [perf_laws.md](coding-guidelines/perf_laws.md) | Hot-path honesty and carried proof |
| [testing_laws.md](coding-guidelines/testing_laws.md) | Fixture honesty and real boundaries |
| [dx_laws.md](coding-guidelines/dx_laws.md) | Developer experience as a real code target |
| [qa_review_guide.md](coding-guidelines/qa_review_guide.md) | How changes are reviewed |

## Notes for AI agents

- Start with [Features & Capabilities](../features.md) to see what WORTH already provides.

- Read in this order: [Philosophy](philosophy.md), then
  [How WORTH Works](how-it-works.md) (its section 17 is a summary for you),
  then [API Map §1](api.md#1-the-rule-in-one-sentence).
- To write an application, work from
  [Build an Application](build-an-application.md). It is the centerpiece: the
  real calls for features, programs, installation, workflows, and adoption,
  with a do/don't list and a table of plan names that do not exist.
- Begin new features with its [complete feature definition](build-an-application.md#complete-feature-definitions)
  path. The lower-level builders explain the projections and specialized cases;
  ordinary features should not maintain parallel schema, handler, producer and
  output-root rosters.
- Treat [Philosophy](philosophy.md) and [How WORTH Works](how-it-works.md) as
  the platform's mental model. Crate guides add API detail but do not change
  that model.
- Before you conclude that the platform lacks a capability, follow the
  procedure in the [Capability Index](capability-index.md). Do not build a
  second way to do something the platform already does.
- Rust names in these documents are checked by review. Only the code blocks
  marked `<!-- compiled: X -->` in
  [Build an Application](build-an-application.md) are compiled and checked in
  CI. When a document and the source disagree, the source wins; see
  [Which source wins](capability-index.md#which-source-wins). If a name you
  need is not on an audience facade listed in the [API Map](api.md), do not
  import it.
- Definitions in the [Glossary](glossary.md) are normative. When a crate guide
  and the glossary disagree, report the disagreement.
- `plans/` describes intent. Do not treat a plan as proof that a feature exists.
