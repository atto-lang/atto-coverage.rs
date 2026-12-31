> **AI agent instructions (organization-wide):** Before working on code, issues, or pull requests, read and follow the [organization `AGENTS.md`](https://github.com/atto-lang/.github/blob/main/AGENTS.md).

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

## Verified status (2026-11-29, main `72dda75`)

| Check | Result |
| --- | --- |
| `cargo test --workspace --release` | **40 passed, 0 failed** (macOS arm64, stable Rust, Node 22). `tests/run.rs` executes real compiler-instrumented guests; without Node it prints `SKIP`. |
| README commands | The fixture smoke test (`import-map`, `run`, `summary`, `gate`), `aql` and `query` were executed as written. On `full.wasm`, 13/13 sites are hit and the gate passes with `g8_certified: false`. |
| Hosted CI | atto-lang Actions are billing-blocked (zero-step jobs are NOT_EXECUTED). An earlier head ran on a parentless tree mirror (memebank/atto-ci run 46285611331, no secrets): 9/9. |

**Five compilers can produce coverage maps.** All five number sites the same way, so the same source gets the same site keys.

| Compiler | How it counts | Recording runs |
| --- | --- | --- |
| atto-source.rs (#897) | Counters compiled into the Wasm guest | `atto-coverage run` and `run-source` |
| atto-source.cranelift (#1206, #1239) | Counters compiled into the native object; closed int/bool programs, and one-file nominal programs with classes, enums, options, loops and `match` | `atto-coverage run-native`; nominal programs also need `--link` for the native runtime |
| atto-source.llvm (#2682) | Counters compiled into the host IR; one source of plain functions, with loops, strings and arrays | `atto-coverage run-native` |
| atto-source.net (#1361) | Counters compiled into the CIL of `compile-structured`; one source of plain functions, with branches and loops | `atto-coverage run-native`, which publishes it with NativeAOT |
| atto-source.java (#3956) | In the evaluator only, so it says nothing about AOT output | The compiler writes the run file; use `import-run` |

In atto-source.rs, `attoc --coverage=full --coverage-map MAP.json [--index FACTS]` inserts saturating i64 counters (`__atto_cov_<n>`) into the typed IR and emits the v1 map, with `static_manifest_sha256` set when `--index` is passed in the same compile. It covers synchronous and actor programs, including strings, heap values, host output and throw/raise/trap/catch/defer/recover/finally; programs with generators, tasks or a specialized emitter are refused with `E_COVERAGE_UNSUPPORTED`. `atto-coverage run` supplies the `print_*` and actor host calls, runs one Wasm instance per actor, adds their counters up, and refuses any guest that imports another one, which today means programs using shared state containers.
- Without the flag, output is byte-identical to that compiler's main for all 1,589 `.atto` files in its repo (2026-12-31).
- 514 of the 634 files that compile also compile with coverage. The 480 that a script can run give the same return value, output and `panic_code` as plain builds.
- `tests/fixtures/*.wasm` and `*.map.json` here are its output.

**Reference tooling language.** `tools/*.py` and parts of `formal/` are Python and Node reference models. Under the organization's Rust-first tooling rule they are migration debt to port to Rust, not precedent.

## Current implementation and usage

The Rust host collector (version 0.1.0), no_std counter runtime, inventory planner, lowered-map verifier, policy qualification, explicit Wasm runner, PR evidence delta, AQL and local MCP/web interfaces are present on `main`. The package is internal (`publish = false`); it is not a qualified AttoLang release. Compiler instrumentation is supplied by the compiler (see Verified status: atto-source.rs#897), and automatic test orchestration is not supplied yet.

Build from this checkout:

```sh
cargo build --workspace --release
cargo test --workspace
cargo test --workspace --release
cargo check -p atto-coverage-runtime --release
export PATH="$PWD/target/release:$PATH"
```

Try the checked-in Wasm fixture from the repository root with Node.js installed (use a fresh evidence database):

```sh
mkdir -p .atto/index
DB=.atto/index/fixture-runtime.sqlite
MAP_ID=$(atto-coverage import-map "$DB" tests/fixtures/full.map.json)
atto-coverage run "$DB" tests/fixtures/full.map.json tests/fixtures/full.wasm --test-id fixture-full
atto-coverage summary "$DB" "$MAP_ID"
atto-coverage gate "$DB" "$MAP_ID"
```

This exercises the declared-map runner and gate; it does not certify G8 or recompile the fixture. Run only trusted guests in an appropriately isolated, resource-limited environment.

Run the standalone executable from an Atto workspace. The public spelling `atto coverage` requires a compatible main CLI dispatcher. The following commands require actual compiler-produced inventory/map files and test receipts; filenames are illustrative.

```sh
mkdir -p .atto/index
DB=.atto/index/runtime.sqlite
atto-coverage plan-probes inventory.json
atto-coverage verify-map inventory.json lowered-map.json
atto-coverage import-map "$DB" lowered-map.json
atto-coverage import-run "$DB" run.json
atto-coverage list-maps "$DB"
atto-coverage summary "$DB" MAP_ID
atto-coverage gate "$DB" MAP_ID
atto-coverage qualify "$DB" policy.json
atto-coverage qualify-semantic "$DB" policy.json
atto-coverage mcp "$DB"
```

For an explicit single-source Rust/Wasm compile-and-run pilot (requires attoc from atto-source.rs `main` and Node.js):

```sh
atto coverage run-source "$DB" src/main.atto --compiler /path/to/attoc --unit src/main.atto --test-id main
```

The extension snapshots the source bytes, requests the full-mode candidate map in a fresh temporary directory, checks source/compiler/target/unit identities, and uses the existing exact-artifact bounded runner. Compilation and identity failures produce no run. A recorded failed or incomplete guest returns nonzero. This is not automatic project discovery, a package build, independent lowered-inventory verification, compiler attestation, semantic assertions, or G8 certification. The compiler and local execution environment must be trusted; no arbitrary compiler flags are forwarded.

To qualify this pilot against a real candidate compiler rather than a prebuilt fixture, explicitly execute the opt-in integration test:

```sh
ATTO_COVERAGE_TEST_COMPILER=/absolute/path/to/attoc cargo test --test run source_pilot_compiles_and_executes_real_guest -- --ignored
```

A default test run that ignores this test does not qualify the source workflow. The reference SMT obligations in `formal/coverage_source_pilot.smt2` cover the full-width arithmetic and abstract admission logic, not refinement of Rust or emitted Wasm.

For a supported prebuilt Wasm guest (requires Node.js):

```sh
atto-coverage run "$DB" lowered-map.json guest.wasm --test-id TEST_ID
```

Use `--node PATH` or `ATTO_COVERAGE_NODE` to select Node. The runner checks the artifact digest, verifies the exported counter count, rejects unsupported imports, and records guest traps/panic and saturated counters as nonqualifying evidence. The runner sends the exact hashed bytes to Node and rejects unsuccessful runner processes and invalid counter arrays. It does not generate semantic assertions automatically. The bounded execution profile from [#12](https://github.com/atto-lang/atto-coverage.rs/pull/12) is on main: worker deadline, output budget and counter ABI (see the last section). Do not import and execute duplicate receipts for the same expected test in one qualification session. Bare `atto-coverage` fails explicitly until automatic instrumented build/test integration exists.

For a native guest from atto-source.llvm (IR) or atto-source.cranelift (object):

```sh
atto-coverage run-native "$DB" map.json guest.ll --test-id TEST_ID [--cc clang] [--link RUNTIME.o]...
```

A nominal object from atto-source.cranelift (`emit-coverage-nominal-object-v1`) calls the native runtime of atto-source.llvm. Compile its three C files once and link them:

```sh
SRC=atto-source.llvm/src/main/cpp
for f in NativeRecordRegion NativeIntArrayRegion NativeStringRegion; do cc -O2 -I "$SRC" -c "$SRC/oreslang/runtime/$f.c" -o "$f.o"; done
atto-coverage run-native "$DB" map.json guest.o --test-id TEST_ID \
  --link NativeRecordRegion.o --link NativeIntArrayRegion.o --link NativeStringRegion.o
```

For a guest from atto-source.net (`oresnet compile-coverage-v1`), name the coverage host in a checkout of that repository:

```sh
atto-coverage run-native "$DB" map.json OresGenerated.dll --test-id TEST_ID --net-host atto-source.net/host/Atto.CoverageNativeHost
```

This runs `dotnet publish` with NativeAOT, so it needs the .NET 10 SDK and a C toolchain, and may take up to 10 minutes. Build files stay in the private temporary directory. If the publish stops with `NU1903`, the installed SDK uses a NativeAOT compiler package with a known vulnerability: update the SDK.

The runner checks the artifact digest, links the artifact with a small C host, runs it once in a private temporary directory for at most 60 seconds, and reads the counters back after the guest exits or dies on a fatal signal. A trap, or a nonzero Cranelift or .NET status, is recorded as a failed run with the hits before it; an exit code alone is not a failure, because native `main` returns its result that way. A guest that is killed, calls `_exit`, or exceeds its time or output budget records nothing. `--cc` (or `ATTO_COVERAGE_CC`) must name a clang at least as new as the LLVM that wrote the IR. Guests are not sandboxed: run only trusted ones.

### Guest counter runtime

The separate `atto-coverage-runtime` crate uses `no_std` and fixed-size `Bank<N>` storage, compile-time probe indices and caller-owned export buffers. It requires 32-bit atomics; writers must quiesce before export. Saturation is a conservative loss sentinel, and relaxed atomics do not establish event ordering. Allocation-free counter storage is not by itself a proof of bounded progress, compiler instrumentation correctness or disabled/enabled artifact equivalence.

### Evidence model and gates

A v1 map binds ordered semantic sites to declared source tree, compiler/configuration/artifact SHA-256 digests, backend and target, and optionally the AttoIndex static manifest digest. A site's line and column are 1-based, or both 0 when the compiler has no source position (atto-source.java); reports then show `null`. A database created before this was allowed rejects such maps: use a fresh one. Map import returns the SHA-256 of the typed map serialization, preserving site order. Run receipts include immutable run ID, test ID, exact map ID, completion/pass status, loss count, dense counters and optional assertions. Identical reimports are idempotent; conflicting IDs, wrong counter counts and contradictory complete/lossy evidence are rejected. Only complete, passing, loss-free runs supply eligible hits.

| Command | What it checks |
| --- | --- |
| `verify-map` | Independently supplied inventory matches the declared lowered map and dense probe plan |
| `gate` | Nonempty declared map is fully hit, with runs present and no failed/incomplete runs |
| `qualify` | Exact expected test inventory, required obligation kinds and declared-site coverage |
| `qualify-semantic` | Policy gate plus required critical-site assertion contracts tied to exact test and semantic ID |

A policy v1 supplies `version`, `map_id`, `expected_tests`, `required_kinds` and optional `required_assertions` entries containing `semantic_id`, `test_id` and `contract_id`. Missing, unexpected, duplicate or failing test receipts fail qualification; use a fresh evidence database for retries. Critical error, cleanup, ownership, cancellation, actor and resource sites require explicit assertions for semantic qualification. All of these are structural evidence checks, not proof of actual behavior. The reports explicitly retain `g8_certified: false`.

### PR coverage evidence

```sh
atto-coverage pr delta "$DB" BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE BASE_MANIFEST HEAD_MANIFEST
```

The read-only comparison checks supplied exact map/tree/manifest identities and reports changed-site observations. It does not authenticate GitHub refs, execute tests, establish test-inventory equivalence, or authorize merges.

### Local MCP

Configure a local MCP client against an existing database:

```json
{"mcpServers":{"atto-coverage":{"command":"atto-coverage","args":["mcp","/absolute/path/to/runtime.sqlite"]}}}
```

The server supports newline-delimited JSON-RPC over stdio (initialize, then notifications/initialized) and read-only typed tools: `list_coverage_maps`, `coverage_summary`, `find_uncovered_sites`, `find_tests_covering`, `execute_aql` and `atto_query`. Paginate by map ID, ordinal or test ID. MCP does not accept arbitrary SQL or mutate the database.

### AQL and local web console (preview)

```sh
atto-coverage aql "$DB" 'call list_coverage_maps'
atto-coverage query "$DB" 'FROM coverage.maps LIMIT 30'
export ATTO_WEB_TOKEN="$(openssl rand -hex 32)"
atto-coverage serve --db "$DB" --port 7401
```

Open http://127.0.0.1:7401/ and supply the token. The web preview is loopback-only, with bounded typed queries and Host/Origin/bearer-token checks. It is separate from stdio MCP and is not an HTTP MCP endpoint. Keep the token private; do not expose the preview remotely. Typed AQL v0 uses a `call NAME` line followed by optional `KEY = JSON_SCALAR` lines; the web/preview grammar uses `FROM` queries instead. Real SQLite transport parity ([#11](https://github.com/atto-lang/atto-coverage.rs/pull/11)) and the cooperative query budget ([#10](https://github.com/atto-lang/atto-coverage.rs/pull/10)) are on main.

### AttoIndex integration

The optional static manifest digest is SHA-256 over compact UTF-8 JSON of the declared configuration and unit ID/fingerprint pairs sorted in binary UTF-8 order. It must be emitted by the same compiler invocation as static facts. AttoIndex exposes typed map and gap queries for compatible facts-v1 manifests; incompatible or missing manifest bindings cannot be treated as valid joins. Independently verify compiler emission and semantic key mappings. The coverage collector exposes versioned read views `cov_index_maps_v1`, `cov_index_sites_v1` and `cov_eligible_hits`.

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

The compiler contract documents bounded native LLVM and Wasm reference experiments (64 executions each at O0/O2) and five detected negative mutations. These are historical reference-program results, not fresh exact-head CI, real Atto backend instrumentation or general proofs. Source tests cover policy failures, receipt integrity and the web trust boundary; their presence does not establish current execution. Full Tier 1 qualification remains outstanding. A queued or zero-step/no-runner CI job is NOT_EXECUTED; a skipped Node-dependent test is not an execution receipt. Consult [Actions](https://github.com/atto-lang/atto-coverage.rs/actions) for exact-revision results; use only authorized private exact-tree carriers with verified blobs and genuine executed steps. No source or secrets may be exported without authorization.

## P0 joint AttoIndex / AttoCoverage roadmap

| Priority | Engineering task | Acceptance |
| --- | --- | --- |
| P0 | Qualify the canonical AttoIndex store | Preserve dependency integrity, no-op semantics, bounded slices, coverage joins and evidence labels |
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

## Further documentation

- [Foundation usage](docs/foundation-usage.md): v1 map/run and collector contracts (historical initial interface).
- [Compiler instrumentation](docs/compiler-instrumentation.md): pre-optimization obligations, independently derived lowered maps, reference experiments and proof models.
- [Architecture](docs/architecture.md): host/guest separation and static/runtime evidence joins.
- [Backend parity](docs/backend-parity.md): target-specific AOT and coverage requirements, with producer pilot status.
- [AQL v0](docs/AQL_V0.md): typed-call grammar.
- [PR snapshot v1](docs/PR_SNAPSHOT_V1.md): local reference identity and candidate evidence boundaries.
- [PR binding v1](docs/PR_BINDING_V1.md): binding static and runtime evidence to an exact Git candidate.
- [AttoIndex](https://github.com/atto-lang/atto-index.rs): static facts, semantic queries and PR snapshots.

The current README describes the source on main, not verified release binaries. Older foundation/branch-specific documents may describe a narrower historical interface. MC/DC, independently checked unreachable certificates, deterministic fault injection across real backends, full typed-IR instrumentation, artifact equivalence and authenticated exact-head Tier 1 evidence remain release work. A hit is never proof of correctness; the G8 release gate remains mandatory and uncertified.

Typed AQL operations install a temporary SQLite progress hook (2,000 callbacks at 1,000 VM instructions, or a two-second elapsed-time check) and clear it on success/error/unwind. Read-only database busy timeout is 250 ms. These are cooperative SQLite limits, not a hard process-wide deadline or memory ceiling; direct non-AQL MCP tools, graph materialization and OS scheduling remain outside this guarantee.

### Bounded Wasm execution profile
The Node 22 runner isolates guest compilation/start/main in a worker with a 10-second deadline, a 1 MiB UTF-8 guest output budget, at most one million dense i64 counter globals in the u32 range and an 18 MiB JSON receipt ceiling. Timeout, excess output, malformed globals, unsupported imports and worker failures produce no eligible receipt. This host-only profile deliberately rejects Number-valued counter globals because integral float values are not type evidence. Guest Wasm linear memory is not bounded by JS worker heap limits; the Node executable is a trusted host tool. OS resource limits and independent test assertions remain separate qualification obligations.

### Host subprocess watchdog
The Rust host applies a separate 15-second deadline to the trusted Node child, concurrently transfers the exact artifact and drains bounded stdout/stderr (18 MiB plus newline / 64 KiB), and terminates the direct child on error. This is not an OS process-tree or Wasm linear-memory sandbox. The finite admission model is separate from executable Rust qualification.

## CLI crate layout

The canonical source is `cli/src/main.rs`; `cli/src/bin/atto-coverage-pr.rs` preserves the preview alias. The root targets still build both binaries and run existing integration tests. The standalone CLI workspace depends on the root library; local web and AQL modules retain their existing source locations and assets, and the independent web workspace, instrumentation runtime, and runner are unchanged. Build with `cargo build --manifest-path cli/Cargo.toml`. Both workspace build paths require qualification. The root project did not have a resolved lockfile at the baseline, so this layout change does not claim reproducible release resolution. The MCP manifest is draft metadata only; `mcp` still requires an explicit database path.

### Rust/Wasm function inventory compatibility (experimental)

`atto coverage function-inventory GUEST.wasm` inspects the exact artifact's
`atto.coverage.functions.v1` section and emits its hash plus dense
`wasm-function/N` identities. A function-only v1 map must use those exact
ordered IDs, symbols and kind=function; source locations must be supplied
from independent compiler facts, not invented. No static manifest binding is
accepted for this pilot. The collector checks the artifact hash and inventory
before starting Node, then admits only dense, zero-initialized, typed
read-only () -> i32 getter exports (unsigned conversion on export).
Legacy i64 global fixtures remain supported separately; their map binding
is count+artifact hash only. This is compatibility with a trusted compiler
artifact, not a proof of getter purity, source-to-artifact provenance,
complete obligations, native AOT execution or G8. Never interpret the
function-only declared-site gate as full coverage.

## CLI contract

Public command: `atto coverage`, executable `atto-coverage`; v1 records managed or local extension dispatch. The launcher documents `ATTO_COVERAGE_CLI`, `atto coverage list-maps runtime.sqlite` and `atto coverage mcp runtime.sqlite`. Those are host-side operations; compiler/runtime instrumentation and end-to-end coverage qualification remain distinct. Preserve structured output and do not treat missing backend evidence as a pass.

### Specification and qualification

Candidate v1 sources: [commands](https://github.com/atto-lang/atto-cli-spec.md/blob/35de2dfed406db2ad4b74a78ce99ae7b6ff81362/spec/commands-v1.md), [dispatch](https://github.com/atto-lang/atto-cli-spec.md/blob/35de2dfed406db2ad4b74a78ce99ae7b6ff81362/spec/dispatch-v1.md), [manifest/distribution](https://github.com/atto-lang/atto-cli-spec.md/blob/35de2dfed406db2ad4b74a78ce99ae7b6ff81362/spec/cli-manifest-v1.md), [Rust repository layout](https://github.com/atto-lang/atto-cli-spec.md/blob/35de2dfed406db2ad4b74a78ce99ae7b6ff81362/spec/repository-layout-v1.md), [conformance](https://github.com/atto-lang/atto-cli-spec.md/blob/35de2dfed406db2ad4b74a78ce99ae7b6ff81362/spec/conformance-v1.md). These are contract requirements, not release evidence. The component owns its parser; generic dispatch preserves native arguments and structured stdout. Managed installation requires a reviewed exact-version catalog, verified artifacts and qualified direct/launcher operation tests; layout/help alone is not qualification. Record unsupported and not-executed cases explicitly.


<!-- atto-cli-bootstrap:begin -->

## AttoLang CLI component

AttoLang compiler-native coverage analysis CLI.

### Responsibilities

Collect, inspect and qualify execution and semantic coverage.

### Command-line interface

Target launcher interface:

```bash
atto coverage --help
```

Command availability depends on implementation,
launcher registration and release qualification.

### Architecture requirements

- All user-facing executables must be written in Rust.
- Use flags-2-env for command-line argument parsing.
- Maintain a versioned .cli-flags.toml.
- Use atto-cli-core.rs for shared CLI infrastructure.
- Support independent installation and versioning.
- Support delegation from the canonical atto launcher.
- Preserve argument ordering, boundaries and exit codes.
- Do not require Python for CLI execution.
- Preserve explicit error handling.
- Reject unsupported operations instead of silently succeeding.

### Installation and distribution

Qualified components should support:

- Atto managed component catalogs.
- Versioned HTTPS release archives.
- Homebrew, where an approved package exists.
- Local Rust source builds.

Installation instructions must distinguish available
release channels from planned distribution methods.

### Testing and conformance

Maintain appropriate:

- Rust unit tests.
- Integration tests.
- CLI argument parsing tests.
- Positive and negative acceptance tests.
- Property-based tests.
- Direct executable conformance tests.
- Launcher-mediated conformance tests.
- Cross-backend equivalence tests.
- Formal models and verification where applicable.

Tests must distinguish:

- PASSED
- FAILED
- UNSUPPORTED
- NOT_EXECUTED
- INCONCLUSIVE

A source-only check, skipped test or zero-step CI
workflow does not establish executable conformance.

### Repository metadata

| Property | Desired value |
| --- | --- |
| Repository | atto-lang/atto-coverage.rs |
| Language | Rust |
| Category | code-coverage |
| Homepage | https://atto-lang.github.io |
| Topics | atto-lang, rust, cli, developer-tools, code-coverage |

### Related repositories

- [AttoLang](https://github.com/atto-lang)
- [atto-cli](https://github.com/atto-lang/atto-cli)
- [atto-cli-core.rs](https://github.com/atto-lang/atto-cli-core.rs)
- [atto-spec](https://github.com/atto-lang/atto-spec)
- [atto-cli-spec.md](https://github.com/atto-lang/atto-cli-spec.md)
- [atto-cli-conformance](https://github.com/atto-lang/atto-cli-conformance)
- [atto-platform-conformance](https://github.com/atto-lang/atto-platform-conformance)
- [atto-tooling-conformance](https://github.com/atto-lang/atto-tooling-conformance)
- [atto-formal-verification](https://github.com/atto-lang/atto-formal-verification)
- [flags-2-env](https://github.com/flags-2-env/flags-2-env)

### Implementation status

Consult the repository implementation, exact-commit
test evidence and qualified release catalog.

This documentation does not independently establish
feature availability or backend parity.

<!-- atto-cli-bootstrap:end -->
