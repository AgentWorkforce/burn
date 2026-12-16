# Changelog

Burn and Rust SDK release notes. Every published release is listed below, including maintenance and partial-package releases. See also the [CLI](packages/relayburn/CHANGELOG.md), [Node SDK](packages/sdk-node/CHANGELOG.md) and [MCP](packages/mcp/CHANGELOG.md) changelogs.

## [Unreleased]

Upgrading from 4.x? Start with the [Burn 5 migration guide](https://github.com/AgentWorkforce/burn/blob/main/docs/migrating-to-5.md).

### Sessions and reports

- Import, measure and analyze Cursor and Grok CLI sessions, including existing history. Burn also reads OpenCode 2 SQLite sessions. A context snapshot alone leaves cost unknown.
- Group summaries and time buckets by project or harness. Group hotspots and findings by project. `burn sessions list` shows token totals for the selected period.
- Use `--per turn` in grouped summaries and comparisons to count Codex tasks. The default counts model requests. Tool-only activity keeps its edit outcomes without adding a request.
- Search snippets preserve literal markup. In JSON, process the `<b>` match markers before decoding HTML entities.

### Ledger and cost corrections

- The first ledger open indexes message IDs and can take extra time and disk space. The next import recovers missing turns and corrects project attribution for delegated work where source history survives.
- Distinct turns with identical timestamps and usage keep their own records. A failed legacy import preserves existing data and progress. Replaying stamps avoids duplicates, and ambiguous message ranges no longer tag unrelated turns.
- Totals count reasoning included in output once. Codex long-context pricing applies per request. If the request counts cannot be reconciled with the task total, Burn uses the base rate.
- Reports keep the provider for OpenRouter, Together, Replicate and Groq routes and use the underlying model price when a route has no rate. Summary buckets flag unpriced usage even when a task began earlier.
- Project hotspots use the selected checkout’s Claude settings. If a project spans multiple checkouts, Burn skips that settings check.

### Integrations

- Node summaries return unpriced usage and stop reasons. CommonJS now exports `priceUsage()` and `writeStamp()`.
- Both MCP servers reject malformed session and fingerprint filters. The CLI server preserves null request IDs and keeps transport errors off stdout.

## [5.0.0-next.0] - 2026-12-06

**Preview.** Keep your 4.x ledger and run `burn summary --ingest`. The first import can take minutes. See [Migrating to Burn 5](docs/migrating-to-5.md).

### Upgrading

- Burn creates a local relayhistory store at `~/.local/share/ai-hist/ai-history.db` or `$AI_HIST_DB`. The first sync reconciles existing turns. Subsequent imports read changed sessions. No separate history CLI is required.
- Replace `BURN_CLAUDE_PROJECTS_DIR` with `CLAUDE_CONFIG_DIR` pointing to the directory containing `projects/`.
- `burn state rebuild all` clears turns and import progress but preserves stamps. Back up the ledger first. Run `burn ingest` afterwards to restore sessions still in the source history.

### What counts toward usage

- Import GitHub Copilot CLI journals, OpenCode SQLite sessions and archived or compressed Codex threads. Failed OpenCode tool calls are marked as errors.
- Claude Code session totals include nested subagent spend. Messages still being written can appear on the next import. Codex subagent threads remain separate sessions.
- Codex costs per turn now count model requests. Each task records `requestCount`. Comparison sample thresholds still count records.
- Burn bills interrupted and aborted Codex tasks and counts unfinished usage after two minutes of inactivity. Imports remove duplicate charges for parent history copied into Codex forks.
- Claude one-hour cache writes cost twice the input rate unless the tariff specifies a rate. Burn prefers first-party pricing, recognizes Copilot rates and prices measured zero usage at $0 even for unknown models.

### Analysis

- Diagnose a session with `burn analyze <source> <session-id>` or `burn analyze --path <file>` without importing it. The report includes a breakdown by activity, evidence for findings, reasoning effort and each subagent’s own and cumulative spend.
- `burn search` finds text in imported sessions and can highlight matches. `burn summary` shows reasoning effort and context sizes for the ten sessions with the highest context-to-output ratios.
- Hotspots flag cache rewrites after expiry and high context use per output token, even without a model price. Edit-heavy findings count shell reads. Active slash commands no longer appear unused.
- `burn overhead` and `burn analyze` identify user, ancestor and project instructions. `burn overhead deltas` supports `--project` and relative or ISO `--since` values. Invalid dates, overflowing ranges and unsupported `--kind` filters return errors.

### SDK and MCP

- **Breaking Rust changes.** Replace `IngestOptions.roots` and `IngestRoots` with `IngestOptions.store` and `HistoryStoreOptions`. Replace `RawIngestOptions` with `IngestOptions` and `start_watch_loop` with `watch_ingest` and `WatchIngestOptions`. Use `ingest` for discovery. The SDK removed `SubagentTranscript.records` and the [single-harness and subagent helpers](docs/migrating-to-5.md#embedders).
- **Breaking Rust changes.** Search hits serialize `sessionId` and `messageId`. Limits must fit a signed SQLite integer. `ContextDeltaOpts.since` now takes a relative range or ISO timestamp string in place of `Duration`. Use `project` to scope the query.
- **Breaking Node change.** `ingest()` accepts `ledgerHome`, `storeDbPath` and `home`. Remove the unused `harness` and `sessionId` options.
- Price known token counts with Rust `price_usage` or Node `priceUsage()`. Unknown costs return `costUsdMicros: null`. Analyze a session with `analyze_session` or `analyzeSession()`.
- Both SDKs expose versioned summary reports, time series and capability discovery. The inclusive `until` bound covers the entire final second when no fractional seconds are given. Summary and comparison buckets reject a width of zero.
- `burn mcp-server` adds `burn__analyzeSession`. The Node MCP package adds tools for summaries, hotspots, overhead, trim suggestions and comparisons.

## [4.1.0] - 2026-09-20

- Measure one Claude Code, Codex or OpenCode session without a ledger using `burn measure`, Rust `measure_session` or Node `measureSession()`. The `burn.session-metrics.v1` result breaks down tokens and cost by model.
- Summaries, hotspots and session lists warn when ledger data is stale. The default threshold is 24 hours. Node and MCP expose freshness metadata.
- Reports recognize Claude 5, GPT-5.6 and long-context rates. Retired models such as `codex-auto-review` appear unpriced unless overridden. Summaries label priced totals, comparisons and time buckets flag missing prices, and hotspots rank unpriced sessions by tokens.
- `burn flow` connects inferences across turns. The Node SDK adds span trees, flow graphs and context deltas.
- `burn mcp-server` adds read-only tools for summaries, hotspots, overhead, trim suggestions and model comparisons.
- CLI output exits quietly when a downstream pipe closes early.
- Removed the macOS menu bar app.
- Burn is available under Apache-2.0.

## [4.0.0] - 2026-06-23

- **Breaking Rust change.** The SDK no longer re-exports low-level analysis helpers such as `PricingTable`, `CompareTable` and `CompareCell`. Use `LedgerHandle` methods, `summary_report`, `hotspots` or `compare`.
- Re-import older sessions to display subagent trees if their event logs lack a root event.
- Comparison costs round consistently at decimal ties. Fidelity summaries emit JSON keys in a stable order.

## [3.4.1] - 2026-06-21

- The macOS Live chart adds provider overlays, selectable time ranges and totals for the selected range.

## [3.4.0] - 2026-06-20

- `burn summary` and `burn compare` accept `--bucket` to show a time series. In a bucket duration, `5m` means five minutes.
- The macOS menu bar app shows ledger spend and a live burn-rate chart.

## [3.3.0] - 2026-06-17

- `burn summary` and `burn hotspots` read the ledger immediately. Pass `--ingest` to refresh it first. Date-filtered queries are faster on large ledgers.

## [3.2.2] - 2026-06-10

- `burn summary` warns about missing model prices. Its JSON includes `unpricedTurns` and `unpricedModels`.

## [3.2.1] - 2026-06-09

- Cost reports recognize Claude Fable 5.

## [3.2.0] - 2026-06-03

- Node `hotspots({ groupBy: "findings" })` now returns findings.

## [3.1.2] - 2026-06-03

- Imports finish faster when source history has not changed.

## [3.1.1] - 2026-05-31

- Cost reports recognize Claude Opus 4.8.

## [3.1.0] - 2026-05-29

- `burn update` upgrades npm and Cargo installs. Use `--check` to check availability or `burn update toggle-auto-update --off` to disable interactive upgrade prompts.

## [3.0.0] - 2026-05-26

- **Breaking Rust change.** `TurnRecord.stop_reason` is now `Option<StopReason>`. Existing ledgers remain readable.
- `burn flow --session <id>` renders inference and subagent paths as Mermaid, SVG or JSON. `burn overhead deltas` identifies what grew the context between inferences.
- Rust `LedgerHandle` exposes `turn_span_tree`, `session_span_trees`, `flow_graph` and `inferences` for inspecting a session down to individual requests.
- Poll for ledger changes with `burn state fingerprint`, SDK `fingerprint` or MCP `burn__fingerprint`. Scope the result to a project or session.
- `burn summary` reports stop reasons and paired or orphaned Claude subagents. `burn hotspots --rank-by bytes` ranks tools by raw output size, including truncated responses.
- Claude imports recover usage from multi-block messages, associate late replies with the original prompt, count a slash command once and exclude background task notifications from user prompts.
- Claude hooks import only the named transcript. One-shot and watch imports accept `--quiet`.

## [2.10.2] - 2026-05-25

- Internal refactor of pending-stamp JSON serialization and UUID generation. No user-facing changes.

## [2.10.1] - 2026-05-24

- Internal Rust SDK dead-code cleanup. No user-facing changes.

## [2.10.0] - 2026-05-24

- `burn hotspots` and Node `hotspots()` group MCP tool costs and tokens by server in `mcpServers`.

## [2.9.0] - 2026-05-21

- Launchers that already know the session or message ID can attach tags directly with Node `writeStamp()`.
- Imports recognize uppercase `.JSONL` extensions.

## [2.8.7] - 2026-05-21

- Hotspots, overhead and quality reports use less memory on long histories.

## [2.8.6] - 2026-05-12

- `--since` respects ISO time zone offsets and includes matching turns in the cutoff second.

## [2.8.5] - 2026-05-12

- **Breaking Rust change.** Ingest functions are synchronous. Remove `.await` and use a blocking worker in async applications. The SDK also removed `run_ingest_tick`.

## [2.8.4] - 2026-05-12

- Session parsing and content hashing allocate less memory, and Claude session parsing now shares the incremental reader path.

## [2.8.3] - 2026-05-11

- `burn compare` now applies `--provider`, `--workflow` and `--agent` filters to the results.

## [2.8.2] - 2026-05-11

- JSON commands return a nonzero exit code when writing to stdout fails.

## [2.8.1] - 2026-05-11

- Filtered ledger queries run faster on large histories.

## [2.8.0] - 2026-05-10

- `burn stamps export` backs up attribution tags as JSONL to stdout or a file.

## [2.7.6] - 2026-05-10

- Internal Codex parser and documentation cleanup. No user-facing changes.

## [2.7.5] - 2026-05-10

- `burn ingest --watch` reacts to file changes. Use `--no-fsevents` to force polling.

## [2.7.4] - 2026-05-10

- `burn summary` and `burn compare` accept `--no-archive` for compatibility. The flag has no effect.

## [2.7.3] - 2026-05-09

- Internal hotspots aggregation refactor. No user-facing changes.

## [2.7.2] - 2026-05-09

- Release packaging and lockfile updates following the `2.7.1` `burn sessions list` formatting release.

## [2.7.1] - 2026-05-09

- `burn sessions list` displays full session IDs, a readable last-seen date and the end of long project paths.

## [2.7.0] - 2026-05-09

- `burn state rebuild classify` now reclassifies stored turns.
- Remove `--force` from `state prune`, `state rebuild all` and `state rebuild classify`. The archive rebuild command also rejects `--full`, `--vacuum` and the positional `vacuum` argument.

## [2.6.1] - 2026-05-09

- Cost reports price `codex-auto-review` at the GPT-5.2 Codex rate.
- Partial-coverage warnings identify the largest gap in token data and clarify which turns contribute to totals.

## [2.6.0] - 2026-05-08

- Find recent session IDs with `burn sessions list` or Rust `LedgerHandle::sessions_list`. Filter by time, project or text.

## [2.5.2] - 2026-05-08

- Interactive commands show progress while importing sessions, preparing reports and reading ledger state.

## [2.5.1] - 2026-05-08

- Cost reports recognize GPT-5.5.
- **Breaking Rust change.** `CostBreakdown.model` now uses `Cow<'static, str>`. Use `model: value.into()` when constructing it.

## [2.5.0] - 2026-05-08

- `burn hotspots` accepts session, workflow and provider filters, pattern selection and `--findings`. Node `hotspots()` adds workflow and provider filters.
- `burn state reset` previews deletions. `--force` deletes both databases’ contents, including stamps. Add `--reingest` to import available history afterwards.
- Rust `summary_report` exposes the grouped totals used by `burn summary`.

## [2.4.0] - 2026-05-08

- **Breaking CLI change.** Removed `burn run` and the TypeScript fallback. Launch the agent directly and run `burn ingest`. Launchers can call `writePendingStamp()` before starting an agent.
- Filter summaries with repeatable `--tag key=value` arguments or group by `--group-by-tag <key>` in the native CLI. Node `summary()` accepts `tags` and `groupByTag`.
- Node adds `computeCompareExcluded()`, accepts numeric search limits and removes the unused `onLog` option from read types.

## [2.3.0] - 2026-05-08

- Added `--tag` and `--by-tag` filtering to the TypeScript fallback `burn summary` CLI, and kept Rust workspace crate versions synchronized with npm releases.

## [2.2.0] - 2026-05-07

- The native CLI restores summary views by tool, subagent and relationship, along with quality metrics and workflow and provider filters.

## [2.1.0] - 2026-05-07

- SDK summaries report `replacementSavings` when tools annotate calls they replaced or combined.

## [2.0.0] - 2026-05-07

- Burn ships a Rust SDK and native CLI and Node binaries for macOS and glibc Linux on arm64 and x64.
- The default ledger moves from `~/.relayburn` to `~/.agentworkforce/burn` and uses SQLite. Set `RELAYBURN_HOME` to choose a different directory. Burn imports a newer `ledger.jsonl` in the selected directory.
- The Node SDK can search content and export ledger entries and stamps. Counters outside JavaScript’s safe integer range remain `bigint`.

## [1.10.0] - 2026-05-03

- Node `hotspots()` returns a tagged result. Check `kind` before reading the fields for a particular view.

## [1.9.0] - 2026-05-03

- The Node SDK adds `compare()`, `sessionCost()`, `overhead()` and `overheadTrim()`. Summaries include turn counts. Use `@relayburn/ingest` for standalone imports.

## [1.8.0] - 2026-05-02

- Burn recognizes `_meta.replaces` and `_meta.collapsedCalls` on tool results to track calls saved by replacement tools.

## [1.7.0] - 2026-05-02

- `burn hotspots --patterns tool-call-pattern` identifies repeated calls that could be combined. Node hotspots also flag oversized output and unused tools.

## [1.6.2] - 2026-05-02

- Synchronized release across all packages (`relayburn`, `@relayburn/sdk`, `@relayburn/mcp`, `@relayburn/cli`, `@relayburn/reader`, `@relayburn/ledger` and `@relayburn/analyze`) after integrating `@relayburn/sdk` into the monorepo release pipeline.

## [1.6.0] - 2026-05-02

- Partial npm release (`@relayburn/reader`, `@relayburn/ledger`, `@relayburn/analyze`, `@relayburn/mcp` and `@relayburn/cli`) after merging `@relayburn/sdk` into the monorepo; `relayburn` and `@relayburn/sdk` caught up in `1.6.2`.

## [1.5.0] - 2026-05-02

- The first `@relayburn/sdk` release lets Node apps open a ledger, import sessions and query summaries and hotspots.
- Set `RELAYBURN_STORAGE=sqlite` to opt into SQLite storage.
- Removed `burn budget`, monthly plan configuration and the MCP `burn__currentBlock` quota forecast.

## [1.4.0] - 2026-05-01

- `burn hotspots` groups Bash costs by verb so similar commands appear together.

## [1.3.1] - 2026-04-30

- Fixed a hang when running `burn hotspots` across multiple sessions.

## [1.3.0] - 2026-04-30

- `burn --version` prints the installed version.

## [1.2.2] - 2026-04-30

- CLI startup no longer prunes saved content automatically. Use `burn state prune` to prune it explicitly.

## [1.2.1] - 2026-04-30

- `burn overhead trim --json` returns structured recommendations and projected savings.

## [1.2.0] - 2026-04-30

- Interactive commands show progress during imports, agent launches and state maintenance.

## [1.1.0] - 2026-04-29

- `burn state reset` clears derived ledger state for a fresh import.

## [1.0.0] - 2026-04-29

- **Command changes.** Use `burn hotspots` for `waste` and `diagnose`, `burn overhead` for `context` and `burn overhead trim` for `context advise`.
- Use `burn state` for rebuilds, archive maintenance and content pruning. Use `burn budget` and `burn budget plans` for quotas and plans.
- `burn ingest --watch` replaces `burn watch`. Use `--hook claude` for Claude hooks and `--watch --opencode-stream` for live OpenCode tool events.
- Subagent trees show child sessions, forks and continuations. OpenCode streaming keeps its place when file imports run concurrently.

## [0.45.0] - 2026-04-29

- More accurate token counts improve tool attribution. Content rebuilds skip renamed Codex files that have already been imported.

## [0.44.0] - 2026-04-29

- Retry and failure findings follow the order of recorded tool results.

## [0.43.0] - 2026-04-29

- `burn summary --by-relationship` groups spend by session relationship. `burn diagnose --explain-drift` identifies conflicting parent and child links.
- Tool attribution uses measured input sizes. `burn watch --opencode-stream` can trigger imports as OpenCode events arrive.

## [0.42.0] - 2026-04-28

- Waste reports detect oversized tool output and unused agents, skills and commands. OpenCode history includes context compactions.

## [0.41.0] - 2026-04-28

- `burn waste --patterns --findings` ranks findings by severity. `burn diagnose` reports missing content by source.
- Concurrent Codex and OpenCode launches in the same directory claim pending tags in order.

## [0.40.0] - 2026-04-28

- `burn archive vacuum` reclaims unused archive space.

## [0.39.0] - 2026-04-28

- Pass the comma-separated model list as the first argument to `burn compare`. The `--models` flag was removed.

## [0.38.0] - 2026-04-28

- `burn summary --by-tool` replaces `burn by-tool`.

## [0.37.0] - 2026-04-28

- `burn waste --patterns edit-heavy` flags sessions with many edits and few reads.

## [0.36.0] - 2026-04-28

- `burn compare --provider` limits comparisons to selected providers.

## [0.35.0] - 2026-04-28

- `burn run <harness>` replaces `burn claude`, `burn codex` and `burn opencode`. Use `burn rebuild --index` for `burn rebuild-index`.
- Summaries show data coverage by model or provider. Waste reports identify Codex compactions and OpenCode skill and system prompt costs.

## [0.34.0] - 2026-04-27

- `npm install -g relayburn` installs the same `burn` command as `@relayburn/cli`.
- Comparisons exclude incomplete usage by default. Adjust the threshold with `--fidelity` or opt in with `--include-partial`. Quota forecasts flag low-confidence estimates.

## [0.33.0] - 2026-04-27

- Plans flag incomplete token data. Waste reports show how many turns each detector could analyze.

## [0.32.0] - 2026-04-27

- Partial npm release (`@relayburn/reader`, `@relayburn/ledger` and `@relayburn/analyze`) adding archive-backed rolling-window usage queries for `burn plans`; CLI and MCP followed in `0.33.0`.

## [0.31.0] - 2026-04-27

- Summary and comparison queries use the local archive by default. Pass `--no-archive` to read the ledger directly.

## [0.30.0] - 2026-04-27

- MCP cost and quota queries use the local archive and fall back to the JSONL ledger if the archive is unavailable.

## [0.29.0] - 2026-04-26

- Codex and OpenCode launchers support live imports and session attribution. Burn recognizes renamed Codex rollouts by their embedded session ID.

## [0.28.0] - 2026-04-26

- Group usage with `burn summary --by-provider` or filter summaries, tool costs and waste reports with `--provider`.

## [0.27.0] - 2026-04-26

- Waste reports and diagnostics use recorded message sizes when full transcript content is unavailable.

## [0.26.0] - 2026-04-26

- Codex imports include session relationships and tool results.

## [0.25.0] - 2026-04-26

- `burn archive status` reports the number of stored tool results.

## [0.24.0] - 2026-04-26

- `burn archive status --json` shows how many turns have each level of data coverage.

## [0.23.0] - 2026-04-26

- OpenCode imports include session relationships and tool results.

## [0.22.0] - 2026-04-26

- Claude imports link forks and continuations across files. Codex and OpenCode turns describe which usage data is available.

## [0.21.0] - 2026-04-26

- The ledger preserves user turns alongside assistant replies from Claude, Codex and OpenCode.

## [0.20.0] - 2026-04-26

- `burn archive` builds, rebuilds and inspects a local SQLite archive for faster reporting.

## [0.19.0] - 2026-04-26

- Claude imports record relationships between sessions and the results of tool calls.

## [0.18.0] - 2026-04-26

- Cost reports stop double-billing Codex reasoning included in output and honor distinct reasoning rates where available.

## [0.17.0] - 2026-04-25

- Imports warn when transcript content is missing.

## [0.16.0] - 2026-04-25

- Readers expose the sizes of individual message blocks in Claude, Codex and OpenCode user turns.

## [0.15.1] - 2026-04-25

- Launchers can supply attribution tags through `RELAYBURN_*` environment variables.

## [0.15.0] - 2026-04-25

- Content pruning preserves saved transcripts when the source file still exists.

## [0.14.2] - 2026-04-25

- Waste reports warn when at least half the sessions use an even split to estimate tool costs.

## [0.14.1] - 2026-04-25

- Ledger writes recover from stale locks left by interrupted processes.

## [0.14.0] - 2026-04-25

- Summaries identify incomplete usage records and show data coverage in JSON.

## [0.13.1] - 2026-04-25

- `burn mcp-server` lets agents query their own session costs and quota over stdio.
- Burn recognizes models routed through Synthetic when attributing costs.

## [0.12.0] - 2026-04-25

- Partial npm release (`@relayburn/reader`, `@relayburn/ledger` and `@relayburn/analyze`) adding Synthetic provider reattribution; CLI and MCP followed in `0.13.1`.

## [0.11.0] - 2026-04-25

- `burn plans` tracks monthly quotas, spending projections and reset dates.
- The first `@relayburn/mcp` package exposes session cost and quota queries to Node applications.

## [0.10.0] - 2026-04-24

- `burn limits` tracks Claude’s five-hour usage window.

## [0.9.0] - 2026-04-24

- Explore Claude subagent costs with `burn summary --subagent-tree` and `--by-subagent-type`.

## [0.8.0] - 2026-04-24

- Claude Code hooks can import a transcript without changing global Claude settings.

## [0.7.0] - 2026-04-24

- Codex and OpenCode imports capture transcript content. Use `burn rebuild --content` to backfill older sessions.

## [0.6.0] - 2026-04-24

- `burn summary --quality` reports session outcomes, one-shot edits and retries. Waste detectors flag retry loops, repeated failures, compaction losses and reverted edits.

## [0.5.0] - 2026-04-24

- Changelog maintenance release. No functional changes from `0.4.0`.

## [0.4.0] - 2026-04-23

- `burn waste` attributes spend to tools, files, Bash commands and subagents.

## [0.3.0] - 2026-04-23

- `burn context` estimates the cost of `CLAUDE.md` and `AGENTS.md`. `burn context advise` suggests edits without changing files.

## [0.2.1] - 2026-04-23

- Tagged release of `burn context` and `burn context advise` published from the same commit as `0.3.0` before git package versions were synced to `0.3.0`.

## [0.2.0] - 2026-04-23

- `burn compare` compares model cost and quality by activity. `burn rebuild` can reclassify earlier sessions or rebuild the index.

## [0.1.0] - 2026-04-22

- Claude imports classify activity and avoid duplicating content on repeated reads.

## [0.0.1] - 2026-04-22

- Import local Claude Code, Codex and OpenCode usage and report tokens and estimated costs by model or tool.
