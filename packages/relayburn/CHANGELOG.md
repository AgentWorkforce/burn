# Changelog

All notable changes to `relayburn`.

## [Unreleased]

- CLI tests now verify which records survive a dry run, reset, and rebuild. Removed the unused table renderer and its dependency.
- Upgraded `ai-hist` to `0.65` for OpenCode 2 SQLite (`session_v2`), Cursor chat/editor/subagent coverage, and compressed `.jsonl.zst` Codex rollouts.

- The quickstart now imports sessions with `burn summary --ingest` before checking for costly patterns.
- Reading an incomplete legacy snapshot preserves the ledger. Replaying imported stamps avoids duplicate entries and respects message ranges.
- `burn ingest` preserves independent turns with matching usage and checks older ledgers for missing turns.
- Codex reports apply long-context pricing per request when the request breakdown is complete. A multi-request total alone uses the base rate.
- `burn hotspots --project` checks the selected checkout's Claude settings even when run from another directory.
- `burn mcp-server` rejects malformed filters on `burn__sessionCost` and `burn__fingerprint`.
- `burn ingest`, `burn analyze` and `burn measure` support Cursor and Grok CLI sessions.
- `burn sessions list` shows the total tokens used by each session in the selected time window.
- Summaries and session totals count reasoning tokens once when the harness includes them in output.
- `burn summary` accepts `--group-by project` and `--group-by harness`, including with `--bucket`.
- `burn hotspots --group-by project` separates attribution and findings by project.
- Use `--per turn` in `burn summary` and `burn compare` to count Codex tasks. The default counts individual model requests.
- Tool-only segments retain edit outcomes without adding a request.
- `burn summary --bucket` flags missing prices even when the task started earlier.
- Reports identify explicit OpenRouter, Together, Replicate and Groq routes and can use the underlying model rate when a router rate is unavailable.
- `burn search --snippet` preserves literal tags in the original text.
- `burn mcp-server` keeps startup and transport errors on stderr even with `--json`, so clients receive only JSON-RPC messages on stdout.
- **Breaking:** `burn ingest` reads sessions through relayhistory: it syncs `~/.local/share/ai-hist/ai-history.db` (or `$AI_HIST_DB`, created on first use) and appends what changed. `BURN_CLAUDE_PROJECTS_DIR` is removed. See `docs/migrating-to-5.md`.
- Ledgers now include Claude Code subagent spend, archived Codex threads, and OpenCode SQLite sessions.
- `burn analyze` diagnoses one session's token spend — by id or `--path` — with explained, evidence-backed findings and no ledger; `--json` emits `burn.session-analysis.v1`.
- `burn analyze` reports spend per reasoning effort and flags high effort on routine work and mid-session effort changes; `burn summary` adds a reasoning-effort table when turns recorded one.
- `burn mcp-server` serves `burn__analyzeSession`.
- `burn hotspots` edit-heavy findings count Bash file reads (`cat`, `sed -n`, …); on unpriced models attribution still reports tokens and finding text reads "unknown" rather than `$0.0000`.
- `burn overhead` discovers active user, ancestor, and project instruction chains and labels each file with its scope.

## [4.1.0] - 2026-09-20

- `burn measure --harness <name> --input <path> --json` emits Cloud-ready per-model token and cost metrics for one explicit session without discovery or ledger state.
- Cost output recognizes Claude 5 and GPT-5.6 models, prefers first-party tariffs, and applies long-context price tiers.
- `burn hotspots --findings` identifies unknown pricing and ranks unpriced sessions by token volume instead of $0.00.
- `burn compare` and `burn summary --bucket` human output mark unpriced usage instead of showing it as `$0.00`.

## [4.0.0] - 2026-06-23

- `burn compare` cost figures now use canonical decimal rounding (`{:.N}`/`toFixed` semantics), so cells/totals/buckets can shift by one in the last reported digit at exact ties.
- `fidelity` blocks in `summary` / `compare` JSON now emit `byClass` / `byGranularity` / `missingCoverage` keys in a stable order, so output is reproducible across runs.

## [3.4.0] - 2026-06-20

- Added `--bucket <DURATION>` to `burn summary` and `burn compare` for a per-bucket time-series across the `--since` window (`{ bucketSeconds, buckets: [...] }` in `--json`). Grammar: `30s`/`5m`(minutes)/`1h`/`12h`/`1d`/`7d`.

## [3.1.0] - 2026-05-29

- `burn update` now upgrades npm installs through `npm install -g relayburn@latest`: the launcher tags the install channel so the binary picks the right package manager.

## [2.4.0] - 2026-05-08

### Removed

- Removed the `burn run` launcher wrapper from the CLI surface. Launchers
  should write attribution with `writePendingStamp()` and ingest through
  `burn ingest` / SDK `ingest()`.
- Removed the fallback to the old TypeScript `@relayburn/cli`; `relayburn`
  now resolves only the Rust prebuilt platform packages.

## [2.0.0] - 2026-05-07

### Changed

- `relayburn` now prefers the prebuilt Rust `burn` binary from per-platform `@relayburn/cli-<platform>` packages, with `@relayburn/cli` kept as a fallback for unsupported or missing native packages.

## [1.6.2] - 2026-05-02

### Changed

- Bump package versions to 1.6.1

## [1.5.0] - 2026-05-02

### Changed

- README examples now point to `burn hotspots` instead of the removed `burn budget` command.

## [1.0.0] - 2026-04-29

### Fixed

- Published `relayburn` README examples now use `burn budget --watch` instead of the removed `burn limits` command.

## [0.43.0] - 2026-04-29

### Changed

- Tighten changelog entries

## [0.35.0] - 2026-04-28

### Added

- Initial release. This package installs the same `burn` command as `@relayburn/cli` under the unscoped `relayburn` name.
