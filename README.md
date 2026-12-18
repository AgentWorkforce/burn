![Burn](./burn-readme-banner.png)

# Burn

**Burn is a local token-usage and cost-attribution engine for AI coding agents.** It reads the session history your coding agents already save on disk, estimates USD spend from recorded token counts, and traces costs from models and providers down to specific files, shell commands, MCP servers, instruction files, and subagents.

## What Burn does

- **Roll up usage and spend (`burn summary`)** — Aggregate input, output, cache, and reasoning tokens and estimated USD by model, provider (including routed providers such as OpenRouter, Together, Replicate, Groq, and Synthetic), project, harness, tool, subagent, session relationship, custom launcher tags, or fixed-width time buckets (`--bucket`).
- **Find expensive activity and waste (`burn hotspots`)** — Attribute spend to files, Bash commands and verbs, MCP servers, and subagents. Flag concrete waste patterns: retry loops, repeated failures, oversized tool outputs, cache rewrites after expiry, high context-to-output ratios, edit-heavy loops, reverted edits, compaction loss, combinable tool calls, and unused tools or skills.
- **Measure instruction and context overhead (`burn overhead`)** — Estimate how much `CLAUDE.md` and `AGENTS.md` files cost across sessions, preview projected-savings diffs without editing files (`burn overhead trim`), and pinpoint what grew the context window between inferences (`burn overhead deltas`).
- **Inspect a single session without a ledger (`burn measure`, `burn analyze`)** — Extract per-model token and cost metrics (`burn.session-metrics.v1`) or run a full single-session audit (`burn.session-analysis.v1`) with activity breakdowns, reasoning effort, subagent spend, and evidence-backed fixes directly from a transcript file or session ID.
- **Compare models on observed work (`burn compare`)** — Compare cost, token volume, and edit/completion outcomes across two or more models by activity, with data-fidelity thresholds and optional time-series buckets.
- **Browse, search, and graph sessions (`burn sessions`, `burn search`, `burn flow`)** — List recent sessions, run SQLite FTS5 full-text search across imported prompts, responses, and tool output, and render inference and subagent execution graphs as Mermaid, SVG, or JSON.
- **Embed in apps and agents** — Query the local ledger or inspect transcripts directly from Rust (`relayburn-sdk`) or Node.js (`@relayburn/sdk`) without spawning the CLI, attach workflow or agent tags from launchers, or expose read-only cost tools to agents over stdio MCP (`burn mcp-server` and `@relayburn/mcp`).

## How it works

- **Passive and local:** Burn reads existing agent session files on your machine (via [relayhistory](https://github.com/AgentWorkforce/relayhistory) in 5.x) into local SQLite databases under `~/.agentworkforce/burn` (`burn.sqlite` and `content.sqlite`). It does not proxy API traffic, wrap agent processes, or upload session data.
- **Read-only on your repository:** Diagnostics and trim recommendations never modify your instruction files, agent configs, or source transcripts.
- **Explicit pricing and privacy controls:** Costs are estimated from recorded token counts and a bundled [models.dev](https://models.dev) tariff table (overridable with a local `models.dev.json`) and can differ from subscription or negotiated bills. Missing prices are surfaced explicitly in `burn summary` (`unpricedModels`), `burn measure` / `burn analyze` (`null` cost), `burn hotspots --findings`, `burn hotspots --group-by project`, and `burn compare`; default `burn hotspots --json` attribution totals count unpriced turns as `$0` without an unpriced marker. Prompts and responses are stored locally in `content.sqlite` by default for search and findings. Setting `RELAYBURN_CONTENT_STORE=off` skips writing new text to `content.sqlite`, while previously stored content, tool targets in `burn.sqlite` (such as Bash commands), source agent logs, and the separate 5.x relayhistory store remain in place. See [local data](docs/repository-guide.md#local-data) and [pricing](docs/repository-guide.md#pricing).

## Quick start

Run Burn on the machine where your coding agent stores sessions. Prebuilt npm packages require Node.js 22+ on macOS or glibc Linux (arm64 or x64).

```sh
npm install -g relayburn
burn summary --ingest
burn hotspots --findings
```

1. `burn summary --ingest` imports saved sessions into the local ledger and reports tokens and estimated cost by model.
2. `burn hotspots --findings` scans imported sessions for actionable waste (for example, in [this sample session](tests/fixtures/claude/oversized-bash-output.jsonl), Burn flags a single `cat huge.log` call that returned about 20,000 tokens).

Reports read the last import by default. Pass `--ingest` to `burn summary` or `burn hotspots` to refresh before querying; for other reports (including `burn compare`), run `burn ingest` first, or keep `burn ingest --watch` running for continuous updates. [No results?](docs/repository-guide.md#troubleshooting)

| Question | Command |
| --- | --- |
| What did the last seven days cost? | `burn summary --since 7d` |
| Which files, commands, and subagents cost the most? | `burn hotspots --since 7d` |
| Which repo instructions are worth trimming? | `burn overhead trim` |
| How do two models compare on similar work? | `burn compare claude-sonnet-4-6,claude-haiku-4-5 --since 30d` |
| What happened in one session? | `burn sessions list`, then `burn hotspots --session ID` |
| What did one transcript file cost without importing? | `burn measure --harness claude --input ./session.jsonl --json` |

## Supported agents and versions

| Channel | Install or build | Supported agents and additions |
| --- | --- | --- |
| **4.1 (stable)** | `npm install -g relayburn` | Claude Code, Codex, and OpenCode (JSON storage). Includes `summary`, `hotspots`, `overhead`, `compare`, `measure`, `flow`, `sessions`, `state`, `stamps`, `ingest`, and `mcp-server`. |
| **5.0.0-next.0 (preview)** | `npm install -g relayburn@next` | Adds OpenCode SQLite, GitHub Copilot CLI, archived Codex threads, and nested Claude Code subagent rollups via relayhistory. Adds `burn analyze`, `burn search`, `priceUsage()`, and expanded Node MCP tools. |
| **`main` (source build)** | `cargo build --locked -p relayburn-cli` | Adds Cursor, Grok CLI, and OpenCode 2 SQLite. Adds `--group-by project`, `--group-by harness`, project-grouped hotspots, and `--per turn` Codex task counting. |

You can also install the CLI via Cargo (`cargo install relayburn-cli --locked`). See [Migrating to Burn 5](docs/migrating-to-5.md) when upgrading from 4.x.

## Use Burn in apps and agents

| Surface | Package | Use it for |
| --- | --- | --- |
| **CLI** | [`relayburn`](packages/relayburn/README.md) (`relayburn-cli`) | Terminal reports, JSON exports, continuous ingest, and built-in `burn mcp-server`. |
| **Node.js SDK** | [`@relayburn/sdk`](packages/sdk-node/README.md) | Direct native bindings to Burn’s Rust engine without spawning the CLI. |
| **Rust SDK** | [`relayburn-sdk`](docs/repository-guide.md#rust-sdk) | Embedded ingestion, querying, session measurement/analysis, and stamping in Rust apps. |
| **Built-in MCP server** | [`burn mcp-server`](docs/repository-guide.md#burn-mcp-server) | Read-only stdio server with 7 tools in 4.1 (`burn__sessionCost`, `burn__fingerprint`, `burn__summary`, `burn__hotspots`, `burn__overhead`, `burn__overheadTrim`, `burn__compare`), plus `burn__analyzeSession` in 5.x. |
| **Node.js MCP package** | [`@relayburn/mcp`](packages/mcp/README.md) | Embeddable stdio tool factories for custom Node servers: `burn__sessionCost` and `burn__fingerprint` in 4.1, plus 5 more (`summary`, `hotspots`, `overhead`, `overheadTrim`, `compare`) in 5.x preview (`@next`). Does not include `burn__analyzeSession`. |

Example using `@relayburn/sdk` (`npm install @relayburn/sdk`):

```js
import { ingest, summary } from '@relayburn/sdk'

await ingest()
console.table((await summary()).byModel)
```

## Documentation

[CLI & architecture guide](docs/repository-guide.md) · [Changelog](CHANGELOG.md) · [Migrating to Burn 5](docs/migrating-to-5.md) · [Contributing](docs/repository-guide.md#development) · [Apache 2.0](LICENSE)
