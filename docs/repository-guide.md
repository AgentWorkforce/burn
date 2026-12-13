![relayburn](../burn-readme-banner.png)

Understand how you're spending tokens in agent CLIs. Burn reads Claude Code,
Codex, OpenCode, GitHub Copilot CLI, Cursor and Grok CLI sessions through
[relayhistory](https://github.com/AgentWorkforce/relayhistory) into a local
ledger, then shows cost by model, provider, tool, file, workflow, agent,
session, and overhead file. Subagent spend is billed to the session that
spawned it.

## Quick Start

```bash
npm i -g relayburn
burn summary
```

The first run creates the relayhistory session store
(`~/.local/share/ai-hist/ai-history.db`, or `$AI_HIST_DB`) and syncs every
session on the machine into it; later runs pick up only what changed. The
`ai-hist` CLI is not required. Burn's own ledger lives under
`~/.agentworkforce/burn/`; set `RELAYBURN_HOME` to use a different location.
Upgrading from 4.x: see [docs/migrating-to-5.md](migrating-to-5.md).


## Commands

| Command | Use it to |
|---|---|
| [`burn analyze`](#burn-analyze) | Diagnose one session's token spend, with explained findings, without a ledger. |
| [`burn measure`](#burn-measure) | Turn one explicit session source into Cloud-ready token and cost metrics. |
| [`burn summary`](#burn-summary) | See total usage and cost by model or provider. |
| [`burn search`](#burn-search) | Search ingested session content with SQLite FTS5. |
| [`burn hotspots`](#burn-hotspots) | Find expensive files, commands, and subagents. |
| [`burn overhead`](#burn-overhead) | Attribute cached prompt cost to `CLAUDE.md`, `.claude/CLAUDE.md`, and `AGENTS.md`. |
| [`burn compare`](#burn-compare) | Compare observed model performance by activity: cost per turn, one-shot rate, and sample size. |
| [`burn state`](#burn-state) | Inspect, fingerprint, rebuild, prune, or reset local ledger state. |
| [`burn sessions`](#burn-sessions) | Find recent session IDs for drill-down queries. |
| [`burn flow`](#burn-flow) | Render a session's inference and subagent flow as Mermaid, SVG, or JSON. |
| [`burn stamps`](#burn-stamps) | Export enrichment stamps as JSONL. |
| [`burn ingest`](#burn-ingest) | Sync session history and append new turns, once, live, or from a hook. |
| [`burn mcp-server`](#burn-mcp-server) | Expose read-only cost queries to an agent through stdio MCP. |
| [`burn update`](#burn-update) | Check for releases, install an update, or configure automatic checks. |

Every command accepts `--json` for machine-readable output and `--no-color`
to disable ANSI styling. Ledger-backed commands also accept `--ledger-path
<path>`; `burn analyze` and `burn measure` intentionally ignore ledger
configuration.

## `burn summary`

Use `burn summary` when you want the fast answer: how many turns ran, how many
tokens they used, and what they cost.

| Option | What it does |
|---|---|
| `--since <range>` | Limit to a relative range like `24h`, `7d`, or `4w`, or an ISO timestamp. |
| `--project <path>` | Limit to a project path or git-canonical project key. |
| `--session <id>` | Limit to one session. |
| `--workflow <id>` | Limit to turns folded under a `workflowId` enrichment stamp. |
| `--tag k=v` | Filter by folded enrichment tag. Repeatable; all tags must match. |
| `--group-by-tag <key>` | Group totals by a folded enrichment tag value. |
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
| `--ingest` | Run one ingest sweep before querying. |
| `--no-archive` | Accepted for CLI parity; it is a no-op because the Rust SDK is SQLite-native. |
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

In grouped summary JSON, `requests` counts model calls and `turnRecords`
counts stored turns. A Codex task can make several requests. Use `--per turn`
to count each task once in CLI `turns` (SDK `turnCount`) and the row totals. The `totalTokens`
and cost totals stay the same. The `costPerRequest` field always uses the
request count and is null when pricing is incomplete or there are no requests.
If an idle Codex task resumes, its first segment in the selected window counts
as a task. Each segment keeps its spend in its own time bucket.

When turns in scope recorded a reasoning effort, the grouped summary adds a
`reasoning effort` table (turns, tokens, reasoning tokens, cost per level;
JSON `reasoningEfforts`).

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

Use `burn analyze` to run every burn analyzer over one session and get back a
diagnosis: where the tokens went and why. It needs no ledger and no ingest —
the session is read through relayhistory, either looked up by id or read
straight from a transcript file.

| Option | What it does |
|---|---|
| `<source> <session-id>` | Look the session up by id (`claude`, `codex`, `opencode`, `cursor` or `grok`), discovering that harness's sessions on demand. |
| `--path <file>` | Analyze a session artifact instead: a Claude Code, Codex or Cursor transcript, a Grok `chat_history.jsonl`, or an OpenCode `storage/session/<scope>/<id>.json`. Nothing is persisted. |
| `--harness <harness>` | Format of `--path`; inferred for standard paths. Use an explicit harness for renamed transcripts. |
| `--store-db <path>` | relayhistory (ai-hist) database that resolves ids. |
| `--home <dir>` | Provider home searched for the session, instead of `$HOME`. |
| `--project <dir>` | Project whose instruction files to price; defaults to the session's working directory. |
| `--pricing <models.dev.json>` | Overlay custom rates. |

| Example | Result |
|---|---|
| `burn analyze claude <session-id>` | Report for one Claude Code session from the local relayhistory store. |
| `burn analyze --path ./transcript.jsonl` | Report for a transcript file, e.g. one copied out of a sandbox. |
| `burn --json analyze --path rollout-….jsonl` | The `burn.session-analysis.v1` document. |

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

`reasoning` groups the turns by the reasoning effort the harness recorded:
per level, `turns`, `tokens`, `reasoningTokens`, `costUsd`,
`reasoningCostUsd` (what the reasoning tokens alone cost) and the same spend
per `activities` category, plus `changes` — the turns whose effort differs
from the previous turn's. Codex records effort in its `turn_context`; a turn
runs under the latest one in rollout order. Sessions whose turns record no
effort report the section unavailable. Two findings read it:
`high-effort-routine-work` (three or more `high`/`xhigh` turns on git, build,
dependency, formatting, exploration, conversation or delegation work carrying
at least a quarter of the session's spend; impact is their reasoning tokens,
the most a lower effort could save) and `reasoning-effort-change` (where
effort changed, with per-turn tokens and cost at each level).

```text
effort  turns  tokens  reasoning  cost
low     2      2,400   200        $0.011
high    1      1,500   250        $0.010
```

### Analyzing sessions from another project

The same analysis is a function call from Rust, Node, an MCP client, or a
shell:

```rust
use relayburn_sdk::{analyze_session, AnalyzeSessionOptions, Harness, SessionLocator};

let analysis = analyze_session(AnalyzeSessionOptions::new(SessionLocator::Path {
    harness: Harness::ClaudeCode,
    path: "/runs/42/session.jsonl".into(),
}))?;
for finding in &analysis.findings {
    println!("{} {:?}: {}", finding.code, finding.impact.cost_usd, finding.suggestion);
}
```

```js
import { analyzeSession } from '@relayburn/sdk';

const analysis = await analyzeSession({ harness: 'codex', sessionId: 'sess_123' });
const worst = analysis.findings[0];
```

```bash
burn --json analyze --path /runs/42/session.jsonl | jq '.findings[] | {code, suggestion}'
```

Rust embedders that already hold relayhistory evidence (`relayburn_sdk::ai_hist`,
re-exported so the types match the ai-hist release burn builds against) call `analyze_evidence` instead. MCP clients use
the `burn__analyzeSession` tool of `burn mcp-server`.

## `burn measure`

Use `burn measure` in a sandbox or runner when the caller already knows the
one session it wants to report. It does not scan for sessions, create a ledger,
or run discovery. Claude Code and Codex inputs are transcript files. OpenCode
inputs are the selected `storage/session/<scope>/<sessionId>.json` file inside
a complete OpenCode storage tree; Burn reads only that session's
`message/<sessionId>` and referenced `part/<messageId>` records. Missing or
zero-turn inputs fail closed instead of reporting valid-looking zero usage.

```bash
burn --json measure --harness codex --input /run/session.jsonl
```

The versioned `burn.session-metrics.v1` document includes the session and
harness, raw input/output/cache/reasoning token buckets, totals, and a
per-provider/model breakdown. Costs are integer USD micros. A cost is `null`
when any contributing turn is unpriced, so consumers such as Cloud never
mistake unknown spend for free usage.

Use `--harness cursor` with an agent transcript or `--harness grok` with
the session’s `chat_history.jsonl`. For Grok, keep `summary.json` and
`updates.jsonl` alongside the transcript when available. A direct file read
omits the installation-wide unified log. Use the store for full history.

Other supported values are `claude-code` (or `claude`), `codex` and
`opencode`. Use `--pricing <models.dev.json>` to overlay custom rates.

## `burn search`

Use `burn search` to find text across ingested prompts, responses, and tool
content. Queries use SQLite FTS5 syntax, including quoted phrases, `OR`, and
prefix terms such as `mem*`.

| Option | What it does |
|---|---|
| `--session <id>` | Restrict matches to one session. |
| `--limit <n>` | Cap the number of ranked hits. Defaults to 25. |
| `--snippet` | Include highlighted content excerpts in human output. |
| `--json` | Emit the query, applied limit, truncation signal, session filter, and hits as JSON. |

In JSON, `truncated: true` means the returned hit count reached `limit`, so
more matches may exist; it does not guarantee that results were omitted.

In SDK and JSON snippets, only matches use `<b>…</b>`. Source text uses
`&amp;`, `&lt;`, and `&gt;` for literal `&`, `<`, and `>`. To display plain text,
remove the match markers first, then decode those three entities once.
Human output preserves the original tags and bolds only matches when color
is enabled.

| Example | Result |
|---|---|
| `burn search 'out of memory' --limit 5 --snippet` | Show up to five matching content records with highlighted excerpts. |
| `burn search 'permission AND denied' --session <uuid>` | Search within one session. |
| `burn search 'mem*' --json` | Emit ranked matches as machine-readable JSON. |

## `burn hotspots`

Use `burn hotspots` when you want to know what made a session or time window
expensive. The default view attributes spend to files, bash commands, and
subagents.

With `--project` or `--group-by project`, the static Claude output-limit
check uses the checkout root's `.claude/settings.json`. This gives sessions
run in different subdirectories one shared project setting. If the matching
Claude turns span multiple checkouts, Burn skips that static check.

| Option | What it does |
|---|---|
| `--since <range>` | Limit to a relative range or ISO timestamp. |
| `--project <path>` | Limit to a project. |
| `--session <id>` | Limit to a single session id. |
| `--workflow <id>` | Limit to turns folded under a `workflowId` enrichment stamp. |
| `--provider <csv>` | Restrict to providers (case-insensitive CSV — e.g. `anthropic,openai`). |
| `--all` | Show every row instead of the top 10. |
| `--group-by <dim>` | Select `attribution`, `bash`, `bash-verb`, `file`, `subagent`, or `project`. Project grouping also works with `--patterns` and `--findings`. |
| `--patterns [csv]` | Run hotspot-pattern detectors instead of the attribution view. Pass without a value to enable every detector, or pass a CSV (e.g. `retry-loop,failure-run`). |
| `--findings` | Emit the unified findings table instead of the per-detector grouping. Implies `--patterns` if not already set. |
| `--rank-by <cost\|bytes>` | Rank per-tool tables by USD or raw output bytes. Default: `cost`. |
| `--ingest` | Run one ingest sweep before querying. |
| `--explain-drift` | Reserved for relationship-drift analysis; currently exits with a directed unsupported message. |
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

Use `burn overhead` when you want to know how much standing instruction files
cost. Burn discovers `CLAUDE.md`, `.claude/CLAUDE.md`, and `AGENTS.md`, then
attributes cached prompt cost to files and headed sections.

| Option | What it does |
|---|---|
| `trim` | Print projected-savings diffs for high-cost headed sections. Burn does not modify files. |
| `deltas` | Attribute context growth between consecutive inferences to intervening prompts, tool results, reminders, and compactions. |
| `--project <path>` | Project to inspect. Defaults to the current directory. |
| `--since <range>` | Limit attribution to a time window. |
| `--kind <k>` | Limit to `claude-md` or `agents-md`. |
| `trim --top <n>` | Recommendations per file. Default: `3`. |
| `deltas --session <id>` | Limit context deltas to one session. |
| `deltas --top <n>` | Context-delta row cap. Default: `20`. |
| `deltas --min-delta <tokens>` | Hide smaller increases. Default: `1000`; compactions always remain visible. |
| `deltas --owner <all\|main\|subagent>` | Select inference rails. Default: `all`. |
| `deltas --explain` | Expand the intervening steps behind each delta. |
| `--json` | Emit machine-readable attribution for report mode or structured trim recommendations in `trim` mode. |

| Example | Result |
|---|---|
| `burn overhead` | Cost per overhead file and section. |
| `burn overhead --since 30d` | Overhead cost from the last 30 days. |
| `burn overhead --kind claude-md` | Claude instruction files only. |
| `burn overhead trim --top 3` | Top three trim recommendations per file. |
| `burn overhead trim --json` | Structured trim recommendations with projected savings and unified diffs. |
| `burn overhead deltas --top 10 --owner main` | Largest context-window increases on the main conversation rail. |

Burn attributes `CLAUDE.md` to Claude Code and `AGENTS.md` to Codex,
OpenCode, Cursor and Grok. Conditional Cursor rules and Grok prompt
context files are outside this estimate.

## `burn compare`

Use `burn compare` when you want evidence for model choice. It compares models
on the work you actually ran, grouped by activity such as coding, debugging,
testing, review, exploration, docs, and refactoring.

| Option | What it does |
|---|---|
| `<model_a,model_b[,...]>` | Required comma-separated model list. At least two models. |
| `--since <range>` | Limit to a relative range or ISO timestamp. |
| `--project <path>` | Limit to a project. |
| `--session <id>` | Limit to one session. |
| `--workflow <id>` | Limit to turns folded with stamp `workflowId=<id>`. |
| `--agent <id>` | Limit to turns folded with stamp `agentId=<id>`. |
| `--provider <csv>` | Comma-separated effective providers (case-insensitive). |
| `--min-sample <n>` | Flag cells below the sample threshold. Default: `5`. |
| `--per <request\|turn>` | Compare per-request or per-task cost for Codex. Defaults to `request`. |
| `--fidelity <class>` | Minimum data quality: `full`, `usage-only`, `aggregate-only`, `cost-only`, or `partial`. |
| `--include-partial` | Include every turn. Shorthand for `--fidelity partial`. |
| `--json` | Emit a stable JSON object. |
| `--csv` | Emit one row per model/activity pair. |
| `--bucket <duration>` | Emit a time series across `--since` instead of one comparison. |
| `--no-archive` | Accepted for CLI parity; it is a no-op because the Rust SDK is SQLite-native. |

By default, `burn compare`, `burn summary`, and `burn sessions list` count each
model request in a Codex task. In `compare` and grouped `summary` reports,
`--per turn` counts each Codex task once. Other harnesses keep their usual
counts. `--min-sample` always counts stored turn records.

For task comparisons, the first visible segment sets the activity and time
bucket for the whole task. Each model that worked on it counts it once and
keeps its own spend. The overall task count includes that task only once.
Edits and retries across segments contribute a single outcome per model.
Summary time series still show spend when each segment was recorded.

`burn compare` reads the ledger as-is — it does not run an ingest sweep first.
Run `burn ingest && burn compare claude-sonnet-4-6,claude-haiku-4-5 --since
30d` (or keep `burn ingest --watch` running) when you need the freshest data.

| Example | Result |
|---|---|
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --since 30d` | Side-by-side activity table. |
| `burn compare claude-opus-4-7,claude-sonnet-4-6 --project . --json` | Project-scoped JSON comparison. |
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --fidelity full` | Compare only full-fidelity turns. |
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --include-partial` | Include lower-fidelity records too. |
| `burn compare claude-sonnet-4-6,claude-haiku-4-5 --since 7d --bucket 1d` | Daily comparison buckets for the last week. |

Run `burn summary` to discover model IDs present in your ledger.

## `burn ingest`

`burn ingest` syncs the relayhistory store (Claude Code, Codex, OpenCode,
GitHub Copilot CLI, Cursor and Grok CLI sessions) and appends every session it changed since the
ledger's last ingest. Reporting commands that refresh the ledger run the same
step.

Cursor transcripts live under `~/.cursor/projects/<project>/agent-transcripts/`.
Grok CLI stores its sessions under `~/.grok/sessions/`. On upgrade, Burn
checks existing sessions from these sources even when the ledger already
has a sync watermark. It uses measured counters when present. A Grok
context-window snapshot alone cannot establish billed usage. Turns missing
usage or a model rate remain unpriced. Use `--by-provider` with `burn summary`
to see the `cursor` and `xai` defaults. Explicit router prefixes take precedence.

GitHub Copilot CLI needs no setup: its session journals under
`~/.copilot/session-state/` (or `$COPILOT_HOME`) are read retroactively. Copilot
records output tokens per model call but input and cache tokens only as
per-model running totals when a session shuts down, so each `copilot-cli` turn
carries its output tokens and each shutdown adds one `per-session-aggregate`
turn per model with the input, cache, and remaining output it accounts for. A
model call that names no model bills nothing itself ($0); the shutdown's
per-model aggregates carry its output, so every token is billed once under a
known model. A session that has not shut down yet shows the output tokens of
the model calls that name their model.

| Option | What it does |
|---|---|
| `--watch` | Keep ingesting in the foreground as sessions change. |
| `--interval <ms>` | Poll interval when filesystem events are off or unavailable. Default: `1000`. |
| `--quiet` | Suppress stderr progress spinner / breadcrumbs. One-shot mode still writes the final summary on stdout. |
| `--hook claude` | Read one Claude Code hook payload from stdin and ingest its single transcript via the SDK fast-path. |
| `--no-fsevents` | In watch mode, use polling instead of filesystem events. |

| Example | Result |
|---|---|
| `burn ingest` | Sync session history once and append what changed. |
| `burn ingest --watch` | Keep the ingest loop running. |
| `burn ingest --watch --no-fsevents` | Poll when filesystem events are unreliable. |
| `burn ingest --hook claude --quiet` | Claude Code hook path for orchestrators. |

## `burn mcp-server`

Use `burn mcp-server` when an agent should query its own spend mid-session via
MCP. The server is stdio-only and read-only.

| Option | What it does |
|---|---|
| `--session-id <uuid>` | Default session ID used by session cost, summary, and hotspots when the caller omits one. |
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
| `burn__analyzeSession` | The ledger-less `burn.session-analysis.v1` diagnosis of one session (defaults to the registered session). |

| Example | Result |
|---|---|
| `burn mcp-server --session-id <uuid>` | Start a stdio server whose session cost, summary, and hotspots tools default to that session. |
| `burn mcp-server` | Start an unscoped stdio server; callers can pass filters explicitly, while overhead and compare remain cross-session by design. |

## `burn state`

Use `burn state` when reports look stale or you want to inspect or rebuild
derived storage. Burn stores events and stamps in `burn.sqlite`, and
content/search data in `content.sqlite`.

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

Follow any `state rebuild` command with `burn ingest` to repopulate derived
tables from the relayhistory store. Before a forced reset, back up
enrichment with `burn stamps export`; ingest cannot reconstruct stamps from
harness logs.

## `burn sessions`

`burn sessions list` prints recent sessions newest-first. The default window is
seven days and the default limit is 20 rows. Use `--project`, `--grep`,
`--since`, and `--limit` to narrow or widen the list; `--json` returns the same
records for scripts. The `tokens` column and JSON `totalTokens` field include
cached tokens and count reasoning tokens only once when the harness already
includes them in output tokens.

```bash
burn sessions list --since 30d --limit 10
burn sessions list --project . --json
```

The full session IDs copy directly into `summary --session`, `hotspots
--session`, `overhead deltas --session`, and `flow --session`.

## `burn flow`

`burn flow --session <id>` emits a Mermaid inference-flow DAG to stdout. Use
`--output <path>` for SVG, `--json` for the graph payload, and `--max-turns`
to cap wide sessions (default: 50; `0` disables the cap). `--mermaid` forces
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
package manager that installed Burn; `--force` reinstalls the latest release
when already current. Automatic launch checks are controlled by
`burn update toggle-auto-update --on` and
`burn update toggle-auto-update --off`.

```bash
burn update --check
burn update toggle-auto-update --off
```

## Local Data

Burn keeps its 2.x ledger in two SQLite databases. Both use WAL mode, so
reporting readers can run while ingest writes. `burn.sqlite` is the event and
metadata database; `content.sqlite` separates larger prompt, response, and
search content from the compact analytical rows.

| Path or setting | Purpose |
|---|---|
| `~/.agentworkforce/burn/burn.sqlite` | Events, stamps, sessions, relationships, and archive metadata. |
| `~/.agentworkforce/burn/content.sqlite` | Prompt/response content and the FTS5 search index. |
| `~/.agentworkforce/burn/config.json` | Content-storage, retention, and report-staleness configuration (`staleness.thresholdHours`; default `24`). |
| `~/.agentworkforce/burn/pending-stamps/` | Temporary manifests used by launchers that do not expose a session ID before spawn. |
| `RELAYBURN_HOME` | Override the whole Burn data directory. |
| `RELAYBURN_SQLITE_PATH` | Override the events database path. |
| `RELAYBURN_CONTENT_PATH` | Override the content database path. |
| `RELAYBURN_CONTENT_STORE=full\|hash-only\|off` | Control content payload storage. Default: `full`. |
| `RELAYBURN_CONTENT_TTL_DAYS=<days\|forever>` | Content retention. Default: `90`. |
| `RELAYBURN_STALE_AFTER_HOURS=<n>` | Age after which reads warn that the ledger is stale. Default: `24`; set `-1` to disable. |

`RELAYBURN_HOME` relocates the complete layout. The two per-database overrides
can place event and content data on different volumes. SQLite may create
`-wal` and `-shm` files beside each open database; they are part of normal WAL
operation.

The relayhistory store is the upstream input for ingest; the ledger records
how far it has read the store's change feed. `burn state status` shows
database paths, row counts, schema metadata, and resolved retention. `burn
state rebuild ...` clears derivable tables so the next ingest rebuilds every
session from the store, `burn state prune` applies content retention, and
`burn state reset` previews or performs a full derived-state wipe.

| Session history setting | Purpose |
|---|---|
| `AI_HIST_DB` | relayhistory database burn reads sessions from. Default: `~/.local/share/ai-hist/ai-history.db`. |
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `OPENCODE_DB` | Harness store locations, as relayhistory resolves them. |

## Packages

| Package | Purpose |
|---|---|
| `relayburn` | npm install wrapper that resolves the prebuilt Rust `burn` binary from `@relayburn/cli-<platform>` optional dependencies. |
| `@relayburn/sdk` | Node facade over the Rust SDK, resolved through `@relayburn/sdk-<platform>` optional dependencies. |
| `@relayburn/cli-<platform>` | Prebuilt `burn` binary packages for supported OS/CPU targets. |
| `@relayburn/sdk-<platform>` | Prebuilt napi-rs packages for supported OS/CPU targets. |
| `relayburn-sdk` | Rust crate with the embedding API and internal reader/ledger/analyze/ingest modules; sessions come from the `ai-hist` crate. |
| `relayburn-cli` | Rust crate that produces the `burn` binary. |

## Development

Run `pnpm run verify` to run every check CI runs.

```bash
pnpm install
cargo build --workspace
cargo test --workspace
pnpm run test
pnpm run build:napi
```

The npm workspace contains the Node SDK facade, the `relayburn` install
wrapper, and the platform package manifests used by release automation.

### Quality benchmark

The Quality CI workflow runs [rust-oleum](https://github.com/AgentWorkforce/rust-oleum)
(our own OSS code-quality ratchet, extracted from this repo) against
`rust-oleum.toml` at the repo root: targets for complexity, Halstead
difficulty, lines per file, coverage, CRAP, dead/redundant code, unsafe
blocks, panic calls (bare and explained), lint suppressions (item- and
file-level), public-API shape (`Rc`/`Arc`/`Box` in signatures, `get_`
getters, public error types without an `Error` impl), denied warning groups,
and rust-oleum's default `[lint_groups]`, plus a grandfathered `[baseline]` of
existing violations. CI fails on new violations or regressions beyond a
grandfathered ceiling; PRs additionally get `cargo-mutants` run over their
diff (target: zero surviving mutants in changed lines).

CI pins the crate version in `.github/workflows/quality.yml`
(`RUST_OLEUM_VERSION`); install the same one locally. The gate reports
coverage, CRAP, dead and redundant code only when it is handed the same
inputs CI produces, so reproduce them before believing a local pass:

```bash
cargo install --locked rust-oleum --version 0.4.0
# BURN_GOLDEN=1 is what CI sets: without it golden_diff_against_cli_snapshots
# (crates/relayburn-cli/tests/golden.rs) returns early, so a local run skips
# the CLI snapshot diffs CI enforces.
BURN_GOLDEN=1 cargo llvm-cov --workspace --exclude relayburn-sdk-node --lcov --output-path lcov.info
scripts/quality-clippy.sh > clippy-log.json

rust-oleum                              # report + gate (source metrics only)
rust-oleum --coverage lcov.info        # + coverage/CRAP
rust-oleum --coverage lcov.info --clippy-log clippy-log.json   # what CI runs
rust-oleum --coverage lcov.info --clippy-log clippy-log.json --tighten
```

`[baseline]` only shrinks. When your PR trips the gate, prefer refactoring
under the target over adding baseline entries. If you refactor a
grandfathered offender, run `--tighten` (with the same inputs) so the gain is
locked in: it drops entries that now meet the target and lowers loose
ceilings to today's values, and it never grandfathers a new violation.
`--write-baseline` instead prints a fresh section to stdout; use it only when
a metric starts being measured and everything it finds has to be
grandfathered at once. Never raise a ceiling or add a new entry without
calling it out in the PR description.

## Pricing

Burn ships with a vendored [models.dev](https://models.dev) pricing snapshot.
Refresh it with:

```bash
pnpm run pricing:update
```

The weekly `Update models.dev pricing` workflow runs the same command and opens
or updates a review PR when the snapshot changes. Before opening the PR, it
checks the upstream payload for regressions and runs the Rust SDK test suite.

User overrides live at `$RELAYBURN_HOME/models.dev.json` and take precedence at
lookup time.

Long-context rates apply to individual model requests. A Codex task may
span many requests. When the recorded requests account for all of the
task's usage, Burn prices each request and adds the results. If the
breakdown is missing or inconsistent, Burn uses the base rate for that
multi-request task. The estimate can then be low if a request actually
crossed a pricing threshold. Changing `--per` changes the denominator
without changing the bill.

## What this is for

Agent spend happens in a blind spot. You can see a daily dollar total, and
maybe a breakdown by model. You cannot see which tool call, file, subagent, or
workflow step drove the cost. Burn makes that question answerable.

The deeper question burn is built around is:

> **Would the same work cost less with a different model, harness, or tool
> choice - in dollars or token usage?**

You cannot answer that from aggregate spend. It requires attribution at the
level of the actual work: this Read cost $0.47 because it added 8,200 tokens to
context that rode in every one of the next 23 turns' cache-reads. Once spend is
visible at that grain, the choice between Opus and Haiku, between Claude Code
and another harness, or between letting an agent re-read a file and passing it
a cached summary, becomes a decision you can reason about instead of a guess.

Three concrete questions follow:

1. **How much did I spend?** - per agent, workflow, session, model, and tool call.
2. **Why was it spent?** - tool calls, files, subagents, cache-hit vs fresh input, and persistence.
3. **Where can I save?** - redundant reads, bloated context prefixes, retry loops, and model choices that cost more than they needed to.

Burn is local-first. Data lives in SQLite databases on your machine. The
on-launch update check is enabled by default and sends a GET request to the npm
registry or crates.io, depending on the install channel. Disable it with
`burn update toggle-auto-update --off`. Pricing is looked up at query time from
a vendored snapshot, so
rate corrections never require rewriting the ledger.

## What burn is not

- Not a dashboard or a product with a UI of its own.
- Not an automatic optimizer. It surfaces the choices; you decide.
- Not a leaderboard or a social service.

## Composability: how burn plugs into a spawner

Burn is designed to be called by whatever code spawns agent sessions. If you
control the spawn, you know things the session log never records on its own:
the workflow this session is part of, the persona it is running as, the agent
ID, and the tier. Burn accepts that context, attaches it to the session, and
makes it queryable later alongside the usage data from the session log.

The primitive is **stamping**: attach metadata to a session by ID, before or
after any turns have been recorded. Launchers that do not know the session ID
before spawn should call `@relayburn/sdk` `writePendingStamp()` before
starting the agent, then run `burn ingest` / `ingest()` to fold the tags onto
the discovered turns. Direct Rust embedders with an exact session ID can use
`relayburn_sdk::Stamp` and `relayburn_sdk::StampSelector` against a
`LedgerHandle`.

Stamp selectors:

- `{ sessionId }` - all turns in a session.
- `{ messageId }` - exactly one turn.
- `{ sessionId, range: { fromTs, toTs } }` - a time window, such as a single workflow step within a long-lived session.

Enrichment values are plain strings (`Record<string, string>`). Burn does not
care what keys you use. Typical keys: `agentId`, `parentAgentId`,
`workflowId`, `stepId`, `persona`, `tier`, `harness`, `userLabel`.

This is the composability surface. Burn stays small; the spawner owns the
context and decides what to attach.

### Spawner-integrated ingest

The recommended launcher integration is the Node SDK pending-stamp primitive:

```js
import { writePendingStamp } from "@relayburn/sdk";

await writePendingStamp({
  harness: "codex",
  cwd: process.cwd(),
  enrichment: {
    persona: "code-reviewer",
    personaTier: "senior",
    agentworkforce: "1",
  },
});
```

Then spawn the harness normally and let `burn ingest` or `ingest()` pick the
session up. Claude launchers can either preallocate `--session-id` and
write an exact session stamp from Rust, or use `writePendingStamp({ harness:
"claude", ... })` when the final session ID is not available before spawn.

Codex and OpenCode do not expose a pre-spawn session ID. `writePendingStamp()`
writes a pending-stamp manifest under `$RELAYBURN_HOME/pending-stamps/` before
the launcher spawns the agent. Ingest resolves the manifest against the first
matching session file before the first turn is appended. Claude launchers can
use the same pending-stamp path when the final session ID is not available
before spawn. Abandoned pending manifests are cleaned up after 24 hours.

For passive ingest, run:

```bash
burn ingest
burn ingest --watch --interval 1000
```

`burn ingest` syncs session history once and uses the same watermark and dedup
path as the reporting commands. `burn ingest --watch` keeps that loop running
in the foreground.

### Hook-based ingest for orchestrators

If your code already controls the Claude Code spawn, you can install burn's
hooks per invocation via Claude's `--settings` flag without mutating global
`~/.claude/settings.json`. Wire the hook command to:

```bash
burn ingest --hook claude --quiet
```

Hook payloads land on stdin and get forwarded to `burn ingest`, which indexes
just that transcript. The command is safe to re-fire on every hook; appends are
idempotent, so the hook path and a full ingest reconcile against the same
session.

## FAQ

### What does `burn ingest` do?

Each supported harness writes its own session transcripts
to disk in its own format. relayhistory reads those into one session store;
`burn ingest` syncs that store, derives burn's turns, costs, and activity from
what changed, and writes them into burn's local SQLite ledger so the query
commands (`summary`, `hotspots`, `overhead`, `compare`) have something to read
against. Three modes:

- **One-shot** — `burn ingest` syncs session history once and exits.
  Good for backfilling or catching up before a query.
- **Watch** — `burn ingest --watch` keeps a loop running in the foreground and
  picks up new turns as harnesses write them.
- **Hook** — `burn ingest --hook claude --quiet` reads a single Claude Code
  hook payload from stdin and ingests the transcript it points at.

### What is a "hook"?

Claude Code (and similar harnesses) lets users register shell commands that
fire on lifecycle events — turn start, tool use, session end, etc. When an
event fires, Claude pipes a JSON payload describing what just happened into
the registered command's stdin.

After you [register the handler in Claude Code settings](#how-is-the-hook-installed),
Claude Code runs `burn ingest --hook claude` for each configured event. Burn
reads the event payload from stdin and ingests the transcript it references.

### Why both watch and hook?

- **Hook** is the preferred path when the harness supports it: push-based,
  exact, no polling.
- **Watch** is the fallback for harnesses without hooks, or when the user
  hasn't wired one up. It follows filesystem events, polling as a backstop.
- **One-shot** is for backfill, cron, or "just give me numbers now."

For most solo users, `burn ingest --watch` in a background terminal is
simplest. The hook path matters most when you're building a launcher that
spawns Claude Code programmatically and wants per-invocation control without
mutating global config.

### How is the hook installed?

Burn does not ship an auto-installer. There are two integration paths:

**Per-invocation (orchestrators / launchers).** If you control the Claude
Code spawn, pass `--settings <path>` to Claude with a JSON file that
registers `burn ingest --hook claude --quiet` against the hook events you
care about. This is the recommended path because it avoids touching global
config and stays scoped to the invocation.

**Global (manual).** Edit `~/.claude/settings.json` (or the project-level
`.claude/settings.json`) and add `burn ingest --hook claude --quiet` to the
hook events you want to wire. Burn's hook policy is to always exit 0 so it
can never break the surrounding Claude Code session, and payloads missing
`session_id` or `transcript_path` are ignored, so wiring it onto extra
events is safe.

If you don't want to deal with hook config at all, run `burn ingest --watch`
instead — same data, slightly higher latency.

## License

Apache-2.0 - Copyright 2026 Agent Workforce Incorporated
