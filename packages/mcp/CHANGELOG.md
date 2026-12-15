# Changelog

Node tools in `@relayburn/mcp`. The [CLI server](https://github.com/AgentWorkforce/burn/blob/main/packages/relayburn/CHANGELOG.md) ships separately. Versions with no user-facing changes are omitted.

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

## [3.0.0] - 2026-05-26

- `createFingerprintTool()` exposes `burn__fingerprint` for ledger change detection. Pass either `sessionId` or `project` to narrow the scope.

## [2.0.0] - 2026-05-07

- Session cost queries use the native SDK’s SQLite ledger. The default directory moves to `~/.agentworkforce/burn`. Set `RELAYBURN_HOME` to override it.

## [1.5.0] - 2026-05-02

- Removed `burn__currentBlock` and its quota forecast. `burn__sessionCost` remains available.

## [0.30.0] - 2026-04-27

- Cost and quota queries use the local archive and fall back to the JSONL ledger if the archive is unavailable.

## [0.18.0] - 2026-04-26

- Session cost queries stop double-billing Codex reasoning included in output and honor separate reasoning prices where available.

## [0.11.0] - 2026-04-25

- Start a read-only stdio server with `startStdioServer()` and generate client configuration with `buildMcpConfig()`. Agents can query session costs with `burn__sessionCost` and quota forecasts with `burn__currentBlock`.
