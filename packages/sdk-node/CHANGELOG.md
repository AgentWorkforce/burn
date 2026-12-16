# Changelog

Public API and behavior changes in `@relayburn/sdk`. Every published `@relayburn/sdk` release is listed below, including synchronized lockstep releases.

## [Unreleased]

- `ingest()`, `measureSession()` and `analyzeSession()` support Cursor and Grok CLI. Burn also imports OpenCode 2 SQLite sessions. Missing usage leaves cost unknown.
- `summaryReport()` and `summaryTimeseries()` group by project or harness and report requests, turn records and cost per request. Use `per: "turn"` for Codex tasks in grouped summaries and `compare()`. `hotspots()` accepts `groupBy: "project"`.
- `summary()` returns `unpricedTurns`, `unpricedModels` and counts for all nine stop reasons. Summary reports honor `mode.byProvider` and `mode.sessionId`. `sessionCost()` returns `sessionId: null` when no session is supplied.
- CommonJS exports `priceUsage()` and `writeStamp()`. Both module formats reject `compare()` values of `minSample` outside the integer range 0 to 4,294,967,295.
- Totals count reasoning included in output once. Codex long-context rates apply per request. OpenRouter, Together, Replicate and Groq routes can use the underlying model price when no route price exists.
- Search snippets escape literal ampersands and angle brackets before marking matches with `<b>`.
- The first ledger open indexes message IDs. The next import recovers missing turns and corrects project attribution where history is available. Replayed stamps no longer duplicate entries or apply ambiguous message ranges.

## [5.0.0-next.0] - 2026-12-06

### Migrating from 4.x

- **Breaking change.** `ingest()` syncs local history through relayhistory. Pass `{ ledgerHome, storeDbPath, home }` and remove the unused `sessionId` and `harness` fields. The first sync reconciles existing turns and can take several minutes.
- Imports include GitHub Copilot CLI journals, OpenCode SQLite sessions and archived or compressed Codex threads. Claude Code totals include nested subagents. Codex subagents have separate sessions.
- Codex reports count model requests, including usage from interrupted tasks. Comparison sample thresholds still count records. Copied parent history in Codex forks no longer inflates cost.
- `measureSession()` requires OpenCode JSON metadata to remain in its `storage/session/<scope>/` tree.

### Analysis and pricing

- `analyzeSession()` returns a `burn.session-analysis.v1` report for a session ID or transcript path without a ledger. It includes evidence for findings, reasoning effort changes and a subagent tree with individual and cumulative token counts. Unknown costs are `null`.
- `measureSession()` and `analyzeSession()` preserve large counters as `bigint` beyond JavaScript’s safe integer range.
- ES module users can call `priceUsage({ requests, pricingPath })` to price existing token counts. Each request must include `source`, which may be `null`. The `burn.usage-prices.v1` result uses `costUsdMicros: null` for unknown costs.
- Claude one-hour cache writes use twice the input price unless the tariff sets a specific rate. Measured zero usage costs $0 even for an unknown model.

### Reports

- `summaryReport()` and `summaryTimeseries()` return versioned reports with an inclusive `until` bound. Use `capabilities()` to discover supported features.
- `summary()` reports context tokens per generated output token and the median, 95th percentile and maximum context size for the ten highest-ratio sessions.
- `hotspots()` can flag excessive context without pricing data. The defaults are `contextOutputRatioThreshold: 382` and `contextOutputMinTokens: 1000000`.
- `overhead()` and `overheadTrim()` identify user, ancestor and project instructions. `contextDelta()` accepts `project` and a relative or ISO `since` value. Invalid ranges reject the call.

## [4.1.0] - 2026-09-20

- `measureSession({ harness, inputPath })` returns `burn.session-metrics.v1` for one Claude Code, Codex or OpenCode session without a ledger. Incomplete inputs fail.
- `turnSpanTree()`, `sessionSpanTrees()`, `flowGraph()` and `contextDelta()` expose individual requests, subagent paths and context growth.
- `ledgerFreshness()` returns the last write time, staleness threshold and stale flag.
- Reports recognize Claude 5, GPT-5.6 and long-context pricing. Hotspots identify unknown costs and rank unpriced sessions by tokens.

## [4.0.0] - 2026-06-23

- `compare()` rounds costs consistently at decimal ties. Fidelity summaries return keys in a stable order.

## [3.4.1] - 2026-06-21

- Synchronized lockstep release (internal SDK refactoring; no Node API changes).

## [3.4.0] - 2026-06-20

- Synchronized lockstep release (CLI `--bucket` time series and internal Claude parser refactor; no Node API changes).

## [3.3.0] - 2026-06-17

- Date-filtered ledger queries run faster on large histories, and multi-session tool attribution batches turn lookups.

## [3.2.2] - 2026-06-10

- Synchronized lockstep release (CLI unpriced-turn warnings; no Node API changes).

## [3.2.1] - 2026-06-09

- Cost reports recognize Claude Fable 5.

## [3.2.0] - 2026-06-03

- `hotspots({ groupBy: "findings" })` now returns findings.

## [3.1.2] - 2026-06-03

- `ingest()` finishes faster when source history has not changed.

## [3.1.1] - 2026-05-31

- Cost reports recognize Claude Opus 4.8.

## [3.1.0] - 2026-05-29

- Synchronized lockstep release (CLI `burn update`; no Node API changes).

## [3.0.0] - 2026-05-26

- `fingerprint()` returns `count:maxMtimeUnix:totalBytes` for change detection. Pass `session` or `project` to limit the scope.

## [2.10.2] - 2026-05-25

- Internal pending-stamp JSON and UUID refactor; no Node API changes.

## [2.10.1] - 2026-05-24

- Internal Rust SDK dead-code cleanup; no Node API changes.

## [2.10.0] - 2026-05-24

- `hotspots()` returns `mcpServers` with costs, tokens and frequently used tools grouped by server.

## [2.9.0] - 2026-05-21

- ES module users can call `writeStamp()` with a known `sessionId` or `messageId` to attach tags directly.

## [2.8.7] - 2026-05-21

- Hotspots, overhead and quality queries use less memory on long histories.

## [2.8.6] - 2026-05-12

- `since` filters respect ISO time zone offsets and include matching turns in the cutoff second.

## [2.8.5] - 2026-05-12

- Synchronized lockstep release (underlying Rust SDK ingest became synchronous; Node API unchanged).

## [2.8.4] - 2026-05-12

- Session parsing and content hashing allocate less memory, and Claude session parsing shares the incremental reader path.

## [2.8.3] - 2026-05-11

- Synchronized lockstep release (CLI `burn compare` filters; no Node API changes).

## [2.8.2] - 2026-05-11

- Synchronized lockstep release (CLI stdout error handling; no Node API changes).

## [2.8.1] - 2026-05-11

- Filtered ledger queries push predicates into SQL and run faster on large histories.

## [2.8.0] - 2026-05-10

- Synchronized lockstep release (CLI `burn stamps export`; no Node API changes).

## [2.7.6] - 2026-05-10

- Internal Codex parser cleanup; no Node API changes.

## [2.7.5] - 2026-05-10

- Synchronized lockstep release (CLI watch filesystem events; no Node API changes).

## [2.7.4] - 2026-05-10

- Synchronized lockstep release (CLI `--no-archive` compatibility flag; no Node API changes).

## [2.7.3] - 2026-05-09

- Internal hotspots aggregation refactor; no Node API changes.

## [2.7.2] - 2026-05-09

- Release packaging and lockfile updates; no Node API changes.

## [2.7.1] - 2026-05-09

- Synchronized lockstep release (CLI `burn sessions list` formatting; no Node API changes).

## [2.7.0] - 2026-05-09

- Synchronized lockstep release (CLI `burn state` maintenance parity; no Node API changes).

## [2.6.1] - 2026-05-09

- Cost reports price `codex-auto-review` at the GPT-5.2 Codex rate.

## [2.6.0] - 2026-05-08

- Synchronized lockstep release (CLI `burn sessions list` and Rust `sessions_list`; no Node API changes).

## [2.5.2] - 2026-05-08

- Synchronized lockstep release (CLI interactive progress indicators; no Node API changes).

## [2.5.1] - 2026-05-08

- Cost reports recognize GPT-5.5, and pricing snapshot lookups are cached in the native binding.

## [2.5.0] - 2026-05-08

- `hotspots()` accepts `workflow` and `provider` filters.

## [2.4.0] - 2026-05-08

- **Breaking type change.** Remove the unused `onLog` option from read calls.
- Use `writePendingStamp()` before launching an agent. Filter or group `summary()` results with `tags` and `groupByTag`.
- `computeCompareExcluded()` explains which turns a comparison excluded. `search()` accepts numeric limits.

## [2.3.0] - 2026-05-08

- Synchronized lockstep release (TypeScript fallback CLI tag filtering and workspace version alignment; no Node API changes).

## [2.2.0] - 2026-05-07

- Synchronized lockstep release (native CLI summary parity; no Node API changes).

## [2.1.0] - 2026-05-07

- `summary()` includes `replacementSavings` when tools report combined calls and estimated token savings.

## [2.0.0] - 2026-05-07

- Native binaries support macOS and glibc Linux on arm64 and x64. The default ledger moves to `~/.agentworkforce/burn`. Set `RELAYBURN_HOME` to override it.
- `search()` finds ledger content. `exportLedger()` and `exportStamps()` export JSONL.
- Counters within JavaScript’s safe integer range return as `number`. Larger values remain `bigint`.

## [1.10.0] - 2026-05-03

- `hotspots()` returns a discriminated union. Check `kind` before reading fields specific to a view.

## [1.9.0] - 2026-05-03

- `compare()` compares models by activity. `sessionCost()` totals one session. `overhead()` and `overheadTrim()` estimate instruction costs and potential savings.
- `summary()` includes `turnCount`. Summary and overhead queries accept a relative range or ISO timestamp for `since`.

## [1.8.0] - 2026-05-02

- Recognizes `_meta.replaces` and `_meta.collapsedCalls` on tool results to track replacement-tool savings.

## [1.7.0] - 2026-05-02

- `hotspots()` adds findings for oversized output, unused tools and calls that could be combined.

## [1.6.2] - 2026-05-02

- Synchronized release across all packages after integrating `@relayburn/sdk` into the monorepo release pipeline.

## [1.5.0] - 2026-05-02

- Open a ledger with `Ledger.open()`, import history with `ingest()` and query usage with `summary()` and `hotspots()`.
