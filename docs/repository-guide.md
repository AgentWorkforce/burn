# Burn guide

[First report](#quick-start) · [Versions](#versions) · [CLI](#commands)
· [SDKs](#packages) · [MCP](#burn-mcp-server) · [Storage](#local-data)
· [Troubleshooting](#troubleshooting) · [Development](#development)

## Quick start

Run these commands where your coding agent saves sessions. The npm packages
require Node.js 22+ on macOS or glibc Linux (arm64 or x64).

```sh
npm install -g relayburn
burn summary --ingest
burn hotspots --findings
```

1. `summary --ingest` imports saved sessions into Burn’s local SQLite
   database (the **ledger**) and shows usage and estimated cost by model.
2. `hotspots --findings` checks the imported data for patterns such as
   retry loops and oversized tool output. For a cost breakdown even when
   there are no findings, run `burn hotspots`.

Reports read the last import by default. Use `burn ingest` to refresh once,
or leave `burn ingest --watch` running in a separate terminal. Both
`summary` and `hotspots` accept `--ingest` for a one-time refresh.

## Versions

The command reference below follows `main`. Run `burn --version` and
`burn <command> --help` to check your installation.

| Version | Install or build | What you can read |
| --- | --- | --- |
| Stable 4.1 | `npm install -g relayburn` | Claude Code, Codex, and OpenCode’s JSON storage tree |
| Preview 5.0.0-next.0 | `npm install -g relayburn@next` | Also OpenCode SQLite, GitHub Copilot CLI, archived Codex threads, and Claude Code subagents. Adds `analyze` and `search`. |
| This checkout | `cargo build --locked -p relayburn-cli` | Also Cursor and Grok CLI. Adds `summary --group-by project`, `--group-by harness`, project hotspots, and `--per turn`. |

From the repository root, run `./target/debug/burn summary --ingest` to
try the checkout without replacing your installed CLI. The checkout and
the preview can report the same version number. Use [a separate data
directory](#local-data) if you want to keep their imports separate.

Burn 5 imports sessions through
[relayhistory](https://github.com/AgentWorkforce/relayhistory). The first
sync can take several minutes on a large history. You don’t need the
`ai-hist` CLI. [Upgrading from 4.x](migrating-to-5.md) explains why
totals can change.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Empty report | Run `burn summary --ingest` without filters. Check that the agent saved a session in a [supported format](#versions) under the same user account. |
| Old or missing sessions | Run `burn state status`. Check that ingest and reporting use the same `RELAYBURN_HOME` and verify the [session paths](#local-data). |
| Unknown option or command | Compare `burn --version` and `burn <command> --help` with the [version table](#versions). |
| Missing binary or native binding | Check your OS and CPU, then reinstall the package with npm optional dependencies enabled. Windows and musl Linux have no prebuilt packages. |
| Missing cost | Check [pricing](#pricing). A session can have token counts without a known model rate. |

## Commands

| Command | Use it to |
|---|---|
| [`burn analyze`](#burn-analyze) | Get suggested fixes for one session by ID or file (5.x). |
| [`burn measure`](#burn-measure) | Measure tokens and cost for a single file without importing history. |
| [`burn summary`](#burn-summary) | See total usage and cost by model or provider. |
| [`burn search`](#burn-search) | Find prompts, responses, and tool output by keyword (5.x). |
| [`burn hotspots`](#burn-hotspots) | Find expensive files, commands, and subagents. |
| [`burn overhead`](#burn-overhead) | Estimate the cost of project and user instructions. |
| [`burn compare`](#burn-compare) | Compare observed model cost and outcomes by activity. |
| [`burn state`](#burn-state) | Inspect, fingerprint, rebuild, prune, or reset local ledger state. |
| [`burn sessions list`](#burn-sessions) | Find a session ID for a detailed report. |
| [`burn flow`](#burn-flow) | Render a session's inference and subagent flow as Mermaid, SVG, or JSON. |
| [`burn stamps export`](#burn-stamps) | Export enrichment stamps as JSONL. |
| [`burn ingest`](#burn-ingest) | Sync session history and append new turns, once, live, or from a hook. |
| [`burn mcp-server`](#burn-mcp-server) | Expose read-only cost queries to an agent through stdio MCP. |
| [`burn update`](#burn-update) | Check for releases, install an update, or configure automatic checks. |

Use `--json` for machine-readable reports and `--no-color` for plain text.
`--ledger-path <dir>` points ledger commands at a different Burn directory.
`analyze` and `measure` read the selected session directly.

## `burn summary`

Start with `burn summary --ingest`. Then filter the imported data by
time, project, session, or tag. The default report groups costs by model.

| Option | What it does |
|---|---|
| `--since <range>` | Limit to a relative range like `24h`, `7d`, or `4w`, or an ISO timestamp. |
| `--project <path>` | Limit to a project path or git-canonical project key. |
| `--session <id>` | Limit to one session. |
| `--workflow <id>` | Filter by a [workflow tag](#tag-sessions). |
| `--tag k=v` | Filter by tag. Repeat to require all listed tags. |
| `--group-by-tag <key>` | Group by a tag value. |
| `--group-by <project\|harness>` | Group by canonical project key (falling back to the path) or by harness. Both support time buckets. |
| `--per <request\|turn>` | Count each Codex model request by default, or count an entire task once in grouped summaries. |
| `--by-provider` | Group totals by provider instead of model. |
| `--by-tool` | Attribute each turn's ingest cost to the preceding tool calls. |
| `--by-subagent-type` | Group totals by subagent type. |
| `--by-relationship [subagent]` | Group by session relationship, optionally drilling into subagent leaves. |
| `--subagent-tree [session]` | Render the subagent spawn tree. Uses `--session` when passed without a value. |
| `--agent <id>` | Limit subagent-tree or relationship views to one agent. |
| `--provider <csv>` | Limit results to effective providers. |
| `--quality` | Append one-shot and completion-outcome metrics. |
| `--bucket <duration>` | Emit fixed-width time buckets across the `--since` window. |
| `--ingest` | Import new sessions before querying. |
| `--no-archive` | Compatibility flag. Has no effect. |
| `--json` | Emit machine-readable output. |

| Example | Result |
|---|---|
| `burn summary` | All-time cost by model. |
| `burn summary --since 24h` | Cost from the last 24 hours. |
| `burn summary --by-provider` | Cost grouped by effective provider. |
| `burn summary --by-tool` | Cost grouped by the tool calls that preceded each turn. |
| `burn summary --quality` | Usage totals with one-shot and completion outcomes. |
| `burn summary --since 24h --bucket 1h` | Hourly usage and cost for the last day. |
| `burn summary --tag persona=code-reviewer` | Cost for sessions stamped with that persona tag. |
| `burn summary --group-by-tag persona` | Cost grouped by persona value. |
| `burn summary --group-by project --per turn` | Group spend and task counts by project across harnesses. |
| `burn summary --group-by harness --since 7d --bucket 1d` | Daily usage and cost by harness. |

On `main`, in grouped summary JSON, `requests` counts model calls and `turnRecords`
counts stored turns. A Codex task can make several requests. Use `--per turn`
to count each task once in CLI `turns` (SDK `turnCount`) and the row totals. The `totalTokens`
and cost totals stay the same. The `costPerRequest` field always uses the
request count and is null when pricing is incomplete or there are no requests.
If an idle Codex task resumes, its first segment in the selected window counts
as a task. Each segment keeps its spend in its own time bucket.

If the agent recorded reasoning effort, a grouped summary includes turns,
tokens, reasoning tokens, and cost per level (JSON `reasoningEfforts`).

### Provider attribution

Burn keeps the original model ID in the ledger. At query time it recognizes
Synthetic (`hf:*`, `accounts/fireworks/models/*`, `synthetic/*`),
`openrouter/[owner/]model`, `together/owner/model`,
`replicate/owner/model[:hex-version]` and `groq/[owner/]model`. A plain
`anthropic/model` stays attributed to Anthropic.

An exact priced ID takes precedence. For an explicit router, Burn looks
for the router’s listing under the qualified and bare IDs before falling
back to the shared price table. For example, `openrouter/anthropic/sonnet`
appears under `openrouter` even if only `sonnet` has a price.
To extend these rules, add a prefix and normalizer in the SDK’s
`analyze/provider_reattribution.rs` and test both grouping and cost.

## `burn analyze`

Give Burn a transcript or a session ID. It explains where the tokens went
and suggests changes. This command requires 5.x and works without a ledger.
For GitHub Copilot CLI, import the journal and use `burn hotspots --session ID`.

| Option | What it does |
|---|---|
| `<source> <session-id>` | Find a session by ID. Use `claude-code`, `codex`, or `opencode`. The source build also accepts `cursor` and `grok`. |
| `--path <file>` | Read a file directly. Supported formats include a Claude Code, Codex or Cursor transcript, a Grok `chat_history.jsonl`, or an OpenCode `storage/session/<scope>/<id>.json`. Nothing is persisted. |
| `--harness <harness>` | Specify the format for renamed transcripts. Burn infers it for standard paths. |
| `--store-db <path>` | relayhistory (ai-hist) database that resolves ids. |
| `--home <dir>` | Provider home searched for the session, instead of `$HOME`. |
| `--project <dir>` | Project whose instructions to price. Defaults to the session’s working directory. |
| `--pricing <models.dev.json>` | Overlay custom rates. |

| Example | Result |
|---|---|
| `burn analyze claude-code <session-id>` | Report for one Claude Code session from the local relayhistory store. |
| `burn analyze --harness claude-code --path ./transcript.jsonl` | Report for a transcript file, e.g. one copied out of a sandbox. |
| `burn --json analyze --harness codex --path ./rollout.jsonl` | The `burn.session-analysis.v1` document. |

The `burn.session-analysis.v1` document has one section per analysis —
`metrics` (the `burn.session-metrics.v1` totals), `activity`, `reasoning`,
`hotspots`, `overhead`, `subagents`, `flow`, `context`, `quality`,
`stopReasons` — each
either `{"status":"available","data":…}` or
`{"status":"unavailable","reason":…}`, plus `session` identity, `fidelity`,
and `findings`. Every finding carries a stable `code`, `severity`, an
`explanation` of what happened and why it costs tokens, `evidence` (turn ids,
tools, files), `impact` (tokens and USD), and a concrete `suggestion`.
Unpriced models report `costUsd: null`, never `$0`.

```text
findings (1)
  [info] Retry loop: Bash npm run build failed 4× in a row: 'npm ERR! code ENOENT'
         turns 0-3 · tools Bash · 790 tokens · $0.0016
         why  Turns 0-3 are 4 consecutive errored Bash calls with the same arguments. …
         fix  Stop after the first identical failure: read the error and change the arguments or approach. …
```

When a session records reasoning effort, `reasoning` shows tokens and
cost by level and activity. `changes` lists the turns where effort changed.
Codex uses the latest `turn_context` in the transcript.

- `high-effort-routine-work` flags three or more `high` or `xhigh` turns
  on routine tasks that account for at least a quarter of session spend.
  The reasoning tokens give an upper bound on potential savings.
- `reasoning-effort-change` shows tokens and cost at each effort level.

```text
effort  turns  tokens  reasoning  cost
low     2      2,400   200        $0.011
high    1      1,500   250        $0.010
```

### Analyzing sessions from another project

In 5.x, call `analyzeSession` from [Node.js](../packages/sdk-node/README.md)
or `analyze_session` from [Rust](#rust-sdk). If you already have
`relayburn_sdk::ai_hist` evidence, use `analyze_evidence` to avoid
reopening the session. MCP clients can call [`burn__analyzeSession`](#burn-mcp-server).

## `burn measure`

Use `measure` for totals from one known file, and `analyze` for explanations.
Neither requires an import. For Claude Code and Codex, pass the transcript.
For OpenCode, pass `storage/session/<scope>/<sessionId>.json` inside its
storage tree. Leave its message and part files in place. A missing file
or a session with no turns returns an error.

```bash
burn --json measure --harness codex --input /run/session.jsonl
```

The versioned `burn.session-metrics.v1` document includes the session and
harness, raw input/output/cache/reasoning token buckets, totals, and a
per-provider/model breakdown. Costs are integer USD micros. A cost is `null`
when any contributing turn is unpriced. Divide a known cost by 1,000,000
for USD.

On `main`, use `--harness cursor` with an agent transcript or `--harness grok` with
the session’s `chat_history.jsonl`. For Grok, keep `summary.json` and
`updates.jsonl` alongside the transcript when available. A direct file read
omits the installation-wide unified log. Use the store for full history.

Other supported values are `claude-code` (or `claude`), `codex` and
`opencode`. Use `--pricing <models.dev.json>` to overlay custom rates.

## `burn search`

In 5.x, search imported prompts, responses, and tool output. Search
requires [stored content](#local-data). Queries use SQLite FTS5 syntax, including quoted phrases, `OR`, and
prefix terms such as `mem*`.

| Option | What it does |
|---|---|
| `--session <id>` | Restrict matches to one session. |
| `--limit <n>` | Cap the number of ranked hits. Defaults to 25. |
| `--snippet` | Include highlighted content excerpts in human output. |
| `--json` | Emit the query, applied limit, truncation signal, session filter, and hits as JSON. |

In JSON, `truncated: true` means the returned hit count reached `limit`, so
more matches may exist.

On `main`, in SDK and JSON snippets, only matches use `<b>…</b>`. Source text uses
`&amp;`, `&lt;`, and `&gt;` for literal `&`, `<`, and `>`. To display plain text,
remove the match markers first, then decode those three entities once.
Human output preserves the original tags and bolds only matches when color
is enabled.

| Example | Result |
|---|---|
| `burn search '"out of memory"' --limit 5 --snippet` | Show up to five matching content records with highlighted excerpts. |
| `burn search 'permission AND denied' --session <uuid>` | Search within one session. |
| `burn search 'mem*' --json` | Emit ranked matches as machine-readable JSON. |

## `burn hotspots`

Run `burn hotspots` for costs by file, shell command, and subagent. Use
`burn hotspots --findings` to prioritize problems across sessions.

With `--project` or `--group-by project`, the static Claude output-limit
check uses the checkout root's `.claude/settings.json`. This gives sessions
run in different subdirectories one shared project setting. If the matching
Claude turns span multiple checkouts, Burn skips that static check.

| Option | What it does |
|---|---|
| `--since <range>` | Limit to a relative range or ISO timestamp. |
| `--project <path>` | Limit to a project. |
| `--session <id>` | Limit to a single session id. |
| `--workflow <id>` | Filter by a [workflow tag](#tag-sessions). |
| `--provider <csv>` | Restrict to providers (case-insensitive CSV — e.g. `anthropic,openai`). |
| `--context-output-ratio-threshold <ratio>` | Flag sessions at or above this many context tokens per output token. Defaults to 382. |
| `--context-output-min-tokens <n>` | Require this many context tokens for a ratio finding. Defaults to 1,000,000. |
| `--all` | Show every row instead of the top 10. |
| `--group-by <dim>` | Select `attribution`, `bash`, `bash-verb`, `file`, `subagent`, or `project`. Project grouping also works with `--patterns` and `--findings`. |
| `--patterns [csv]` | Run hotspot-pattern detectors instead of the attribution view. Pass without a value to enable every detector, or pass a CSV (e.g. `retry-loop,failure-run`). |
| `--findings` | Emit the unified findings table instead of the per-detector grouping. Implies `--patterns` if not already set. |
| `--rank-by <cost\|bytes>` | Rank per-tool tables by USD or raw output bytes. Defaults to `cost`. |
| `--ingest` | Import new sessions before querying. |
| `--explain-drift` | Reserved. Returns an unsupported error. |
| `--json` | Emit machine-readable output. |

| Example | Result |
|---|---|
| `burn hotspots --since 7d` | Top costly files, bash commands, and subagents for the week. |
| `burn hotspots --all --project .` | Full project hotspot list. |
| `burn hotspots --group-by bash-verb --since 7d` | Bash verbs ranked by cost. |
| `burn hotspots --group-by project --findings` | Findings for each project, ordered by project token usage. |
| `burn hotspots --session demo-session` | Restrict the standard attribution view to one session. |
| `burn hotspots --patterns retry-loop,failure-run` | Surface retry/failure hotspot findings only. |
| `burn hotspots --findings --since 7d` | Unified severity-ranked findings list across every detector. |
| `burn hotspots --provider anthropic` | Restrict attribution to Anthropic-served turns. |
| `burn hotspots --rank-by bytes` | Surface large tool outputs even when truncation kept their token count small. |

## `burn overhead`

Estimate the cost of instructions loaded into context. In 5.x, Burn follows
active user, ancestor, and project files, including `CLAUDE.md`,
`.claude/CLAUDE.md`, `CLAUDE.local.md`, and `AGENTS.md`. Run
`burn overhead trim` in a project with instruction files to preview suggested cuts.

| Option | What it does |
|---|---|
| `trim` | Print projected-savings diffs for high-cost headed sections. Burn does not modify files. |
| `deltas` | Attribute context growth between consecutive inferences to intervening prompts, tool results, reminders, and compactions. |
| `--project <path>` | Project to inspect. Defaults to the current directory. |
| `--since <range>` | Limit attribution to a time window. |
| `--kind <k>` | Limit to `claude-md` or `agents-md`. |
| `trim --top <n>` | Recommendations per file. Defaults to `3`. |
| `deltas --session <id>` | Limit context deltas to one session. |
| `deltas --top <n>` | Context-delta row cap. Defaults to `20`. |
| `deltas --min-delta <tokens>` | Hide smaller increases. Defaults to `1000`. Compactions always remain visible. |
| `deltas --owner <all\|main\|subagent>` | Choose which conversations to include. Defaults to `all`. |
| `deltas --explain` | Expand the intervening steps behind each delta. |
| `--json` | Emit machine-readable attribution for report mode or structured trim recommendations in `trim` mode. |

| Example | Result |
|---|---|
| `burn overhead` | Cost per instruction file and section. |
| `burn overhead --since 30d` | Overhead cost from the last 30 days. |
| `burn overhead --kind claude-md` | Claude instruction files only. |
| `burn overhead trim --top 3` | Top three trim recommendations per file. |
| `burn overhead trim --json` | Structured trim recommendations with projected savings and unified diffs. |
| `burn overhead deltas --top 10 --owner main` | Largest context-window increases in the main conversation. |

Burn attributes `CLAUDE.md` to Claude Code and `AGENTS.md` to Codex,
OpenCode, Cursor and Grok. Conditional Cursor rules and Grok prompt
context files are outside this estimate.

## `burn compare`

Use model IDs from `burn summary` to compare cost and outcomes on observed
work, grouped by activity. Different task mixes can affect the comparison.

| Option | What it does |
|---|---|
| `<model_a,model_b[,...]>` | Required comma-separated model list. At least two models. |
| `--since <range>` | Limit to a relative range or ISO timestamp. |
| `--project <path>` | Limit to a project. |
| `--session <id>` | Limit to one session. |
| `--workflow <id>` | Limit to turns folded with stamp `workflowId=<id>`. |
| `--agent <id>` | Limit to turns folded with stamp `agentId=<id>`. |
| `--provider <csv>` | Comma-separated effective providers (case-insensitive). |
| `--min-sample <n>` | Flag cells below the sample threshold. Defaults to `5`. |
| `--per <request\|turn>` | Compare per-request or per-task cost for Codex. Defaults to `request`. |
| `--fidelity <class>` | Minimum data quality. Choose `full`, `usage-only` (default), `aggregate-only`, `cost-only`, or `partial`. |
| `--include-partial` | Include every turn. Shorthand for `--fidelity partial`. |
| `--json` | Emit a stable JSON object. |
| `--csv` | Emit one row per model/activity pair. |
| `--bucket <duration>` | Emit a time series across `--since` instead of one comparison. |
| `--no-archive` | Compatibility flag. Has no effect. |

By default, `burn compare`, `burn summary`, and `burn sessions list` count each
model request in a Codex task. In `compare` and grouped `summary` reports,
`--per turn` counts each Codex task once. Other harnesses keep their usual
counts. `--min-sample` always counts stored turn records.

For task comparisons, the first visible segment sets the activity and time
bucket for the whole task. Each model that worked on it counts it once and
keeps its own spend. The overall task count includes that task only once.
Edits and retries across segments contribute a single outcome per model.
Summary time series still show spend when each segment was recorded.

Run `burn ingest` first if you need an up-to-date comparison.

| Example | Result |
|---|---|
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --since 30d` | Side-by-side activity table. |
| `burn compare claude-opus-4-7,claude-sonnet-4-6 --project . --json` | Project-scoped JSON comparison. |
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --fidelity full` | Compare only full-fidelity turns. |
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --include-partial` | Include lower-fidelity records too. |
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --since 7d --bucket 1d` | Daily comparison buckets for the last week. |

## `burn ingest`

Use `burn ingest` to update the ledger without running a report. In 5.x,
Burn syncs the relayhistory store, imports changed sessions and remembers
its position for the next run. Claude Code subagent usage rolls up to
the parent session. Codex subagent threads have their own session IDs.

On `main`, Cursor transcripts live under `~/.cursor/projects/<project>/agent-transcripts/`.
Grok CLI stores its sessions under `~/.grok/sessions/`. On upgrade, Burn
checks existing sessions from these sources even when the ledger already
has a sync watermark. It uses measured counters when present. A Grok
context-window snapshot alone cannot establish billed usage. Turns missing
usage or a model rate remain unpriced. Use `burn summary --by-provider`
to see the `cursor` and `xai` defaults. Explicit router prefixes take precedence.

GitHub Copilot CLI journals live in `~/.copilot/session-state/` or in
`$COPILOT_HOME/session-state/`. Copilot records output for individual calls and reports
per-model totals at shutdown. Until then, the report may omit input,
cache tokens, and output from calls without a model ID. Burn records
the balance at shutdown without counting the same output twice.

| Option | What it does |
|---|---|
| `--watch` | Keep ingesting in the foreground as sessions change. |
| `--interval <ms>` | Poll interval when filesystem events are off or unavailable. Defaults to `1000`. |
| `--quiet` | Suppress stderr progress spinner / breadcrumbs. One-shot mode still writes the final summary on stdout. |
| `--hook claude` | Read a [Claude Code hook](#claude-code-hooks) payload from stdin. |
| `--no-fsevents` | In watch mode, use polling instead of filesystem events. |

| Example | Result |
|---|---|
| `burn ingest` | Sync session history once and append what changed. |
| `burn ingest --watch` | Keep the ingest loop running. |
| `burn ingest --watch --no-fsevents` | Poll when filesystem events are unreliable. |
| `burn ingest --hook claude --quiet` | Claude Code hook path for orchestrators. |

### Claude Code hooks

To update at the end of a Claude Code turn, register
`burn ingest --hook claude --quiet` as a Stop hook. Use the project’s
`.claude/settings.json` or pass a settings file to Claude with
`--settings` for one run. Burn doesn’t install hooks automatically.

Claude sends JSON on stdin. With `session_id` and `transcript_path`,
Burn reads just that transcript. With only `session_id`, it runs a full
import. Invalid JSON and payloads without a string `session_id` are
ignored. Hook processing errors go to stderr without interrupting Claude.

## `burn mcp-server`

Run `burn ingest` first. For live reports, leave `burn ingest --watch`
running separately. Configure your MCP client to launch `burn` with the
argument `mcp-server`. Clients that use `mcpServers` accept this configuration.

```json
{
  "mcpServers": {
    "burn": { "command": "burn", "args": ["mcp-server"] }
  }
}
```

Ask the agent “Which tools cost the most this week?” The server exposes
read-only tools over standard input and output. For a custom Node server,
see [`@relayburn/mcp`](../packages/mcp/README.md).

| Option | What it does |
|---|---|
| `--session-id <uuid>` | Default session for session cost, summary, hotspots, and analysis. Clients can override it. |
| `--debug` | Emit protocol diagnostics to stderr. |

| Tool | What it returns |
|---|---|
| `burn__sessionCost` | Total USD, tokens, turns, and models for a session. |
| `burn__fingerprint` | Cheap change-detection fingerprint for the ledger or a session/project scope. |
| `burn__summary` | Token use and cost by tool and model, with optional session, project, time, and enrichment filters. |
| `burn__hotspots` | Attribution, grouped hotspots, or findings for expensive and repeated activity. |
| `burn__overhead` | Instruction-file token overhead and cost by file and section. |
| `burn__overheadTrim` | Ranked instruction-file trimming recommendations and projected savings. |
| `burn__compare` | Per-model, per-activity cost and outcome comparison. |
| `burn__analyzeSession` | Diagnose one session directly in 5.x. Supply `harness` and a path or session ID, or use the default ID. |

## `burn state`

Start with `burn state status` to check database paths, row counts, and
retention before rebuilding or deleting data.

**Back up both [ledger databases](#local-data) before any rebuild or
forced reset.** Every rebuild target deletes turns and content, even
`rebuild classify`. A forced reset also deletes stamps. The next import
can restore only sessions still available from the source. A stamp export
contains only tags.

| Subcommand or option | What it does |
|---|---|
| `burn state` or `burn state status` | Print status for indexes, content, classifier, and archive. |
| `--json` | Emit machine-readable output. |
| `fingerprint [--session <id> \| --project <path>]` | Print a low-cost change token for polling the ledger. |
| `rebuild index\|classify\|content\|archive\|all` | Drop derivable rows and stage the ledger for a fresh ingest. All targets use the same SQLite rebuild transaction. |
| `prune [--days <n\|forever>]` | Delete content rows older than the retention window. |
| `reset [--force] [--reingest] [--json]` | Preview or perform a wipe of derived events, stamps, content, and ingest cursors. Config, pricing overrides, and source harness logs remain. |

| Example | Result |
|---|---|
| `burn state` | Derived artifact status. |
| `burn state status --json` | Machine-readable status. |
| `burn state fingerprint --project .` | Project-scoped ledger change token. |
| `burn state rebuild classify` | Drop derivable rows so the next ingest applies current classifier rules. |
| `burn state prune --days 30` | Prune content older than 30 days. |

After a rebuild, run `burn ingest` to import available history again.

## `burn sessions`

`burn sessions list` prints recent sessions newest-first. The default window is
seven days and the default limit is 20 rows. Use `--project`, `--grep`,
`--since`, and `--limit` to adjust the list. Use `--json` for scripts. On `main`, the `tokens` column and JSON `totalTokens` field include
cached tokens and count reasoning tokens only once when the harness already
includes them in output tokens.

```bash
burn sessions list --since 30d --limit 10
burn sessions list --project . --json
```

Use a full session ID with `burn summary --session ID`, `burn hotspots --session ID`,
`burn overhead deltas --session ID`, or `burn flow --session ID`.

## `burn flow`

`burn flow --session <id>` emits a Mermaid inference-flow DAG to stdout. Use
`--output <path>` for SVG, `--json` for the graph payload, and `--max-turns`
to limit the graph to 50 turns by default. Set it to `0` for all turns. `--mermaid` forces
Mermaid on stdout even when `--output` also writes an SVG.

```bash
burn flow --session demo-session --json
```

## `burn stamps`

`burn stamps export` streams every enrichment stamp as JSONL. `--out <path>`
writes the same export to a file.

```bash
burn stamps export
```

## `burn update`

`burn update --check` reports whether a release is available without
installing it. Bare `burn update` installs the latest release through the
original package manager. Use `--force` to reinstall the latest version. Automatic launch checks are controlled by
`burn update toggle-auto-update --on` and
`burn update toggle-auto-update --off`.

```bash
burn update --check
burn update toggle-auto-update --off
```

## Local data

Burn stores usage and searchable session content in separate local SQLite
databases. **By default, imported content can include prompts, responses,
and tool output.** Set `RELAYBURN_CONTENT_STORE=off` before importing to
skip new text in `content.sqlite`. The events database still records tool
targets, including Bash commands that may contain secrets. Existing data,
agent logs, and the separate 5.x relayhistory store remain in place.

| Path or setting | Purpose |
|---|---|
| `~/.agentworkforce/burn/burn.sqlite` | Events, stamps, sessions, relationships, and archive metadata. |
| `~/.agentworkforce/burn/content.sqlite` | Prompt/response content and the FTS5 search index. |
| `~/.agentworkforce/burn/config.json` | Content-storage, retention, and report-staleness configuration (`staleness.thresholdHours`, default `24`). |
| `~/.agentworkforce/burn/pending-stamps/` | Temporary manifests used by launchers that do not expose a session ID before spawn. |
| `RELAYBURN_HOME` | Override the whole Burn data directory. |
| `RELAYBURN_SQLITE_PATH` | Override the events database path. |
| `RELAYBURN_CONTENT_PATH` | Override the content database path. |
| `RELAYBURN_CONTENT_STORE=full\|hash-only\|off` | Control content payload storage. Defaults to `full`. |
| `RELAYBURN_CONTENT_TTL_DAYS=<days\|forever>` | Age threshold for `burn state prune`. Defaults to 90 days from import. |
| `RELAYBURN_STALE_AFTER_HOURS=<n>` | Age after which reads warn that the ledger is stale. Defaults to `24`. Set `-1` to disable. |

Run `burn state prune` to delete expired content. Pruning is manual.
Use `burn state status` to check the active paths and retention settings.
In 5.x, set both `RELAYBURN_HOME` and `AI_HIST_DB` to keep the ledger
and the session store separate from another installation. SQLite may
create `-wal` and `-shm` files alongside each database.

| Session history setting | Purpose |
|---|---|
| `AI_HIST_DB` | 5.x session store. Defaults to `$XDG_DATA_HOME/ai-hist/ai-history.db` or `~/.local/share/ai-hist/ai-history.db`. |
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `COPILOT_HOME` | Custom agent directories in 5.x. |
| `OPENCODE_DB`, `OPENCODE_STORAGE_DIR` | OpenCode database file and legacy storage directory, respectively. |
| `GROK_HOME` | Grok CLI directory on `main`. |

Burn checks the npm registry or crates.io for updates at launch by default.
Run `burn update toggle-auto-update --off` to disable automatic checks.

## Pricing

Burn estimates USD from recorded usage and a bundled
[models.dev](https://models.dev) snapshot. Your subscription, discounts,
or provider rates can change what you pay. Missing prices can make totals
incomplete. `burn measure` returns `null` for an unknown cost.

Put `models.dev.json` beside the events database, normally
`~/.agentworkforce/burn/burn.sqlite`. If `RELAYBURN_SQLITE_PATH` points
to `/data/usage.sqlite`, use `/data/models.dev.json`. Rerun the report
to apply new rates without importing history again.

On `main`, Burn applies long-context rates per Codex request when the
breakdown accounts for the whole task. If only a multi-request total is
available, it uses the base rate and may underestimate cost. `--per turn`
changes how tasks are counted and leaves total spend unchanged.

## Packages

| If you want to… | Use |
| --- | --- |
| Run reports in a terminal | [`relayburn`](../packages/relayburn/README.md) on npm or `cargo install relayburn-cli --locked` |
| Query sessions from JavaScript or TypeScript | [`@relayburn/sdk`](../packages/sdk-node/README.md) |
| Query sessions from Rust | [`relayburn-sdk`](#rust-sdk) |
| Give an agent read-only tools | [`burn mcp-server`](#burn-mcp-server) or [`@relayburn/mcp`](../packages/mcp/README.md) |
| Track a workflow or agent across sessions | [Tag sessions](#tag-sessions) |

## Rust SDK

From an existing Cargo project, run `cargo add relayburn-sdk@4.1`.
Save this as `src/main.rs` and run `cargo run` to print cost by model.

```rust
use relayburn_sdk::{ingest, summary};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    ingest(Default::default())?;
    let report = summary(Default::default())?;
    for row in report.by_model {
        println!("{}: {} tokens, ${:.4}", row.model, row.tokens, row.cost);
    }
    Ok(())
}
```

These calls are synchronous. If another process updates the ledger, skip
`ingest`. For repeated queries, open a handle with `Ledger::open` and
call `handle.summary(...)`. See the [4.1 API](https://docs.rs/relayburn-sdk/4.1.0/relayburn_sdk/)
and [5.x migration notes](migrating-to-5.md#embedders).

## Tag sessions

Launchers can add metadata that session logs omit. When the session ID
is unknown, call `writePendingStamp` **before** starting the agent in the
same working directory.

```js
import { writePendingStamp } from '@relayburn/sdk'

await writePendingStamp({
  harness: 'codex',
  cwd: process.cwd(),
  enrichment: { workflowId: 'release', persona: 'reviewer' },
})
```

Start the agent, then run `burn ingest`. Burn matches the pending tags
using the agent type, working directory, and session file modification time.
Use `burn summary --workflow release` to filter the report or `burn summary --group-by-tag persona` to compare roles.

If you know the session ID, use `writeStamp({ sessionId, enrichment })`.
Rust callers can target a session, message, or range with `StampSelector`.
Use `burn stamps export` to back up the tags.

## Development

Use Node.js 22+, [the pinned pnpm version](../package.json), and
[the repository Rust toolchain](../rust-toolchain.toml). From the root,
build the native binding and enable the CLI snapshots and Node tests.

```sh
pnpm install
cargo build --locked -p relayburn-cli
pnpm run build:napi:debug
BURN_GOLDEN=1 RELAYBURN_SDK_NAPI_BUILT=1 pnpm run verify
pnpm run test:bundle
```

`pnpm run verify` checks Rust formatting and lints, runs Rust tests,
builds the workspace packages, and runs Node tests. The bundle smoke
test and [quality benchmark](#quality-benchmark) run separately.

To refresh bundled model rates, run `pnpm run pricing:update` and
review the diff. The weekly pricing workflow also proposes updates.

### Quality benchmark

The [quality workflow](../.github/workflows/quality.yml) runs
[rust-oleum](https://github.com/AgentWorkforce/rust-oleum) against
[the repository baseline](../rust-oleum.toml). New violations and
regressions fail CI. For Rust changes, CI also checks that tests catch
mutations on changed lines.

Install `cargo-llvm-cov` and the pinned `RUST_OLEUM_VERSION` from the
workflow. Include the golden CLI tests and Clippy diagnostics to match CI.

```sh
rustup component add llvm-tools-preview
cargo install --locked cargo-llvm-cov
cargo install --locked rust-oleum --version 0.4.0
BURN_GOLDEN=1 cargo llvm-cov --workspace --exclude relayburn-sdk-node --lcov --output-path lcov.info
scripts/quality-clippy.sh > clippy-log.json
rust-oleum --coverage lcov.info --clippy-log clippy-log.json
```

Refactor violations before changing the baseline. After an improvement,
rerun the last command with `--tighten` to lower existing ceilings.
Reserve `--write-baseline` for a newly tracked metric. Disclose any new
or raised ceiling in the PR description.

## License

[Apache 2.0](../LICENSE) · Copyright 2026 Agent Workforce Incorporated
