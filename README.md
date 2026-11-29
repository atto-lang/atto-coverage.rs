# AttoCoverage

Compiler-native semantic coverage, execution evidence and release qualification for AttoLang. **Mandatory AttoLang 1.0 release gate G8.** AttoCoverage is the runtime-evidence companion to [AttoIndex](https://github.com/atto-lang/atto-index.rs), the compiler-native static semantic index and local MCP toolchain. Neither gate is certified yet.

## Goals

- Measure semantic obligations, not just lines: functions, regions, branches, conditions, error propagation, cleanup, ownership, cancellation, actor lifecycle and resource operations.
- Require 100% of applicable reachable release obligations, independently specified assertions for critical outcomes, deterministic fault injection, and checked proofs for any unreachable exemption. No silent exclusions or denominator reduction. MC/DC and proof-aware qualification remain work items.
- Bind evidence to the exact source tree, compiler, configuration, backend, target, executable artifact, static manifest, lowered map, test inventory and qualification policy.
- Preserve zero-GC-capable execution and full AOT compilation. Coverage-disabled guests must have no probes, counter storage, runtime linkage or initialization. Enabled probes must be bounded, allocation-free, non-throwing and non-suspending, without per-hit I/O or mandatory JIT. Target-specific atomic support must be qualified.
- Operate offline. SQLite, MCP, proof checking and evidence processing belong on the host, never in the ordinary guest runtime.

## Architecture

Compiler checked IR → semantic obligation inventory → canonical probe plan → independently derived post-lowering map → AOT guest execution → exact-map test receipts → transactional SQLite collector → qualification gates and read-only local MCP.

The compiler must derive the inventory before optimization and derive the lowered map from the actual retained probes after optimization; copying the inventory is not a machine-code verification. Dense ordinals are assigned by sorted semantic IDs, independent of visitation order. A semantic site hit is an observation, not proof that the operation succeeded or that a cleanup occurred exactly once. Critical outcomes require separately asserted state and resource invariants.

The intended local workspace layout is:

    .atto/index/static.sqlite    # AttoIndex compiler facts
    .atto/index/runtime.sqlite   # AttoCoverage exact-map execution evidence

Separate databases have separate snapshots; a join is not an atomic cross-database transaction. Join by exact map ID, compatible static manifest digest and semantic ID, never by line number or guessed name. Missing or mismatched facts are unknown/unmapped, not unreachable. Hit counts do not imply event order or causal paths. Evidence classes (compiler-resolved, possible, observed, proven, unknown) must remain distinct.

## Implementation and usage (draft branches)

Main currently contains project documentation. The following commands describe the proposed implementation on the open PR stack, not a released installation:

- [#1 foundation](https://github.com/atto-lang/atto-coverage.rs/pull/1): host SQLite store, allocation-free no_std counter primitive, exact-map receipts, basic gate, read-only stdio MCP and a draft Node-hosted Wasm runner.
- [#2 qualification](https://github.com/atto-lang/atto-coverage.rs/pull/2): independently specified test inventory and declared coverage/semantic assertion checks.
- [#3 compiler contract](https://github.com/atto-lang/atto-coverage.rs/pull/3): pre-optimization inventory, deterministic probe planner, lowered-map verifier and bounded executable reference experiments.

Build and test the implementation branch with `cargo build --workspace` and `cargo test --workspace`. Install the internal `atto-coverage` executable alongside the main CLI (or configure ATTO_COVERAGE_CLI). Create the database directory before importing. Proposed commands:

```sh
atto coverage plan-probes inventory.json
atto coverage verify-map inventory.json lowered-map.json
atto coverage import-map .atto/index/runtime.sqlite lowered-map.json
atto coverage import-run .atto/index/runtime.sqlite run.json
atto coverage run .atto/index/runtime.sqlite lowered-map.json guest.wasm --test-id TEST_ID
atto coverage list-maps .atto/index/runtime.sqlite
atto coverage summary .atto/index/runtime.sqlite MAP_ID
atto coverage gate .atto/index/runtime.sqlite MAP_ID
atto coverage qualify .atto/index/runtime.sqlite policy.json
atto coverage qualify-semantic .atto/index/runtime.sqlite policy.json
atto coverage mcp .atto/index/runtime.sqlite
```

The explicit `run` lane in #1 executes a supported prebuilt Wasm guest using the embedded Node runner; it checks the artifact digest and counter count, rejects unsupported imports, and records traps/panic and saturated counters as nonqualifying evidence. The corresponding draft compiler producer is [atto-source.rs #897](https://github.com/atto-lang/atto-source.rs/pull/897); full typed-IR semantic instrumentation, exact-head execution receipts and cross-backend qualification remain open. Bare `atto coverage` must fail explicitly until automatic compiler/test integration exists. Map import returns the SHA-256 ID of the typed v1 map, retaining site order. Run receipts include immutable run ID, test ID, exact map ID, completion/pass status, loss count, dense counters and optional assertion records. Conflicting reuse, incorrect counter counts, invalid identities and claims of complete saturated/lossy evidence must fail. Only complete passing loss-free runs qualify. Use a fresh database for each qualification session.

An independent policy names the exact map, every expected test and required obligation kinds. Semantic policies additionally bind each required assertion to semantic ID, test ID and contract ID. Missing tests, duplicate receipts, missing obligations, failed/incomplete tests or wrong-site/wrong-test assertions must fail. A successful declared-site or semantic policy gate is not G8 certification: completeness and truth of producer claims require independent evidence.

### Local MCP

Configure an MCP client with command `atto` and arguments `["coverage","mcp","/absolute/path/to/runtime.sqlite"]`. The draft supports newline-delimited JSON-RPC, initialization and read-only typed tools: `list_coverage_maps`, `coverage_summary`, `find_uncovered_sites`, `find_tests_covering`. Paginate by map ID, ordinal or test ID. No network listener or arbitrary SQL in MCP.

The optional static manifest digest is SHA-256 over compact UTF-8 JSON of the declared configuration and unit ID/fingerprint pairs sorted in binary UTF-8 order. It must be emitted by the same compiler invocation as static facts. The current AttoIndex integration is provisional: confirm compatible manifest profiles and exact site-key mappings across both schemas. The coverage collector exposes versioned read views `cov_index_maps_v1`, `cov_index_sites_v1` and `cov_eligible_hits`.

## Release acceptance

| Gate | Required evidence |
| --- | --- |
| Inventory completeness | Independent checked-CFG/ownership audit, all applicable semantic outcomes enumerated |
| Lowering preservation | Exact inventory/map agreement and actual retained probe inspection |
| Semantic correctness | Critical error/cleanup/ownership/resource/actor assertions, including exactly-once cleanup |
| Negative paths | Deterministic fault injection, cancellation, failure precedence and resource exhaustion |
| Reachability | 100% applicable reachable obligations; checked certificates for unreachable exemptions |
| Artifact independence | Coverage-disabled guest has no coverage linkage; enabled/disabled guest behavior equivalent |
| Cross-backend parity | Independently emitted inventories and maps plus executed target-specific guest tests |
| Evidence integrity | Exact build/test identities, trusted CI provenance, atomic import and rejection of stale/lossy evidence |
| MCP and offline | Real local clients query compiler-generated data without internet |

Reported branch evidence includes bounded native LLVM and Wasm reference experiments (64 executions each at O0/O2) and five detected negative mutations. These are reference programs, not Atto backend instrumentation or general proofs. Rust exact-head execution and full Tier 1 qualification remain outstanding. A zero-step/no-runner CI job is NOT_EXECUTED; use only authorized private exact-tree carriers with verified blobs and genuine executed steps. No source or secrets may be exported without authorization.

## P0 joint AttoIndex / AttoCoverage roadmap

| Priority | Engineering task | Acceptance |
| --- | --- | --- |
| P0 | Consolidate AttoIndex #1, #2, #5, #6 | One canonical store/protocol; preserve dependency integrity, no-op semantics, bounded slices, coverage joins and evidence labels |
| P0 | Exact-head Rust and Java tests | Executed required tests with source/tree/toolchain receipts; report failures and baseline separately |
| P0 | Canonical cross-backend JSONL | Versioned compiler-native facts and independently executed differential fixtures |
| P0 | Dependency manifests and reverse invalidation | Complete transitive dependencies; incremental equals clean; stale dependents cannot be reused |
| P0 | Function-level incremental indexing | Unaffected functions/units and their rows remain untouched |
| P0 | Interface, implementation and analysis fingerprints | Distinct invalidation dimensions, including compiler/config and dependency inputs |
| P0 | SSA identities and versioned def-use | Lexical identity, shadowing, assignments, invocation context and checked dominance |
| P0 | Sound feasibility and proof certificates | Structural paths never imply feasible executions; independent proof checking, explicit unknown |
| P0 | LLVM and additional producers | Real typed-IR producers for Tier 1, not reference simulations or text scanning |
| P0 | MCP and guest equivalence | Real local client interoperability, offline operation and byte-identical ordinary guests for index on/off |

AttoIndex has its own ten mandatory acceptance criteria: incremental correctness, incremental efficiency, compiler-native intelligence, cross-backend parity, MCP interoperability, crash safety, freshness, runtime independence, evidence integrity and offline operation. Its qualification does not replace G8, nor does coverage qualify the static index. Both are release blockers. Full AOT, actor isolation, memory safety and ownership remain non-negotiable.

See the implementation branch documentation for detailed contracts and tests; this README is a roadmap and status statement, not a claim that the draft functionality is merged or released.

## Runner and qualification integration
The explicit Wasm runner consumes the exact hashed guest bytes through stdin, rejects nonzero child exits and malformed/sparse counters, decodes signed i32 globals as u32, and emits no semantic assertions automatically. The optional local AQL preview and server from this branch remain distinct from the read-only MCP query surface; they require their own security and offline tests.

## Branch-specific usage
See [foundation usage](docs/foundation-usage.md) for the original command and manifest reference. Commands supplied by later stacked PRs are not available on this foundation branch alone.

## Compiler contract stack
See [compiler instrumentation](docs/compiler-instrumentation.md) for deterministic inventory planning, independently emitted lowered maps, reference native/Wasm execution and proof models. This branch preserves the optional exact static manifest digest through the inventory/map contract, and includes the qualification branch's runner, AQL preview and local server. No compiler release certification.

### Bounded Wasm execution profile (draft)
The Node 22 runner isolates guest compilation/start/main in a worker with a 10-second deadline, a 1 MiB UTF-8 guest output budget, at most one million dense i64 counter globals in the u32 range and an 18 MiB JSON receipt ceiling. Timeout, excess output, malformed globals, unsupported imports and worker failures produce no eligible receipt. This host-only profile deliberately rejects Number-valued counter globals because integral float values are not type evidence. Guest Wasm linear memory is not bounded by JS worker heap limits; the Node executable is a trusted host tool. OS resource limits and independent test assertions remain separate qualification obligations.
