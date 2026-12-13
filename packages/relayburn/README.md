# relayburn

The `burn` CLI shows token usage and estimated cost by model, file,
shell command, and subagent. It reads saved coding sessions on your machine.

```sh
npm install -g relayburn
burn summary --ingest
burn hotspots --findings
```

`summary --ingest` imports local sessions and reports totals by model.
`hotspots --findings` flags repeated failures and oversized tool output.

## Keep reports current

- Run `burn summary --ingest` to refresh before reading a report.
- Run `burn ingest --watch` in another terminal for continuous updates.
- Use `burn summary --since 7d --json` to export the last week of imported usage.

## Requirements

Node.js 22+ on macOS or glibc Linux, arm64 or x64. Keep npm optional
dependencies enabled so npm installs the matching native binary.
There are no prebuilt Windows or musl packages.

[Session sources and versions](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#versions)
· [CLI reference](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#commands)
· [Troubleshooting](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#troubleshooting)
