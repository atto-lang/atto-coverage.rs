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
