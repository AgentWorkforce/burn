# @relayburn/sdk

## [Unreleased]

- Native tests now check exported integers above the JavaScript safe range, error codes, and fixture results for session and context queries.
- Upgraded `ai-hist` to `0.65` for OpenCode 2 SQLite (`session_v2`), Cursor chat/editor/subagent coverage, and compressed `.jsonl.zst` Codex rollouts.

- Added runnable examples for reporting costs by model and measuring one transcript without a ledger.
- `summary()` now reports `unpricedTurns`, names any `unpricedModels` and includes all nine stop-reason counts.
- CommonJS users can call `priceUsage()` and `writeStamp()` through the same SDK implementation as ES module users.
- `compare()` rejects fractional, negative and out-of-range `minSample` values before conversion to an unsigned 32-bit integer.
- `sessionCost()` returns `sessionId: null` when no session was supplied.
- Summary reports honor `mode.byProvider` and `mode.sessionId` with the documented camelCase spelling.
- Cursor and Grok CLI are supported harnesses for ingestion, stamps and analysis. Context-only Grok data remains unpriced.
- `summaryReport` and `summaryTimeseries` support project and harness grouping. Grouped reports include request counts, turn records and cost per request. `compare` accepts a counting unit and `hotspots` can group by project.
- Summary and session token totals count reasoning inside output once. Router prefixes resolve qualified and bare model prices. Search snippets escape source ampersands and angle brackets before marking matches.
- **Breaking:** `ingest()` syncs the relayhistory store and appends what changed; it takes `{ ledgerHome, storeDbPath, home }` (store database and provider home) and drops the ignored `sessionId` / `harness` fields.
- `ingest()` bills Claude Code subagent turns with the session that spawned them and reads OpenCode's SQLite store.
- `priceUsage({ requests, pricingPath? })` prices already-counted usage with burn's tariffs and returns `burn.usage-prices.v1` (typed `UsagePrices`); an unknown cost is `costUsdMicros: null`, `source` is required (nullable) and a misspelled counter is rejected.
- `analyzeSession({ harness, sessionId | path })` returns the ledger-less `burn.session-analysis.v1` diagnosis of one session, typed as `SessionAnalysis`.
- `SessionAnalysis.reasoning` breaks a session's turns, tokens, reasoning tokens and cost down per recorded reasoning effort, with the turns where effort changed.
- `measureSession()` reads sessions through relayhistory; an OpenCode input outside its `storage/session/<scope>/` tree is rejected with the expected layout.
- `analyzeSession()` and `measureSession()` bill Claude Code subagent turns with the session that spawned them; `SubagentTreeNode` adds `selfTokens` / `cumulativeTokens`, and its costs are `null` when unpriced.
- `analyzeSession()` and `measureSession()` return every counter their types declare `number | bigint` as `BigInt` when it crosses 2^53: subagent tree turns and tokens, flow `subagents`, stop-reason counts, and `unpricedTurns`.
- `analyzeSession({ harness: 'codex', sessionId })` finds a Codex subagent thread in a store that has not synced it yet.
- `overhead()` and `overheadTrim()` discover active instruction chains with configurable harness homes, label files by scope, and carry scope into trim recommendations.
- `summary()` now returns context tokens per normalized generated-output token (including reasoning) plus p50/p95/max context sizes for the ten highest-ratio sessions. Context is input + cache-read + cache-creation tokens.
- `hotspots()` accepts `contextOutputRatioThreshold` and `contextOutputMinTokens` for the new cost-independent finding (defaults: 382:1 inclusive and 1M context tokens).
- `contextDelta()` accepts `project` and ISO-timestamp or relative `since` values; invalid `since` values reject with an error.
- Added `summaryReport()`, `summaryTimeseries()`, and `capabilities()` APIs for the SDK-owned versioned summary report contract.

## [4.1.0] - 2026-09-20

- `measureSession({ harness, inputPath })` returns `burn.session-metrics.v1` for one exact session without discovery or a ledger; OpenCode accepts its selected metadata file within the complete per-session storage tree and incomplete inputs fail closed.
- `turnSpanTree()`, `sessionSpanTrees()`, `flowGraph()`, and `contextDelta()` expose the matching Rust SDK verbs; token counters in their JSON output promote through BigInt.
- `ledgerFreshness()` exposes the ledger's last-write timestamp, configured threshold, and stale flag for Node and MCP presenters.
- Local napi builds load ahead of installed platform packages, so development and conformance tests use the current checkout's native binding.
- Cost calculations recognize Claude 5 and GPT-5.6 models, prefer first-party tariffs, and apply long-context price tiers.
- `hotspots()` findings identify unknown pricing and rank unpriced sessions by token volume instead of $0.00.

## [4.0.0] - 2026-06-23

- `compare()` cost figures now use canonical decimal rounding (`toFixed` semantics) instead of float-multiply rounding, so cells/totals can shift by one in the last reported digit at exact ties.
- Fidelity summaries (`byClass` / `byGranularity` / `missingCoverage`) now have a stable key order instead of a randomized per-call order, so results are reproducible.

## [3.2.2] - 2026-06-10

### Changed

- Sdk/summary: surface unpriced turns instead of silently reporting them as $0 (#474)

## [3.2.0] - 2026-06-03

### Fixed

- `hotspots({ groupBy: "findings" })` now returns the exported findings result instead of rejecting the option.

## [3.1.2] - 2026-06-03

### Changed

- `ingest()` returns immediately with `{ ingested: 0 }` when nothing upstream has changed, avoiding the ~0.7s cursor load + per-file scan.

## [3.0.0] - 2026-05-26

### Added

- `fingerprint({ session?, project?, ledgerHome? })` returns a
  `{count}:{maxMtimeUnix}:{totalBytes}` polling primitive over `turns`.
  Sub-millisecond per session-scope call; suitable for "did anything
  change" gates without re-querying or re-ingesting. (#440)

## [2.10.0] - 2026-05-24

### Added

- `hotspots()` attribution result carries a new `mcpServers` field —
  per-server rollup of `mcp__<server>__<tool>` tool calls with summed
  cost/tokens/ride-turns and top representative tool basenames. (#424)

## [2.9.0] - 2026-05-21

### Added

- `writeStamp({ sessionId | messageId, enrichment, ts?, ledgerHome? })` writes
  a stamp by exact selector — companion to `writePendingStamp` for launchers
  that preallocate the session id (Claude `--session-id`).

## [2.5.0] - 2026-05-08

### Added

- `hotspots()` options now accept `workflow` (folded `workflowId` enrichment
  filter) and `provider` (case-insensitive provider allow-list) — same shape
  the `compare()` options expose.

## [2.4.0] - 2026-05-08

### Breaking Changes

- Removed the `onLog` option from `summary`, `sessionCost`, `overhead`, `overheadTrim`, `hotspots`, and `compare` option types. The 2.x stack is SQLite-native and has no archive-fallback path to surface, so the callback was already a no-op at the napi boundary. (#374)

### Added

- Exported `writePendingStamp()` so Node launchers can write generic
  enrichment tags before spawning Claude, Codex, or OpenCode directly.
- `summary()` options now accept `tags` and `groupByTag` for generic
  enrichment filtering and cost/token grouping.
- Exported `computeCompareExcluded()` from the Node facade for callers that
  need the same fidelity-exclusion breakdown used by `compare()`.

### Changed

- Replaced the TypeScript 1.x deep-conformance test with native 2.x smoke
  coverage against the committed fixture ledger.

### Fixed

- `search()` now accepts a numeric `limit` in the Node facade and normalizes it
  before calling the napi-rs binding.

## [2.1.0] - 2026-05-07

### Added

- `summary()` result now includes `replacementSavings` — a rollup of per-tool collapsed-call counts and tokens-saved estimates derived from `_meta`-annotated tool results. Omitted (field absent) when no replacement-tool calls exist in the queried window.

## [2.0.0] - 2026-05-07

- Initial scaffolding: umbrella package layout (`@relayburn/sdk`) +
  per-platform packages (`@relayburn/sdk-{darwin-arm64,darwin-x64,linux-arm64-gnu,linux-x64-gnu}`)
  resolved via `optionalDependencies`, TS facade re-exporting the napi-rs
  binding, conformance scaffold against the TS 1.x SDK, esbuild bundle
  smoke test. (#247 part b)
- Shape conformance with TS `@relayburn/sdk@1.x`: `Ledger.open()` returns
  a `Promise<Ledger>` instance, `sessionCost()` emits `totalUSD`
  (screaming USD), every read verb is `async` (`Promise<T>`),
  `IngestOptions` is `{ sessionId, harness, ledgerHome }`, `top` and
  `minSample` accept plain `number`, and `onLog` callbacks are accepted
  on every read verb's options (silently dropped at the napi boundary
  until the SDK wires fallback logging). Adds `search`, `exportLedger`,
  `exportStamps`, `BurnErrorCode`, `OverheadFileKind`, and
  `HotspotsGroupBy` as 2.x extensions over the 1.x surface. (#247 part c)
- Umbrella facade now coerces napi-rs `BigInt` return values to `Number`
  for safe-range integers (`[Number.MIN_SAFE_INTEGER,
Number.MAX_SAFE_INTEGER]`), matching the TS 1.x runtime shape; values
  outside that range stay `BigInt` to avoid silent precision loss.
- Conformance suite is now wired into CI: `napi build` writes its outputs
  (`.node`, `binding.cjs`, `binding.d.ts`) into `src/` so the generated
  loader's local-file branch resolves; the suite was originally wired as a
  deep-equality gate against TS `@relayburn/sdk@1.x`. (#247 part d)
