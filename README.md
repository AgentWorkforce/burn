# Burn

**See what your coding agents cost and where the tokens went.** Burn reads
saved sessions on your machine. Trace spend from a model down to a file,
a shell command, or a subagent.

## Get your first report

Run Burn where you use **Claude Code**, **Codex**, or **OpenCode**
([JSON storage](docs/repository-guide.md#versions)). The npm package
requires Node.js 22+ on macOS or glibc Linux (arm64 or x64).

```sh
npm install -g relayburn
burn summary --ingest
```

You’ll see tokens and estimated cost by model. `--ingest` imports local
history first. Run it again to refresh, or use `burn summary` to read the
last import. [No results?](docs/repository-guide.md#troubleshooting)

## Find what to change

```sh
burn hotspots --findings
```

In this [sample session](tests/fixtures/claude/oversized-bash-output.jsonl),
Burn flags **one command that returned about 20,000 tokens**. The agent
ran `cat huge.log`. If it only needs the latest error, try `tail -n 50 huge.log`.

| Question | Command |
| --- | --- |
| What did the last seven days cost? | `burn summary --since 7d` |
| Which files and commands cost the most? | `burn hotspots --since 7d` |
| Which instructions could I trim in this repo? | `burn overhead trim` |
| What happened in one session? | `burn sessions list`, then `burn hotspots --session ID` |

Burn stores prompts and responses locally by default. Costs use model rates
and can differ from your bill. [Storage controls](docs/repository-guide.md#local-data)
· [Pricing](docs/repository-guide.md#pricing)

## Use Burn in your app

Run `npm install @relayburn/sdk`. Save this as `report.mjs` and run
`node report.mjs`. The SDK works without the CLI.

```js
import { ingest, summary } from '@relayburn/sdk'

await ingest()
console.table((await summary()).byModel)
```

[Node.js SDK](packages/sdk-node/README.md) · [Rust SDK](docs/repository-guide.md#rust-sdk)
· [MCP server](docs/repository-guide.md#burn-mcp-server)

## Versions and docs

The examples above work with **4.1**. The [5.x preview](docs/repository-guide.md#versions)
adds GitHub Copilot CLI, OpenCode SQLite, and single-session analysis.
This branch also supports Cursor and Grok CLI.

[CLI reference](docs/repository-guide.md#commands) · [Upgrade from 4.x](docs/migrating-to-5.md)
· [Contribute](docs/repository-guide.md#development) · [Apache 2.0](LICENSE)
