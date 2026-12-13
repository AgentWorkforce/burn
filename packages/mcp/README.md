# @relayburn/mcp

Give an agent read-only access to Burn reports. To use the built-in server,
follow the [CLI setup](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#burn-mcp-server).
Install this package to choose which tools your own Node.js server exposes.

## Run a two-tool server

Use Node.js 22+ on macOS or glibc Linux (arm64 or x64). Import sessions
first with `burn ingest` or the
[Node SDK](https://github.com/AgentWorkforce/burn/blob/main/packages/sdk-node/README.md).
The server reads the same local ledger.

```sh
npm install @relayburn/mcp
```

Save this as `server.mjs`. Configure your MCP client to launch
`node /absolute/path/to/server.mjs` over stdio.

```js
import {
  createFingerprintTool,
  createSessionCostTool,
  startStdioServer,
} from '@relayburn/mcp'

const server = startStdioServer({
  name: 'burn',
  version: '1.0.0',
  tools: [
    createFingerprintTool(),
    createSessionCostTool({ defaultSessionId: process.env.BURN_SESSION_ID }),
  ],
})
await server.done
```

Pass `sessionId` to `burn__sessionCost` or set `BURN_SESSION_ID` in the
client’s environment for this example. Clients can override the default.
Check `ledgerFreshness.stale` before relying on a result. For live data,
run `burn ingest --watch` separately.

## Available tools

| Tool | Factory | Package versions |
| --- | --- | --- |
| `burn__sessionCost` | `createSessionCostTool` | 4.1 and 5.x |
| `burn__fingerprint` | `createFingerprintTool` | 4.1 and 5.x |
| `burn__summary` | `createSummaryTool` | 5.x preview |
| `burn__hotspots` | `createHotspotsTool` | 5.x preview |
| `burn__overhead` | `createOverheadTool` | 5.x preview |
| `burn__overheadTrim` | `createOverheadTrimTool` | 5.x preview |
| `burn__compare` | `createCompareTool` | 5.x preview |

Install `@relayburn/mcp@next` for the preview factories. The built-in
`burn mcp-server` includes all seven tools in 4.1 and adds
`burn__analyzeSession` in 5.x. The Node package has no factory for that tool.
