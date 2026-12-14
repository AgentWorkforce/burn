// Regression for #374. Older callers can still supply onLog, but the native
// SDK has no archive fallback to report and no longer advertises this callback.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadNapiSdk } from './helpers/napi.js';

const __dirname = dirname(fileURLToPath(import.meta.url));
const DTS_PATH = resolve(__dirname, '..', 'src', 'index.d.ts');

test('public option types no longer declare onLog (#374)', () => {
  const dts = readFileSync(DTS_PATH, 'utf8');
  const offending = dts
    .split('\n')
    .map((line, i) => ({ line, n: i + 1 }))
    .filter(({ line }) => /^\s*onLog\??\s*:/.test(line));
  assert.deepStrictEqual(
    offending,
    [],
    `onLog reappeared in src/index.d.ts at:\n` +
      offending.map(({ n, line }) => `  ${n}: ${line.trim()}`).join('\n'),
  );
});

test('verbs ignore a stray onLog callback at runtime', async (t) => {
  const sdk = await loadNapiSdk(t);
  if (!sdk) return;

  const ledgerHome = mkdtempSync(join(tmpdir(), 'relayburn-sdk-onlog-'));
  const onLog = t.mock.fn();
  const stray = { ledgerHome, onLog };
  try {
    await sdk.summary(stray);
    await sdk.sessionCost(stray);
    await sdk.hotspots(stray);
    assert.equal(onLog.mock.callCount(), 0);
  } finally {
    rmSync(ledgerHome, { recursive: true, force: true });
  }
});
