![relayburn](./burn-readme-banner.png)

Burn shows where your coding agents spend tokens and money, so you can find expensive tools, repeated work and growing overhead.

Burn reads Claude Code, Codex, OpenCode, GitHub Copilot CLI, Cursor and Grok CLI sessions through [relayhistory](https://github.com/AgentWorkforce/relayhistory). Try `burn summary --group-by project` to see where spend went. Codex counts requests by default. Use `--per turn` to count tasks.

## Get started

See the [repository guide](docs/repository-guide.md) for installation, commands, supported session sources and development details.

## Troubleshooting

If `burn summary` shows no data, try these steps.

- Check that your agent saved a session. If you set `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `OPENCODE_DB`, check that it points to the right location.
- If you set `RELAYBURN_HOME`, make sure you use the same ledger directory for ingest and reporting.
- Run `burn ingest` to sync history, then run `burn summary` without filters.

## Contributing

Pull requests are welcome. Run `pnpm install` and then `pnpm run verify` from the repository root to check your changes.
