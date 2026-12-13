// Native SDK smoke tests for the `@relayburn/sdk` 2.x facade.
//
// These tests run the napi-rs facade against the committed cli-golden ledger.
// They are intentionally shape-level checks now that the old TypeScript SDK
// package has been removed from the workspace. Set RELAYBURN_SDK_NAPI_BUILT=1
// after `pnpm run build:napi` to execute them. A fresh local checkout skips
// cleanly, while CI fails if the gate or native binding is missing.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdtempSync,
  rmSync,
  copyFileSync,
  existsSync,
  cpSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { loadNapiSdk } from './helpers/napi.js';

const require = createRequire(import.meta.url);

const __dirname = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(__dirname, '../../..');
const FIXTURE_LEDGER = join(REPO_ROOT, 'tests', 'fixtures', 'cli-golden', 'ledger');

function makeLedgerHome() {
  const home = mkdtempSync(join(tmpdir(), 'relayburn-sdk-ledger-'));
  cpSync(FIXTURE_LEDGER, home, { recursive: true });
  return home;
}

function makeEmptyHome() {
  const home = mkdtempSync(join(tmpdir(), 'relayburn-sdk-home-'));
  mkdirSync(join(home, '.claude', 'projects'), { recursive: true });
  mkdirSync(join(home, '.codex', 'sessions'), { recursive: true });
  mkdirSync(join(home, '.local', 'share', 'opencode', 'storage'), {
    recursive: true,
  });
  return home;
}

// Config-focused freshness tests must not inherit a caller's env override.
// Top-level node:test cases in this file run sequentially; restore it even if
// an assertion or native call fails.
function clearStaleThresholdEnv(t) {
  const previous = process.env.RELAYBURN_STALE_AFTER_HOURS;
  delete process.env.RELAYBURN_STALE_AFTER_HOURS;
  t.after(() => {
    if (previous === undefined) delete process.env.RELAYBURN_STALE_AFTER_HOURS;
    else process.env.RELAYBURN_STALE_AFTER_HOURS = previous;
  });
}

test('sdk facade exposes the expected verb set', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const esm = await import('@relayburn/sdk');
  const cjs = require('@relayburn/sdk');
  assert.deepEqual(Object.keys(esm).sort(), Object.keys(cjs).sort());
  for (const key of Object.keys(esm)) {
    assert.equal(esm[key], cjs[key], key);
  }

  for (const name of [
    'Ledger',
    'ingest',
    'summary',
    'summaryReport',
    'summaryTimeseries',
    'capabilities',
    'ledgerFreshness',
    'sessionCost',
    'measureSession',
    'priceUsage',
    'analyzeSession',
    'fingerprint',
    'overhead',
    'overheadTrim',
    'hotspots',
    'compare',
    'writePendingStamp',
    'writeStamp',
    'computeCompareExcluded',
    'search',
    'exportLedger',
    'exportStamps',
    'turnSpanTree',
    'sessionSpanTrees',
    'flowGraph',
    'contextDelta',
  ]) {
    assert.equal(typeof sdk[name], 'function', `${name} should be exported`);
  }
});

test('both entrypoints reject minSample values that N-API would round or wrap', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-compare-'));
  t.after(() => rmSync(ledgerHome, { recursive: true, force: true }));
  const options = { ledgerHome, models: ['first', 'second'] };
  for (const api of [sdk, require('@relayburn/sdk')]) {
    for (const minSample of [-1, 0.4, 2 ** 32, Infinity, NaN, '1', null]) {
      await assert.rejects(api.compare({ ...options, minSample }), {
        name: 'RangeError', message: /minSample/,
      });
    }
    for (const minSample of [0, 1, 0xffff_ffff]) {
      const result = await api.compare({ ...options, minSample });
      assert.equal(result.minSample, minSample);
    }
  }
});

test('compare uses the validated minSample even when supplied by a getter', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-compare-getter-'));
  t.after(() => rmSync(ledgerHome, { recursive: true, force: true }));
  for (const api of [sdk, require('@relayburn/sdk')]) {
    let reads = 0;
    class Options {
      get models() {
        return ['first', 'second'];
      }
      get minSample() {
        return ++reads === 1 ? 5 : 2 ** 32;
      }
    }
    const options = Object.defineProperties(new Options(), {
      ledgerHome: { value: ledgerHome },
      minFidelity: { value: 'partial' },
    });
    const result = await api.compare(options);
    assert.equal(reads, 1);
    assert.equal(result.minSample, 5);
    assert.equal(result.fidelity.minimum, 'partial');
  }
});

test('compact summaries preserve unpriced usage and stop reasons on both entrypoints', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-summary-'));
  t.after(() => rmSync(ledgerHome, { recursive: true, force: true }));
  const model = 'unpriced-test-model';
  const record = {
    v: 1, source: 'codex', sessionId: 'test', messageId: 'a', turnIndex: 1,
    ts: '2026-04-20T00:00:00.000Z', model, stopReason: 'aborted', toolCalls: [],
    usage: { input: 1234, output: 56, reasoning: 0, cacheRead: 0, cacheCreate5m: 0, cacheCreate1h: 0 },
  };
  writeFileSync(join(ledgerHome, 'ledger.jsonl'), JSON.stringify({ kind: 'turn', record }) + '\n');
  const raw = require('../src/binding.cjs').summary({ ledgerHome });
  assert.equal(raw.unpricedTurns, 1n);
  assert.equal(raw.stopReasons.aborted, 1n);
  for (const api of [sdk, require('@relayburn/sdk')]) {
    const result = await api.summary({ ledgerHome });
    assert.equal(result.totalTokens, 1290);
    assert.equal(result.totalCost, 0);
    assert.equal(result.unpricedTurns, 1);
    assert.deepEqual(result.unpricedModels, [model]);
    assert.deepEqual(result.stopReasons, {
      endTurn: 0, maxTokens: 0, pauseTurn: 0, stopSequence: 0,
      toolUse: 0, refusal: 0, aborted: 1, silent: 0, none: 0,
    });
    const empty = await api.summary({ ledgerHome, session: 'absent' });
    assert.equal(empty.unpricedTurns, 0);
    assert.equal(empty.unpricedModels, undefined);
    assert.equal(empty.stopReasons.aborted, 0);
  }
});

test('priceUsage prices known models and leaves unknown ones null', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const result = await sdk.priceUsage({
    requests: [
      { model: 'claude-sonnet-4-5', source: 'claude-code', usage: { input: 10_000, output: 2_000 } },
      { model: 'fx-no-such-model', source: null, usage: { input: 10_000 } },
    ],
  });
  assert.equal(result.schema, 'burn.usage-prices.v1');
  assert.match(result.pricing.builtinPricingSha256, /^[0-9a-f]{64}$/);
  assert.equal(result.pricing.overrideSha256, null);
  assert.equal(typeof result.pricing.sdkVersion, 'string');
  assert.equal(result.prices[0].costKnown, true);
  assert.ok(Number(result.prices[0].costUsdMicros) > 0);
  assert.equal(result.prices[1].costKnown, false);
  assert.equal(result.prices[1].costUsdMicros, null);
});

test('priceUsage rejects a misspelled counter instead of pricing it as zero', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  await assert.rejects(
    async () =>
      sdk.priceUsage({
        requests: [{ model: 'claude-sonnet-4-5', source: null, usage: { cacheWrite: 5 } }],
      }),
    (err) => err.code === 'BURN_INVALID_ARGUMENT',
  );
});

test('measureSession reports one explicit transcript without a ledger', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const result = await sdk.measureSession({
    harness: 'codex',
    inputPath: join(REPO_ROOT, 'tests', 'fixtures', 'codex', 'simple-turn.jsonl'),
  });
  assert.equal(result.schema, 'burn.session-metrics.v1');
  assert.equal(result.sessionId, 'sess_simple_1');
  assert.equal(result.turnCount, 1);
  assert.equal(result.usage.inputTokens, 600);
  assert.equal(result.usage.cacheReadTokens, 400);
  assert.equal(result.usage.outputTokens, 120);
  assert.equal(result.usage.reasoningTokens, 30);
  assert.equal(result.models[0].provider, 'openai');
});

test('measureSession counts OpenCode reasoning and reconciles model costs', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const result = await sdk.measureSession({
    harness: 'opencode',
    inputPath: join(
      REPO_ROOT,
      'tests',
      'fixtures',
      'opencode',
      'multi-turn',
      'storage',
      'session',
      'global',
      'ses_multi.json',
    ),
  });
  assert.equal(result.turnCount, 2);
  assert.equal(result.usage.reasoningTokens, 50);
  assert.equal(result.usage.totalTokens, 33_360);
  assert.equal(
    result.costUsdMicros,
    result.models.reduce((total, model) => total + model.costUsdMicros, 0),
  );
});

test('measureSession rejects an incomplete OpenCode session tree', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const root = mkdtempSync(join(tmpdir(), 'relayburn-sdk-opencode-incomplete-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const scope = join(root, 'storage', 'session', 'global');
  mkdirSync(scope, { recursive: true });
  const inputPath = join(scope, 'ses_incomplete.json');
  writeFileSync(inputPath, JSON.stringify({ id: 'ses_incomplete', directory: '/tmp' }));

  await assert.rejects(
    sdk.measureSession({ harness: 'opencode', inputPath }),
    /no measurable turns/,
  );
});

test('analyzeSession diagnoses one transcript without a ledger', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const analysis = await sdk.analyzeSession({
    harness: 'claude',
    path: join(REPO_ROOT, 'tests', 'fixtures', 'claude', 'retry-loop.jsonl'),
  });
  assert.equal(analysis.schema, 'burn.session-analysis.v1');
  assert.equal(analysis.session.sessionId, 'retry-session');
  assert.equal(analysis.session.turnCount, 4);
  assert.equal(analysis.metrics.status, 'available');
  assert.equal(analysis.metrics.data.usage.totalTokens, 790);
  const retry = analysis.findings.find((f) => f.code === 'retry-loop');
  assert.ok(retry, 'retry-loop finding');
  assert.deepEqual(retry.evidence.tools, ['Bash']);
  assert.equal(retry.evidence.turnIds.length, 4);
  assert.match(retry.explanation, /resends the whole conversation/);
  assert.equal(analysis.overhead.status, 'unavailable');
  assert.equal(typeof analysis.overhead.reason, 'string');
});

test('analyzeSession resolves a session id through a sealed store', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const home = mkdtempSync(join(tmpdir(), 'relayburn-sdk-analyze-'));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const project = join(home, '.claude', 'projects', '-tmp-project');
  mkdirSync(project, { recursive: true });
  copyFileSync(
    join(REPO_ROOT, 'tests', 'fixtures', 'claude', 'retry-loop.jsonl'),
    join(project, 'retry-loop.jsonl'),
  );
  const analysis = await sdk.analyzeSession({
    harness: 'claude-code',
    sessionId: 'retry-session',
    home,
    storeDbPath: join(home, 'ai-history.db'),
  });
  assert.equal(analysis.session.sessionId, 'retry-session');
  assert.deepEqual(analysis.skippedChecks, []);
});

test('analyzeSession requires exactly one of sessionId or path', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  await assert.rejects(sdk.analyzeSession({ harness: 'codex' }), /exactly one of sessionId or path/);
});

test('read verbs return stable shapes against the fixture ledger', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = makeLedgerHome();
  try {
    const freshness = await sdk.ledgerFreshness({ ledgerHome });
    assert.equal(typeof freshness.stale, 'boolean');
    assert.ok(freshness.staleAfterMs === null || typeof freshness.staleAfterMs === 'number');
    assert.ok(
      freshness.lastWriteAtMs === undefined || typeof freshness.lastWriteAtMs === 'number',
    );
    const summary = await sdk.summary({ ledgerHome });
    assert.equal(typeof summary.totalCost, 'number');
    assert.ok(Array.isArray(summary.byModel));
    assert.ok(Array.isArray(summary.byTool));

    const taggedSummary = await sdk.summary({
      ledgerHome,
      tags: { workflowId: 'wf-golden' },
      groupByTag: 'workflowId',
    });
    assert.equal(taggedSummary.turnCount, 3);
    assert.equal(taggedSummary.byTag[0].tag, 'workflowId');
    assert.equal(taggedSummary.byTag[0].value, 'wf-golden');

    assert.equal((await sdk.sessionCost({ ledgerHome })).sessionId, null);
    const session = await sdk.sessionCost({
      ledgerHome,
      session: '11111111-1111-1111-1111-111111111111',
    });
    assert.equal(session.sessionId, '11111111-1111-1111-1111-111111111111');
    assert.equal(typeof session.totalUSD, 'number');

    const overhead = await sdk.overhead({ ledgerHome, project: '/tmp/golden-project' });
    assert.equal(overhead.project, '/tmp/golden-project');
    assert.ok(Array.isArray(overhead.files));

    const trim = await sdk.overheadTrim({
      ledgerHome,
      project: '/tmp/golden-project',
      includeDiff: false,
    });
    assert.equal(trim.project, '/tmp/golden-project');
    assert.ok(Array.isArray(trim.recommendations));

    const hotspots = await sdk.hotspots({ ledgerHome });
    assert.equal(typeof hotspots.kind, 'string');

    assert.equal(sdk.HotspotsGroupBy.Findings, 'findings');
    const hotspotFindings = await sdk.hotspots({
      ledgerHome,
      groupBy: sdk.HotspotsGroupBy.Findings,
      contextOutputMinTokens: 1_000_000,
    });
    assert.equal(hotspotFindings.kind, 'findings');
    assert.ok(Array.isArray(hotspotFindings.findings));

    // The CommonJS facade accepts the same numeric token floor.
    const cjs = require(join(REPO_ROOT, 'packages', 'sdk-node', 'src', 'index.cjs'));
    const cjsFindings = await cjs.hotspots({
      ledgerHome,
      groupBy: 'findings',
      contextOutputMinTokens: 1_000_000,
    });
    assert.equal(cjsFindings.kind, 'findings');
    await assert.rejects(
      cjs.hotspots({ ledgerHome, contextOutputMinTokens: -1 }),
      RangeError,
    );

    const compare = await sdk.compare({
      ledgerHome,
      models: ['claude-sonnet-4-5', 'claude-opus-4-7'],
      minFidelity: 'partial',
    });
    assert.ok(Array.isArray(compare.cells));
    assert.equal(compare.fidelity.minimum, 'partial');

    const fp = await sdk.fingerprint({ ledgerHome });
    assert.equal(typeof fp.fingerprint, 'string');
    assert.match(fp.fingerprint, /^\d+:\d*:\d+$/);
    // Same input → same fingerprint (stability).
    const fp2 = await sdk.fingerprint({ ledgerHome });
    assert.equal(fp.fingerprint, fp2.fingerprint);
    // Per-session scope differs from global.
    const fpSession = await sdk.fingerprint({
      ledgerHome,
      session: '11111111-1111-1111-1111-111111111111',
    });
    assert.notEqual(fp.fingerprint, fpSession.fingerprint);
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('span tree, flow graph, and context delta verbs return stable shapes', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = makeLedgerHome();
  const session = '11111111-1111-1111-1111-111111111111';
  try {
    const trees = await sdk.sessionSpanTrees({ sessionId: session, ledgerHome });
    assert.ok(Array.isArray(trees));
    if (trees.length > 0) {
      assert.equal(trees[0].sessionId, session);
      assert.equal(typeof trees[0].turnId, 'string');
      assert.equal(typeof trees[0].root.kind, 'string');
      assert.ok(Array.isArray(trees[0].root.children));

      const single = await sdk.turnSpanTree({
        sessionId: session,
        turnId: trees[0].turnId,
        ledgerHome,
      });
      assert.equal(single.turnId, trees[0].turnId);
      assert.equal(single.root.kind, trees[0].root.kind);
    }

    const empty = await sdk.sessionSpanTrees({
      sessionId: 'not-a-session',
      ledgerHome,
    });
    assert.deepEqual(empty, []);

    await assert.rejects(
      () => sdk.turnSpanTree({ sessionId: session, turnId: 'missing-turn', ledgerHome }),
      /turn not found/,
    );

    const graph = await sdk.flowGraph({ sessionId: session, ledgerHome });
    assert.equal(graph.sessionId, session);
    assert.equal(typeof graph.turnCount, 'number');
    assert.ok(Array.isArray(graph.nodes));
    assert.ok(Array.isArray(graph.edges));
    for (const node of graph.nodes) {
      assert.ok(node.model === null || typeof node.model === 'string');
    }

    const deltas = await sdk.contextDelta({ session, ledgerHome });
    assert.ok(Array.isArray(deltas));
    for (const d of deltas) {
      assert.equal(typeof d.sessionId, 'string');
      assert.equal(typeof d.turnId, 'string');
      assert.equal(typeof d.ownerRail.kind, 'string');
      assert.ok(
        typeof d.priorContextTokens === 'number' || typeof d.priorContextTokens === 'bigint',
      );
      assert.ok(
        typeof d.currentContextTokens === 'number' || typeof d.currentContextTokens === 'bigint',
      );
      assert.ok(typeof d.deltaTokens === 'number' || typeof d.deltaTokens === 'bigint');
      assert.ok(Array.isArray(d.intervening));
    }

    await assert.rejects(
      () => sdk.contextDelta({ ledgerHome, owner: 'both' }),
      /invalid owner/,
    );
    await assert.rejects(
      () => sdk.contextDelta({ ledgerHome, since: 'yesterday' }),
      /invalid since/,
    );
    assert.deepEqual(
      await sdk.contextDelta({ session, ledgerHome, since: '2000-01-01T00:00:00Z' }),
      deltas,
    );
    assert.deepEqual(
      await sdk.contextDelta({ ledgerHome, project: '/no/such/project' }),
      [],
    );
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('ledgerFreshness keeps JSONL-only historical imports stale', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;
  clearStaleThresholdEnv(t);

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-historical-ledger-'));
  try {
    writeFileSync(join(ledgerHome, 'config.json'),
      JSON.stringify({ staleness: { thresholdHours: 24 } }));
    writeFileSync(join(ledgerHome, 'ledger.jsonl'), JSON.stringify({
      kind: 'turn',
      record: {
        v: 1, source: 'codex', sessionId: 'old-session', messageId: 'old-message',
        turnIndex: 0, ts: '2025-01-01T00:00:00.123Z', model: 'gpt-5.2-codex',
        usage: { input: 1, output: 1, reasoning: 0, cacheRead: 0, cacheCreate5m: 0, cacheCreate1h: 0 },
        toolCalls: [],
      },
    }) + '\n');
    const freshness = await sdk.ledgerFreshness({ ledgerHome });
    assert.equal(freshness.lastWriteAtMs, Date.parse('2025-01-01T00:00:00.123Z'));
    assert.equal(freshness.stale, true);
    assert.equal((await sdk.summary({ ledgerHome })).turnCount, 1);
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('ledgerFreshness returns null threshold when warnings are disabled', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;
  clearStaleThresholdEnv(t);

  const ledgerHome = makeLedgerHome();
  try {
    writeFileSync(
      join(ledgerHome, 'config.json'),
      JSON.stringify({ staleness: { thresholdHours: -1 } }),
    );
    const freshness = await sdk.ledgerFreshness({ ledgerHome });
    assert.equal(freshness.staleAfterMs, null);
    assert.equal(freshness.stale, false);
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('2.x extension verbs return stable shapes against the fixture ledger', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = makeLedgerHome();
  try {
    const search = await sdk.search({ ledgerHome, query: 'golden', limit: 5 });
    assert.equal(search.query, 'golden');
    assert.ok(Array.isArray(search.hits));

    const ledgerRows = await sdk.exportLedger({ ledgerHome });
    assert.ok(Array.isArray(ledgerRows));
    assert.ok(ledgerRows.length > 0);

    const stampRows = await sdk.exportStamps({ ledgerHome });
    assert.ok(Array.isArray(stampRows));

    const capabilities = sdk.capabilities();
    assert.equal(capabilities.packageName, 'relayburn-sdk');
    assert.ok(capabilities.features.includes('summaryReportEnvelope'));

    const summaryReport = await sdk.summaryReport({
      ledgerHome,
      since: '2026-04-23T00:00:00Z',
      until: '2026-04-24T00:00:00Z',
    });
    assert.equal(summaryReport.schema.name, 'relayburn.report.summary.v1');
    assert.equal(summaryReport.schema.version, 1);
    assert.equal(summaryReport.window.since, '2026-04-23T00:00:00.000Z');
    assert.equal(summaryReport.window.until, '2026-04-24T00:00:00.999Z');
    assert.ok(summaryReport.report.grouped);

    const providers = await sdk.summaryReport({ ledgerHome, mode: { kind: 'grouped', byProvider: true } });
    assert.equal(providers.report.grouped.groupBy, 'provider');
    const tree = await sdk.summaryReport({ ledgerHome, mode: { kind: 'subagentTree', sessionId: 'missing-id' } });
    assert.equal(tree.report.subagentTree.sessionId, 'missing-id');
    const projects = await sdk.summaryReport({ ledgerHome, mode: { kind: 'byProject' }, per: 'turn' });
    const grouped = projects.report.grouped;
    assert.equal(grouped.groupBy, 'project');
    assert.equal(grouped.requests, 7);
    assert.equal(grouped.turnRecords, 7);
    assert.equal(grouped.costPerRequest, null);
    assert.equal(grouped.rows[0].label, 'golden-project');
    assert.equal(grouped.rows[0].totalTokens, 34_450);
    assert.equal(sdk.HotspotsGroupBy.Project, 'project');
    const reports = await sdk.hotspots({ ledgerHome, groupBy: 'project', patterns: ['retry-loop'] });
    assert.equal(reports.kind, 'project');
    assert.equal(reports.rows[0].report.kind, 'findings');

    // The raw binding promotes every u64 counter under `fidelity`, including
    // the data-keyed `byClass` map, before the facade downcasts safe values.
    const rawReport = require(join(REPO_ROOT, 'packages', 'sdk-node', 'src', 'binding.cjs'))
      .summaryReport({ ledgerHome });
    assert.equal(typeof rawReport.report.grouped.fidelity.total, 'bigint');
    assert.equal(typeof rawReport.report.grouped.fidelity.byClass.full, 'bigint');

    const summaryTimeseries = await sdk.summaryTimeseries({
      ledgerHome,
      since: '2026-04-23T00:00:00Z',
      until: '2026-04-24T00:00:00Z',
      bucketSeconds: 3600,
    });
    assert.equal(summaryTimeseries.schema.name, 'relayburn.report.summaryTimeseries.v1');
    assert.equal(summaryTimeseries.window.bucket.seconds, 3600);
    assert.equal(summaryTimeseries.timeseries.bucketSeconds, 3600);
    assert.ok(Array.isArray(summaryTimeseries.timeseries.buckets));

    const excluded = sdk.computeCompareExcluded(
      {
        total: 10,
        byClass: {
          full: 1,
          'usage-only': 2,
          'aggregate-only': 3,
          'cost-only': 4,
          partial: 5,
        },
        unknown: 0,
        missingCoverage: {},
      },
      'usage-only',
    );
    assert.deepStrictEqual(excluded, {
      total: 12,
      aggregateOnly: 3,
      costOnly: 4,
      partial: 5,
      usageOnly: 0,
    });
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('writePendingStamp writes a launcher-safe manifest', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-pending-'));
  try {
    const result = await sdk.writePendingStamp({
      ledgerHome,
      harness: 'claude',
      cwd: '/tmp/project',
      enrichment: { persona: 'code-reviewer', agentworkforce: '1' },
      sessionDirHint: '/tmp/project/sessions',
      spawnStartTs: '2026-04-23T00:00:00.000Z',
      spawnerPid: 12345,
    });

    assert.match(result.file, /pending-stamps[/\\]claude-12345-/);
    assert.equal(result.stamp.harness, 'claude');
    assert.equal(result.stamp.enrichment.persona, 'code-reviewer');

    const files = readdirSync(join(ledgerHome, 'pending-stamps'));
    assert.equal(files.length, 1);
    const manifest = JSON.parse(readFileSync(join(ledgerHome, 'pending-stamps', files[0]), 'utf8'));
    assert.equal(manifest.harness, 'claude');
    assert.equal(manifest.enrichment.agentworkforce, '1');
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('writeStamp folds enrichment onto an exact session id', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-stamp-'));
  try {
    await sdk.writeStamp({
      ledgerHome,
      sessionId: 'pear-session-7f3b9b4c',
      enrichment: { spawner: 'pear', on_relay: 'true', spawned_by: 'direct' },
    });
    const stamps = await sdk.exportStamps({ ledgerHome });
    assert.equal(stamps.length, 1, 'expected one stamp row');
    const record = stamps[0].record ?? stamps[0];
    assert.equal(record.selector.sessionId, 'pear-session-7f3b9b4c');
    assert.equal(record.enrichment.spawner, 'pear');
    assert.equal(record.enrichment.spawned_by, 'direct');
    assert.equal(record.enrichment.on_relay, 'true');
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('writeStamp rejects empty selector', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;
  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-stamp-empty-'));
  try {
    await assert.rejects(
      sdk.writeStamp({ ledgerHome, enrichment: { k: 'v' } }),
      /sessionId or messageId/,
    );
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('writeStamp rejects empty enrichment', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;
  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-stamp-noenrich-'));
  try {
    await assert.rejects(
      sdk.writeStamp({ ledgerHome, sessionId: 's', enrichment: {} }),
      /enrichment must contain at least one tag/,
    );
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});

test('ingest bootstraps session history under an isolated empty home', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const fakeHome = makeEmptyHome();
  const ledgerHome = makeLedgerHome();
  const storeDbPath = join(fakeHome, 'ai-history.db');
  try {
    const report = await sdk.ingest({ ledgerHome, home: fakeHome, storeDbPath });
    assert.equal(report.scannedSessions, 0);
    assert.equal(report.ingestedSessions, 0);
    assert.equal(report.appendedTurns, 0);
    assert.equal(report.appliedPendingStamps, 0);
    assert.ok(existsSync(storeDbPath), 'the relayhistory store is created');
  } finally {
    rmSync(fakeHome, { recursive: true, force: true });
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});
