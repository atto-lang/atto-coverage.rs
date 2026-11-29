# AttoCoverage (initial implementation)

Compiler-native coverage and semantic execution evidence for AttoLang G8.
This is a host collector and allocation-free counter primitive, not yet
integrated into any Atto compiler. No tracing or SQLite dependency in the
counter runtime.

Build: `cargo build --workspace`. Test: `cargo test --workspace`.

## CLI

Public interface: `atto coverage`. Install this package's internal `atto-coverage`
executable alongside `atto` or on PATH, or configure `ATTO_COVERAGE_CLI`.
The main CLI dispatches directly to the extension without a shell. The bare
command will ultimately compile and execute coverage-enabled tests; until
compiler/test integration is available it fails explicitly, not as a passing run.

    atto coverage import-map .atto/index/runtime.sqlite map.json
    atto coverage import-run .atto/index/runtime.sqlite run.json
    atto coverage list-maps .atto/index/runtime.sqlite
    atto coverage summary .atto/index/runtime.sqlite MAP_ID
    atto coverage gate .atto/index/runtime.sqlite MAP_ID
    atto coverage mcp .atto/index/runtime.sqlite

Create the database parent directory first. Map import prints its SHA-256 ID
(computed from the typed v1 map serialized with serde_json, preserving site
order). Run receipts must reference that ID and contain one count per ordinal.
Run IDs are immutable: identical reimports are idempotent, conflicting ones
are rejected. Only complete, passing, loss-free runs supply qualifying hits.
The gate checks only the supplied site inventory and refuses failed/incomplete
runs in that map; it is not G8 certification.

## MCP (stdio, read-only)

Configure a local MCP client with command `atto` and args
`["coverage", "mcp", "/absolute/path/to/runtime.sqlite"]`. Protocol 2025-03-26, JSON-RPC
newline framing; initialize then notifications/initialized. Tools:
list_coverage_maps, coverage_summary, find_uncovered_sites, find_tests_covering.
No arbitrary SQL, mutations or network listener. Paginate uncovered results
using the last ordinal as after; tests using the last test ID as after.

See [architecture](docs/architecture.md) for compiler/AttoIndex contracts
and remaining release blockers.

## AttoIndex integration (v1)

Emit optional `build.static_manifest_sha256` from the same compiler invocation
as the static facts. It is the SHA-256 of compact UTF-8 JSON
`{"config":"...","units":[["unit-id","fingerprint"],...]}`, with units sorted
by ID using binary UTF-8 order. No generation, whitespace or trailing newline.
The coverage map ID includes the binding. Missing bindings remain usable for
standalone coverage but cannot be joined to static evidence. The digest binds
the declared compiler manifest, not independently verified source bytes.

The collector exposes versioned read views `cov_index_maps_v1`,
`cov_index_sites_v1` and `cov_eligible_hits`. Open runtime.sqlite read-only;
match exact map ID and manifest digest, then semantic ID. Treat missing static
nodes as unmapped, not as unreachable. Never infer chronology from hits.
Reopen old v1 databases with the writer to install these additive views.

## Strict test-inventory gate

    atto coverage qualify .atto/index/runtime.sqlite policy.json

Supply the policy independently from the coverage producer (e.g. protected CI
configuration). It must name the exact map ID, every expected test ID, and the
coverage kinds that must exist for this target. Example shape (replace the ID):

```json
{"version":1,"map_id":"<64 lowercase hex digits>","expected_tests":["success","disk-full"],"required_kinds":["region","error","cleanup"]}
```

Every declared site must be hit; missing kinds, missing/unexpected tests,
multiple receipts per test, and any failed or incomplete receipt fail the gate.
Use a fresh evidence database for each qualification attempt. This is not a
proof of compiler map completeness, test assertions or producer authenticity.
A passing policy gate still reports `g8_certified: false`.

## Semantic assertion gate (draft)

`atto coverage qualify-semantic DB POLICY_JSON` additionally requires every
declared error, cleanup, ownership, cancellation, actor and resource site
to have an independently specified contract. Add `required_assertions` to
the policy as objects with `semantic_id`, `test_id`, `contract_id`.
A test run can carry `assertions` with `ordinal`, `contract_id`, `passed`.
An assertion is eligible only if the same exact test/run/site was hit and
the complete loss-free test passed. Wrong-test and wrong-site assertions
cannot satisfy a contract. Duplicate or contradictory assertions are denied.
Legacy `qualify` remains a declared-site/test-inventory gate, not semantic
verification. The new gate verifies declared assertion evidence, not the
truth of producer claims, the adequacy of the assertion, or full G8.

## Compiler producer interface (v1)

    atto coverage plan-probes inventory.json
    atto coverage verify-map inventory.json lowered-map.json

The inventory is generated from typed pre-optimization IR. It contains
version, source_tree, compiler_sha256, config_sha256, backend, target and sites
(with the same fields as the map). It does not contain an artifact hash yet.
The plan assigns dense ordinals by semantic ID, independent of visitation order.
The independently emitted post-lowering map must exactly match this plan and
build identities and include the final artifact SHA-256. Missing, extra,
reordered or altered obligations fail, including error and cleanup edges.
The verify command checks structural agreement only; it does not inspect
machine code, authenticate producer claims, or certify G8.
See [compiler contract](docs/compiler-instrumentation.md).
