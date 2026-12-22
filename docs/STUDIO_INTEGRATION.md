# Atto Studio integration

Coverage is a native tool, not a Wasm extension, so it integrates with
[Atto Studio](https://github.com/atto-studio) through the versioned
protocol (`atto-studio-protocol`, v1.0) and MCP — not through
`atto-studio-extensions` manifests, which require a Wasm entry.

## Descriptor

`atto coverage studio` prints a bounded JSON descriptor:

```json
{"id":"atto.coverage","version":"0.1.0","protocol_version":"1.0","kind":"native_tool",
 "capabilities":["coverage_gate","fault_localization","mcp","web_ui"],
 "commands":[{"id":"coverage.serve","title":"Serve coverage web UI"},
             {"id":"coverage.mcp","title":"Coverage MCP server"}],
 "permissions":[{"kind":"fs_read","path_glob":"**/*.json"},{"kind":"ui_notify"}],
 "limits":{"max_input_bytes":134217728,"max_query_rows":10000}}
```

Permissions are requests, never grants — the host applies its own policy.

## Surfaces

- `atto coverage serve [--db PATH] [--port PORT]` — loopback web UI
  (`src/local_web.rs`, `web/`), bearer-token API, bounded query budget.
- `atto coverage mcp DB` — stdio JSON-RPC MCP server for Atto Studio hosts
  (via `atto-studio-mcp`): negotiates `2025-06-18` / `2024-11-05`,
  1 MiB line bound, initialize → `notifications/initialized` state machine.
  `tools/list` output is conformance-tested against the `atto-studio-mcp`
  bounds (names, descriptions, schema size/depth/node counts).
- `atto coverage studio` — descriptor above.

## Hardening notes

- Inputs are capped (128 MiB) before parsing; subprocesses run with
  timeouts and bounded output (`src/exec.rs`); the web server binds
  `127.0.0.1` only and checks the `Host` header.
- The automatic instrumented build/test workflow is still unimplemented
  (see `--help`); do not claim it.
