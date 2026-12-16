# Changelog

Changes to the `burn` command installed by `relayburn`. Every published `relayburn` release is listed below, including synchronized lockstep releases.

## [Unreleased]

- `burn ingest`, `burn measure` and `burn analyze` support Cursor and Grok CLI. Ingestion also covers OpenCode 2 SQLite history. Sessions with only a context snapshot remain unpriced.
- Use `burn summary --group-by project` or `--group-by harness`, including with `--bucket`. `burn hotspots --group-by project` splits attribution and findings by project. `burn sessions list` shows token totals.
- Use `--per turn` in grouped summaries and comparisons to count Codex tasks. The default counts individual requests. Tool-only activity preserves edit outcomes without adding requests.
- The first ledger open indexes message IDs and can take extra time and disk space. The next import repairs missing turns and project attribution for delegated work when history is available.
- Imports keep distinct turns with identical timestamps and usage. A failed legacy import preserves existing data. Replaying stamps avoids duplicates and skips ambiguous message ranges.
- Totals count reasoning included in output once. Codex long-context rates apply per request. A task total without a reliable breakdown uses the base rate. Summary buckets flag unpriced usage even for tasks that started earlier.
- Reports identify OpenRouter, Together, Replicate and Groq routes and can use the underlying model rate when the route has no price.
- `burn hotspots --project` checks the selected checkout’s Claude settings and skips that check for projects spanning multiple checkouts.
- `burn search --snippet` preserves literal markup. In JSON, process the `<b>` match markers before decoding entities.
- `burn mcp-server` rejects invalid session and fingerprint filters, preserves null request IDs and sends transport errors to stderr even with `--json`.

## [5.0.0-next.0] - 2026-12-06

**Preview.** Keep your ledger and run `burn summary --ingest`. See the [Burn 5 migration guide](https://github.com/AgentWorkforce/burn/blob/main/docs/migrating-to-5.md).

- The first import syncs local history through relayhistory and reconciles your 4.x ledger. Allow several minutes on large histories. Set `AI_HIST_DB` to change the store location. Replace `BURN_CLAUDE_PROJECTS_DIR` with `CLAUDE_CONFIG_DIR` pointing to the directory containing `projects/`.
- Import GitHub Copilot CLI journals, OpenCode SQLite sessions and archived or compressed Codex threads. Claude Code totals include nested subagents. Codex subagents appear as separate sessions.
- Codex totals count model requests and include interrupted tasks after recorded usage becomes available. Unfinished tasks count after two minutes of inactivity. Forks no longer double-bill copied parent history.
- `burn analyze <source> <session-id>` or `burn analyze --path <file>` explains one session without importing it. See reasoning effort, subagent spend and evidence for findings. Use `--json` for `burn.session-analysis.v1`. The CLI server exposes `burn__analyzeSession`.
- `burn search <query>` searches imported content. Narrow results with `--session` or `--limit` and highlight matches with `--snippet`.
- `burn summary` shows reasoning effort and context size for the highest context-to-output ratios. Hotspots flag expired caches and excessive context. Edit-heavy findings count shell reads.
- `burn overhead` identifies user, ancestor and project instructions. `burn overhead deltas` accepts `--project` and relative or ISO `--since` values and rejects `--kind`.
- `burn state rebuild all` removes turns and preserves stamps. Back up the ledger first. Run `burn ingest` afterwards to restore available history.

## [4.1.0] - 2026-09-20

- `burn measure --harness <name> --input <path> --json` emits per-model metrics for one Claude Code, Codex or OpenCode session without a ledger.
- Summaries, hotspots and session lists warn about stale data after 24 hours by default.
- Reports recognize Claude 5, GPT-5.6 and long-context rates. Summaries and comparisons flag missing prices, including retired models. Hotspots rank unpriced sessions by tokens.
- `burn flow` connects inferences across turns. `burn mcp-server` adds tools for summaries, hotspots, overhead, trim suggestions and comparisons.
- Piping output to a command that closes early now exits quietly.

## [4.0.0] - 2026-06-23

- Comparison costs round consistently at decimal ties. Fidelity summaries emit JSON keys in a stable order.
- Re-import older sessions if their subagent trees lack a root event.

## [3.4.1] - 2026-06-21

- Synchronized lockstep release (internal SDK refactoring and macOS app updates; no CLI changes).

## [3.4.0] - 2026-06-20

- `burn summary` and `burn compare` accept `--bucket` to split a time window into intervals. For example, `--bucket 5m` uses five-minute intervals.

## [3.3.0] - 2026-06-17

- `burn summary` and `burn hotspots` read the ledger immediately. Add `--ingest` to import new activity first.

## [3.2.2] - 2026-06-10

- `burn summary` warns when model prices are missing and includes `unpricedTurns` and `unpricedModels` in JSON.

## [3.2.1] - 2026-06-09

- Cost reports recognize Claude Fable 5.

## [3.2.0] - 2026-06-03

- Synchronized lockstep release (Node SDK `hotspots` fix; no CLI changes).

## [3.1.2] - 2026-06-03

- `burn ingest` finishes faster when source history has not changed.

## [3.1.1] - 2026-05-31

- Cost reports recognize Claude Opus 4.8.

## [3.1.0] - 2026-05-29

- `burn update` upgrades npm installations. Use `--check` to check availability and `burn update toggle-auto-update --off` to disable interactive upgrade prompts.

## [3.0.0] - 2026-05-26

- `burn flow --session <id>` renders a session in Mermaid, SVG or JSON. `burn overhead deltas` identifies what grew the context between inferences.
- `burn state fingerprint` and `burn__fingerprint` let clients check for session, project or ledger changes.
- `burn summary` reports stop reasons and paired or orphaned Claude subagents. `burn hotspots --rank-by bytes` ranks tools by raw output size.
- Claude imports recover missing usage in multi-block messages and avoid counting background task notifications as prompts. Claude hooks read only the named transcript. One-shot and watch imports accept `--quiet`.

## [2.10.2] - 2026-05-25

- Internal pending-stamp JSON and UUID refactor; no CLI changes.

## [2.10.1] - 2026-05-24

- Internal Rust SDK dead-code cleanup; no CLI changes.

## [2.10.0] - 2026-05-24

- `burn hotspots` reports cost and tokens by MCP server. JSON includes `mcpServers`.

## [2.9.0] - 2026-05-21

- `burn ingest` recognizes uppercase `.JSONL` extensions.

## [2.8.7] - 2026-05-21

- Large hotspots and overhead reports use less memory.

## [2.8.6] - 2026-05-12

- `--since` honors ISO offsets and includes matching turns in the cutoff second.

## [2.8.5] - 2026-05-12

- Synchronized lockstep release (Rust SDK ingest became synchronous; no CLI changes).

## [2.8.4] - 2026-05-12

- Session parsing and content hashing allocate less memory, and Claude session parsing shares the incremental reader path.

## [2.8.3] - 2026-05-11

- `burn compare` now applies `--provider`, `--workflow` and `--agent` to the results.

## [2.8.2] - 2026-05-11

- JSON commands report a failed stdout write with a nonzero exit code.

## [2.8.1] - 2026-05-11

- Filtered queries run faster on large ledgers.

## [2.8.0] - 2026-05-10

- `burn stamps export` backs up attribution tags as JSONL to stdout or a file.

## [2.7.6] - 2026-05-10

- Internal Codex parser and documentation cleanup; no CLI changes.

## [2.7.5] - 2026-05-10

- `burn ingest --watch` reacts to file changes. Use `--no-fsevents` to force polling.

## [2.7.4] - 2026-05-10

- `burn summary` and `burn compare` accept `--no-archive` for compatibility. It has no effect.

## [2.7.3] - 2026-05-09

- Internal hotspots aggregation refactor; no CLI changes.

## [2.7.2] - 2026-05-09

- Release packaging and lockfile updates following the `2.7.1` `burn sessions list` formatting release.

## [2.7.1] - 2026-05-09

- `burn sessions list` shows full session IDs, a readable last-seen date and the end of long project paths.

## [2.7.0] - 2026-05-09

- `burn state rebuild classify` now reclassifies stored turns.
- Remove `--force` from `state prune`, `state rebuild all` and `state rebuild classify`. Archive rebuilds also reject `--full`, `--vacuum` and the positional `vacuum` argument.

## [2.6.1] - 2026-05-09

- Reports price `codex-auto-review` at the GPT-5.2 Codex rate. Partial-coverage warnings identify the largest gap in token data.

## [2.6.0] - 2026-05-08

- `burn sessions list` finds recent sessions by time, project or text. Pass an ID to `burn summary --session <id>` for details.

## [2.5.2] - 2026-05-08

- Interactive imports, reports and state commands show progress.

## [2.5.1] - 2026-05-08

- Cost reports recognize GPT-5.5.

## [2.5.0] - 2026-05-08

- `burn hotspots` accepts `--session <id>`, `--workflow`, `--provider`, `--patterns` and `--findings`.
- `burn state reset` previews deletions. `--force` also deletes stamps. Add `--reingest` to import available history afterwards.

## [2.4.0] - 2026-05-08

- **Breaking change.** Removed `burn run` and the TypeScript fallback. Install the native package for your platform, launch the agent directly and run `burn ingest`.
- Filter summaries with repeatable `--tag key=value` arguments or group them by `--group-by-tag <key>` in the native CLI.

## [2.3.0] - 2026-05-08

- Added `--tag` and `--by-tag` filtering to the TypeScript fallback `burn summary` command, and synchronized native binary versions with npm releases.

## [2.2.0] - 2026-05-07

- The native CLI restores summaries by tool, subagent and relationship, plus quality metrics and workflow and provider filters.

## [2.1.0] - 2026-05-07

- Synchronized lockstep release (SDK replacement-savings reporting; no CLI changes).

## [2.0.0] - 2026-05-07

- `relayburn` prefers a prebuilt native binary for macOS and glibc Linux on arm64 and x64, with a TypeScript fallback.
- The native CLI stores its SQLite ledger in `~/.agentworkforce/burn` by default. Set `RELAYBURN_HOME` to select another directory.

## [1.10.0] - 2026-05-03

- Synchronized lockstep release (Node SDK `hotspots()` tagged union; no CLI changes).

## [1.9.0] - 2026-05-03

- Synchronized lockstep release (Node SDK expansion and `@relayburn/ingest`; no CLI changes).

## [1.8.0] - 2026-05-02

- Burn recognizes `_meta.replaces` and `_meta.collapsedCalls` on tool results to track calls saved by replacement tools.

## [1.7.0] - 2026-05-02

- `burn hotspots --patterns tool-call-pattern` identifies repeated calls that could be combined.

## [1.6.2] - 2026-05-02

- Synchronized release across all packages after integrating `@relayburn/sdk` into the monorepo release pipeline.

## [1.5.0] - 2026-05-02

- Set `RELAYBURN_STORAGE=sqlite` to opt into SQLite storage.
- Removed `burn budget` and monthly plan configuration.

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
