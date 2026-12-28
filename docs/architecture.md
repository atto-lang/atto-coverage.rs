# G8 architecture and integration contract

The compiler emits a versioned map of dense probe ordinals to stable semantic IDs,
source locations, kinds and exact artifact/compiler/config identities. A producer
must compute actual artifact hashes and preserve the semantic mapping through
optimization. The host imports immutable maps and test-attributed run receipts
into runtime.sqlite. The static index remains independent; join by semantic ID
AND exact build/map identity (not file/line alone). Historical hits never satisfy
a new map. The cov_ prefix leaves space for AttoIndex-owned runtime tables.
SQLite is not linked into instrumented guest code.

This initial slice measures declared sites, not completeness of the declared
obligation inventory. No unreachable exclusions, proof validation, MC/DC,
ordered path inference, automatic fault injection or semantic assertions are
implemented yet. A zero-hit error site is uncovered, not proven unreachable.
The declared-sites gate is deliberately distinct from G8 certification. Reports
are self-reported producer evidence; external CI must authenticate source tree,
artifact, compiler, configuration, execution and test results. Never treat
unexecuted, unsupported or incomplete evidence as release qualification.

Compiler lowering plan:
1. Enumerate normative semantic obligations at typed IR / CFG, including
   exceptional and cleanup edges, independent of tracing.
2. Insert intrinsic probes at exact edges; keep source semantic identity through
   optimization, inlining and specialization. Disabled builds omit all probes,
   counter storage and runtime dependency.
3. Reserve bounded per-actor or worker banks; the reference atomic primitive
   allocates nothing per hit. MAX denotes possible saturation. Quiesce before
   exporting; never reset while writers exist. Targets lacking 32-bit atomics
   need a qualified backend-specific implementation.
4. Record deterministic fault schedules, assertions and lifecycle invariants
   separately from hit counts. Capture ordered events only in explicit bounded
   modes; coverage cannot reconstruct chronology or dataflow.
5. Implement normative compiler completeness manifests, negative compile tests,
   per-target exact-tree CI, mutation tests and checked formal proofs.

AttoIndex MCP integration: the coverage server exposes typed read-only queries
over runtime.sqlite via stdio; no arbitrary SQL or source writes. AttoIndex can
reuse the versioned SQL schema or query this server; it should own the eventual
cross-database static + runtime + proof MCP tools. Runtime data never includes
variable values by default. Apply per-project filesystem trust and retention.
A hostile local database or producer is outside this initial trust model.

Roadmap: [AttoLang 1.0](https://chatgpt.com/space/page_ce18e818187c8191af3fe006c56df265);
[AttoIndex](https://github.com/atto-lang/atto-index.rs).

Public CLI: `atto coverage`; `atto-coverage` is the internal executable extension
that the main CLI discovers and launches. Never source shell code from a project.

## Fixed-size actor snapshot aggregation

A lifecycle coordinator supplies a sealed, exact sorted roster of nonzero actor
incarnation IDs and exact map/session digests. A bank can issue a receipt only
after its own admission is sealed and all of its writer leases retire.
The allocation-free Rust runtime aggregate matches the native C++ contract in
atto-source.llvm #1196: one receipt per expected incarnation, no duplicates,
no mixed map/session, no pending or contradictory saturation status. The
caller provides scratch and output arrays. Invalid batches leave output
unchanged. Merge using saturating addition; MAX is a conservative loss sentinel
even if the exact mathematical sum is MAX. Neither caller-supplied identity
nor roster completeness is authenticated by this helper. The scheduler must
close actor creation before freezing the roster, prevent incarnation reuse
within a session, retain retired banks, and certify the complete roster.
Do not use this helper as a proof of dynamic actor admission or WCET.

### Retirement boundary

Construct each ActorCoverageBank once with the immutable incarnation, map and
session identity. The trusted lifecycle coordinator must freeze admission,
retain each admitted incarnation even after termination, drain ordinary
writers, dispatch cleanup once, and only publish after all successful cleanup
and receipt obligations complete. Cleanup failure cannot qualify a cohort.
A receipt is a declared value, not an authenticated capability; repeated reads
of one bank are allowed, but a duplicate incarnation within a cohort is denied.
The bounded serialized coordinator model explores normal stop, cancellation
and panic, including failed cleanup, and is not an implementation of the
scheduler or a weak-memory proof.

The fixed-array and borrowed slice cohort entry points share one validator and saturating aggregation implementation. The slice adapter preserves caller-provided scratch/output and runtime-sized roster admission from #20, without copying counter arrays. actor_snapshot_into captures a sealed bank into caller-owned storage, avoiding a second counter array on the stack. This is a proposed consolidation of #20/#21, not a merged runtime guarantee. Rust tests exercise both adapters on the same reference vectors; independently executed finite Python cases are model evidence, not Rust execution.

### Shared publication contract

Forge #419 and LLVM #1196 distinguish diagnostic snapshots from exactly one
local publication handoff. A saturated result is still incomplete evidence;
failed cleanup, missing receipts or unfrozen admission block publication.
The Rust PreparedCohort borrows caller-owned validated aggregate storage;
it cannot be copied or cloned and exposes repeatable read-only diagnostics.
The trusted scheduler must create at most one prepared value per healthy,
frozen session. Local handoff is not durable exactly-once persistence.
The SMT abstraction verifies seven invariants and three negative controls;
it assumes serialized access and immutable readiness/counts. Rust tests
are source-authored, not locally executed (Cargo unavailable).
