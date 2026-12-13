# @relayburn/sdk

Read token usage and estimated costs from local coding sessions in Node.js.
The SDK calls Burn’s Rust library directly. You don’t need the CLI.

```sh
npm install @relayburn/sdk
```

Use Node.js 22+ on macOS or glibc Linux (arm64 or x64). Leave npm optional
dependencies enabled for the native binding. Windows and musl builds are
unavailable.

## Report costs by model

Save this as `report.mjs` and run `node report.mjs` on the machine with
your session history.

```js
import { ingest, summary } from '@relayburn/sdk'

await ingest()
const report = await summary()
console.table(report.byModel)
```

Each row contains `model`, `tokens`, and estimated `cost` in USD. For a
weekly report, use `summary({ since: '7d' })`. If the CLI already runs
`burn ingest --watch`, skip `ingest()` and read the same local database.

To isolate an app’s data, pass the same `{ ledgerHome: '/path/to/ledger' }`
to both calls. On 5.x, `ingest({ home, storeDbPath, ledgerHome })` takes
three distinct paths. `home` contains the agent directories, `storeDbPath`
points to the relayhistory database, and `ledgerHome` holds Burn’s reports.

## Measure one transcript

If your runner already has a file, skip discovery and the database. Save
this as `measure.mjs` and run `node measure.mjs ./session.jsonl` with a
Claude Code transcript.

```js
import { measureSession } from '@relayburn/sdk'

const result = await measureSession({
  harness: 'claude',
  inputPath: process.argv[2],
})
console.log(result.usage, result.costUsdMicros)
```

`costUsdMicros` is in millionths of a US dollar. A `null` cost means
pricing is incomplete. Large token counts can be `bigint`. Convert them
to strings before serializing to JSON.

## Choose an API

| Goal | Function |
| --- | --- |
| Get one session’s totals | `sessionCost({ session: id })` |
| Find expensive tools and files | `hotspots({ since: '7d' })` |
| Search imported content | `search({ query: 'timeout' })` |
| Tag the next session before launch | [`writePendingStamp()`](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#tag-sessions) |
| Diagnose a transcript and get suggested fixes (5.x) | `analyzeSession({ harness: 'codex', path })` |
| Price token counts you already have (5.x) | `priceUsage()` |

Use `npm install @relayburn/sdk@next` for the 5.x preview. For exact
options, see the types in your installed package. The
[types on main](https://github.com/AgentWorkforce/burn/blob/main/packages/sdk-node/src/index.d.ts)
also cover unreleased changes.

[Versions and sources](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#versions)
· [Storage and privacy](https://github.com/AgentWorkforce/burn/blob/main/docs/repository-guide.md#local-data)
· [Migration guide](https://github.com/AgentWorkforce/burn/blob/main/docs/migrating-to-5.md)
