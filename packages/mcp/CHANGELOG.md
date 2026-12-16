# Changelog

Node tools in `@relayburn/mcp`. The [CLI server](https://github.com/AgentWorkforce/burn/blob/main/packages/relayburn/CHANGELOG.md) ships separately. Every published `@relayburn/mcp` release is listed below, including synchronized lockstep releases.

## [Unreleased]

- `burn__sessionCost` and `burn__fingerprint` reject invalid filters before falling back to the default session or the entire ledger.
- `burn__summary` reports unpriced turns, missing model prices and counts by stop reason. Token totals count reasoning included in output once.
- `burn__hotspots` accepts `groupBy: "project"`. Use `per: "turn"` in `burn__compare` to count Codex tasks. The default counts model requests.

## [5.0.0-next.0] - 2026-12-06

- Register five more read-only tools with `createSummaryTool()`, `createHotspotsTool()`, `createOverheadTool()`, `createOverheadTrimTool()` and `createCompareTool()`. Each response includes `ledgerFreshness`.
- Session costs include Claude Code subagents. Codex subagent threads remain separate sessions.

## [4.1.0] - 2026-09-20

- `burn__sessionCost` and `burn__fingerprint` responses include `ledgerFreshness` with the last write time, threshold and stale flag.
- Session costs recognize Claude 5, GPT-5.6 and long-context rates.

## [4.0.0] - 2026-06-23

- Synchronized lockstep release; no MCP API changes.

## [3.4.1] - 2026-06-21

- Synchronized lockstep release; no MCP API changes.

## [3.4.0] - 2026-06-20

- Synchronized lockstep release; no MCP API changes.

## [3.3.0] - 2026-06-17

- Inherits faster date-filtered ledger queries from `@relayburn/sdk`.

## [3.2.2] - 2026-06-10

- Synchronized lockstep release; no MCP API changes.

## [3.2.1] - 2026-06-09

- Session cost reports recognize Claude Fable 5 via `@relayburn/sdk`.

## [3.2.0] - 2026-06-03

- Synchronized lockstep release; no MCP API changes.

## [3.1.2] - 2026-06-03

- Synchronized lockstep release; no MCP API changes.

## [3.1.1] - 2026-05-31

- Session cost reports recognize Claude Opus 4.8 via `@relayburn/sdk`.

## [3.1.0] - 2026-05-29

- Synchronized lockstep release; no MCP API changes.

## [3.0.0] - 2026-05-26

- `createFingerprintTool()` exposes `burn__fingerprint` for ledger change detection. Pass either `sessionId` or `project` to narrow the scope.

## [2.10.2] - 2026-05-25

- Synchronized lockstep release; no MCP API changes.

## [2.10.1] - 2026-05-24

- Synchronized lockstep release; no MCP API changes.

## [2.10.0] - 2026-05-24

- Synchronized lockstep release; no MCP API changes.

## [2.9.0] - 2026-05-21

- Synchronized lockstep release; no MCP API changes.

## [2.8.7] - 2026-05-21

- Synchronized lockstep release; no MCP API changes.

## [2.8.6] - 2026-05-12

- Synchronized lockstep release; no MCP API changes.

## [2.8.5] - 2026-05-12

- Synchronized lockstep release; no MCP API changes.

## [2.8.4] - 2026-05-12

- Synchronized lockstep release; no MCP API changes.

## [2.8.3] - 2026-05-11

- Synchronized lockstep release; no MCP API changes.

## [2.8.2] - 2026-05-11

- Synchronized lockstep release; no MCP API changes.

## [2.8.1] - 2026-05-11

- Inherits faster SQL-filtered ledger queries from `@relayburn/sdk`.

## [2.8.0] - 2026-05-10

- Synchronized lockstep release; no MCP API changes.

## [2.7.6] - 2026-05-10

- Synchronized lockstep release; no MCP API changes.

## [2.7.5] - 2026-05-10

- Synchronized lockstep release; no MCP API changes.

## [2.7.4] - 2026-05-10

- Synchronized lockstep release; no MCP API changes.

## [2.7.3] - 2026-05-09

- Synchronized lockstep release; no MCP API changes.

## [2.7.2] - 2026-05-09

- Synchronized lockstep release; no MCP API changes.

## [2.7.1] - 2026-05-09

- Synchronized lockstep release; no MCP API changes.

## [2.7.0] - 2026-05-09

- Synchronized lockstep release; no MCP API changes.

## [2.6.1] - 2026-05-09

- Session cost reports price `codex-auto-review` at the GPT-5.2 Codex rate via `@relayburn/sdk`.

## [2.6.0] - 2026-05-08

- Synchronized lockstep release; no MCP API changes.

## [2.5.2] - 2026-05-08

- Synchronized lockstep release; no MCP API changes.

## [2.5.1] - 2026-05-08

- Session cost reports recognize GPT-5.5 via `@relayburn/sdk`.

## [2.5.0] - 2026-05-08

- Synchronized lockstep release; no MCP API changes.

## [2.4.0] - 2026-05-08

- Synchronized lockstep release; no MCP API changes.

## [2.3.0] - 2026-05-08

- Synchronized lockstep release; no MCP API changes.

## [2.2.0] - 2026-05-07

- Synchronized lockstep release; no MCP API changes.

## [2.1.0] - 2026-05-07

- Synchronized lockstep release; no MCP API changes.

## [2.0.0] - 2026-05-07

- Session cost queries use the native SDK’s SQLite ledger. The default directory moves to `~/.agentworkforce/burn`. Set `RELAYBURN_HOME` to override it.

## [1.10.0] - 2026-05-03

- Synchronized lockstep release; no MCP API changes.

## [1.9.0] - 2026-05-03

- Switched `@relayburn/mcp` tool handlers to read through `@relayburn/sdk`.

## [1.8.0] - 2026-05-02

- Synchronized lockstep release; no MCP API changes.

## [1.7.0] - 2026-05-02

- Synchronized lockstep release; no MCP API changes.

## [1.6.2] - 2026-05-02

- Synchronized release across all packages after integrating `@relayburn/sdk` into the monorepo release pipeline.

## [1.6.0] - 2026-05-02

- Partial npm release synchronized with `@relayburn/cli`, `@relayburn/reader`, `@relayburn/ledger` and `@relayburn/analyze`.

## [1.5.0] - 2026-05-02

- Removed `burn__currentBlock` and its quota forecast. `burn__sessionCost` remains available.

## [1.4.0] - 2026-05-01

- Synchronized lockstep release; no MCP API changes.

## [1.3.1] - 2026-04-30

- Synchronized lockstep release; no MCP API changes.

## [1.3.0] - 2026-04-30

- Synchronized lockstep release; no MCP API changes.

## [1.2.2] - 2026-04-30

- Synchronized lockstep release; no MCP API changes.

## [1.2.1] - 2026-04-30

- Synchronized lockstep release; no MCP API changes.

## [1.2.0] - 2026-04-30

- Synchronized lockstep release; no MCP API changes.

## [1.1.0] - 2026-04-29

- Synchronized lockstep release; no MCP API changes.

## [1.0.0] - 2026-04-29

- Synchronized lockstep release; no MCP API changes.

## [0.45.0] - 2026-04-29

- Synchronized lockstep release; no MCP API changes.

## [0.44.0] - 2026-04-29

- Synchronized lockstep release; no MCP API changes.

## [0.43.0] - 2026-04-29

- Synchronized lockstep release; no MCP API changes.

## [0.42.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.41.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.40.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.39.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.38.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.37.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.36.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.35.0] - 2026-04-28

- Synchronized lockstep release; no MCP API changes.

## [0.34.0] - 2026-04-27

- Synchronized lockstep release; no MCP API changes.

## [0.33.0] - 2026-04-27

- Synchronized lockstep release; no MCP API changes.

## [0.31.0] - 2026-04-27

- Synchronized lockstep release; no MCP API changes.

## [0.30.0] - 2026-04-27

- Cost and quota queries use the local archive and fall back to the JSONL ledger if the archive is unavailable.

## [0.29.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.28.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.27.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.26.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.25.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.24.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.23.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.22.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.21.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.20.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.19.0] - 2026-04-26

- Synchronized lockstep release; no MCP API changes.

## [0.18.0] - 2026-04-26

- Session cost queries stop double-billing Codex reasoning included in output and honor separate reasoning prices where available.

## [0.17.0] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.16.0] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.15.1] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.15.0] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.14.2] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.14.1] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.14.0] - 2026-04-25

- Synchronized lockstep release; no MCP API changes.

## [0.13.1] - 2026-04-25

- Fixed percentage normalization in quota forecasts and inherited Synthetic provider reattribution from `@relayburn/analyze`.

## [0.11.0] - 2026-04-25

- Start a read-only stdio server with `startStdioServer()` and generate client configuration with `buildMcpConfig()`. Agents can query session costs with `burn__sessionCost` and quota forecasts with `burn__currentBlock`.
