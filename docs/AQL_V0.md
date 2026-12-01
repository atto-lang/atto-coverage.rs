# Experimental AQL v0
This is a deliberately small shared grammar, not the final relational/graph AQL language. UTF-8, case-sensitive tool names, one call per query, one scalar argument per line. Syntax: `call NAME`, then `KEY = JSON_SCALAR` lines. No raw SQL, chained execution, nested calls or arbitrary paths. Only the service's explicit read-only allowlist is supported. Limit 1..100 (default 50), depth 1..8 (default 3), input 8 KiB, text 512 UTF-8 bytes. Duplicate, unknown, missing or ill-typed arguments fail closed. This is a parser/dispatch budget, not a proof of bounded database work or a network security review.

Browser/API/stdio must share this parser and the existing typed services; do not implement separate query semantics in JS. The existing query response and provenance are returned unchanged. Browser HTTP listener, session/auth, cancellation, response-size enforcement before materialization, statement deadlines, and final AQL grammar remain pending. Host only; no guest linkage or instrumentation changes.

MCP tool: `execute_aql` with `{"query":"call ...\nkey = ..." }`. Use the same CLI query string as one shell argument. Neither implementation is a release qualification.

## Service-specific parser contract

Coverage also admits the read-only `fault_localization` call (`map_id` required; `formula` and `limit` optional). The parser accepts bounded formula text; the service validates the formula as `ochiai`, `tarantula`, or `dstar`.
The shared grammar is the same, but each repository's reference table intentionally reflects its own service extensions. Text limits count UTF-8 bytes, not Unicode scalar values or UTF-16 code units. The finite JS model is a parser-table oracle, not proof of SQL execution or backend parity.
