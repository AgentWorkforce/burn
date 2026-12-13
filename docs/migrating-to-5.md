# Migrating to Burn 5

Burn 5 reads local history through
[relayhistory](https://github.com/AgentWorkforce/relayhistory). Keep your
existing Burn directory and run an import. There’s no need to reset the
ledger or install a separate history CLI.

```sh
npm install -g relayburn@next
burn summary --ingest
```

These commands install the **5.0.0-next.0 preview**. The
[changes on main](#changes-on-main) below require a [source build](repository-guide.md#versions).

## First run

The first import creates or opens the [session store](repository-guide.md#local-data),
syncs supported history, then reconciles it with your 4.x ledger.
Matching turns keep their identities. Burn adds missing usage, updates
Codex request counts where evidence is available, and keeps older turns
if their source is gone. Later imports use the store’s change feed.

Allow time for the first sync. One machine with 7.2 GB of Codex rollouts,
3.9 GB of OpenCode data and 0.6 GB of Claude Code transcripts measured
the following times.

| Run | Time |
|---|---|
| First run, new store (sync + rebuild) | 16–17 minutes |
| First run, store already synced by `ai-hist` | about 7 minutes |
| `burn ingest`, nothing new | under 0.3 seconds |
| `burn ingest`, one session gained a turn | about 5 seconds |

A second sync can add recent Claude Code turns while relayhistory waits
for the last message to settle. For live updates, use `burn ingest --watch`
or a [Claude Code hook](repository-guide.md#claude-code-hooks).

## What changes for users

- **Claude Code.** Subagent transcripts, including nested ones, now
  contribute to the parent session’s total. A message still being written
  can appear on a later import.
- **OpenCode.** Burn reads `opencode.db` and the older `storage/` JSON
  tree. Failed tool calls set `isError`.
- **GitHub Copilot CLI.** Burn imports existing journals under
  `~/.copilot/session-state/`. Some usage arrives only when a
  [session shuts down](repository-guide.md#burn-ingest).
- **Codex.** Burn includes archived threads and records subagent threads
  as separate sessions. Reports count model requests, so one task can
  contribute many requests. This changes the meaning of cost per turn.
- **Interrupted Codex tasks.** Burn records usage at `task_complete`,
  `turn_aborted` or the next `task_started`. It also counts unfinished
  work with recorded usage after two minutes of inactivity. If the task
  resumes, subsequent usage goes into a new segment.

## Changes on main

These changes landed after the npm preview.

- Burn imports Cursor and Grok CLI sessions, including existing history.
  A context snapshot alone leaves the cost unknown.
- [Grouped summaries](repository-guide.md#burn-summary) and
  [comparisons](repository-guide.md#burn-compare) accept `--per turn` to
  count Codex tasks. Reasoning already included in output counts once.
- The first open indexes message IDs. Allow extra time and disk space
  on large ledgers. The next import checks for missing requests and
  corrects project attribution for delegated work where evidence remains.
- [Search snippets](repository-guide.md#burn-search) escape literal markup.
  Process the `<b>` and `</b>` match markers before decoding entities.

## Commands

**Back up both [ledger databases](repository-guide.md#local-data) before
any rebuild or forced reset.** Both operations delete stored turns. Burn
can restore only the history still available through relayhistory.

- `burn ingest` updates the store and imports changed sessions.
- `burn state rebuild all` preserves stamps. Run `burn ingest` afterwards
  to recover available sessions.
- `burn state reset` previews a reset. Adding `--force` deletes stamps too.
  [Exporting stamps](repository-guide.md#burn-stamps) backs up only tags.

## Environment

| Setting | Change |
| --- | --- |
| `AI_HIST_DB` | Sets the relayhistory database path. See [default paths](repository-guide.md#local-data). |
| `BURN_CLAUDE_PROJECTS_DIR` | Removed. Set `CLAUDE_CONFIG_DIR` to the Claude directory that contains `projects/`. |
| `RELAYBURN_HOME` | Still selects the Burn ledger directory. |

## Embedders

**Node.js.** Install `@relayburn/sdk@next` for the preview.
[`ingest()`](../packages/sdk-node/README.md) accepts `ledgerHome`,
`storeDbPath`, and `home`. Remove the unused `sessionId` and `harness`
options.

**Rust.** Use `relayburn-sdk@5.0.0-next.0` for the preview.

| 4.x | 5.x |
| --- | --- |
| `IngestOptions.roots` and `IngestRoots` | `IngestOptions.store` with `HistoryStoreOptions { db_path, home }` |
| `RawIngestOptions` | `IngestOptions` |
| `start_watch_loop` and its options | `watch_ingest(ledger, &opts, WatchIngestOptions, on_tick)` |

An explicit `home` contains the agent directories (`.claude`, `.codex`,
`.local/share/opencode`). Use `ingest` for discovery. The SDK removed
`ingest_claude_session`, `ingest_codex_sessions`, `ingest_opencode_sessions`,
`default_session_roots`, `count_subagents_under`, `discover_subagents`,
and `pair_subagents_to_main`.
