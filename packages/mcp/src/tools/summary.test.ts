import { strict as assert } from 'node:assert';
import { describe, it } from 'node:test';

import { createSummaryTool, type SummaryResult } from './summary.js';

describe('createSummaryTool', () => {
  it('forwards every option, defaults session, and returns the SDK result with ledger freshness', async () => {
    const ledgerFreshness = { lastWriteAtMs: 1, staleAfterMs: 86_400_000, stale: false };
    const expected: SummaryResult = {
      totalTokens: 12,
      totalCost: 0.5,
      turnCount: 2,
      unpricedTurns: 1,
      unpricedModels: ['unknown-model'],
      stopReasons: {
        endTurn: 1, maxTokens: 0, pauseTurn: 0, stopSequence: 0, toolUse: 0,
        refusal: 0, aborted: 1, silent: 0, none: 0,
      },
      contextEfficiency: {
        contextTokens: 0,
        outputTokens: 0,
        contextTokensPerOutputToken: null,
        unbounded: false,
        zeroOutputTurnsWithContext: 0,
        totalSessions: 0,
        eligibleSessions: 0,
        sessions: [],
      },
      byTool: [],
      byModel: [],
    };
    const tool = createSummaryTool({
      defaultSessionId: 'default-session',
      ledgerFreshness: async () => ledgerFreshness,
      summary: async (opts) => {
        assert.deepEqual(opts, {
          session: 'default-session',
          project: '/repo',
          since: '24h',
          tags: { workflowId: 'review' },
          groupByTag: 'agentId',
        });
        return expected;
      },
    });
    const result = await tool.handler({
      project: '/repo',
      since: '24h',
      tags: { workflowId: 'review' },
      groupByTag: 'agentId',
    });
    assert.deepEqual(result, { ...expected, ledgerFreshness });
  });

  it('rejects unknown properties and non-string tag values', async () => {
    const tool = createSummaryTool({ defaultSessionId: undefined });
    await assert.rejects(async () => { await tool.handler({ unknown: true }); }, /unknown property unknown/);
    await assert.rejects(async () => { await tool.handler({ tags: { bad: 1 } }); }, /string values/);
  });

  it('declares the SDK option schema', () => {
    const tool = createSummaryTool({ defaultSessionId: undefined });
    assert.equal(tool.name, 'burn__summary');
    assert.deepEqual(Object.keys(tool.inputSchema.properties ?? {}), [
      'session', 'project', 'since', 'tags', 'groupByTag',
    ]);
    assert.equal(tool.inputSchema.additionalProperties, false);
  });
});
