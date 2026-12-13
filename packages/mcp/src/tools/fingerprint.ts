import { fingerprint as sdkFingerprint, ledgerFreshness as sdkLedgerFreshness } from '@relayburn/sdk';
import type { FingerprintResult as SdkFingerprintResult, LedgerFreshness } from '@relayburn/sdk';

import type { ToolDefinition } from '../types.js';
import { optionalString, validateObjectInput } from './input.js';

export interface FingerprintInput {
  sessionId?: string;
  project?: string;
}

export type FingerprintResult = SdkFingerprintResult & { ledgerFreshness: LedgerFreshness };

export interface FingerprintDeps {
  /**
   * Override for the SDK's `fingerprint(...)` call. Tests inject a fake to
   * exercise the tool surface without touching the on-disk ledger.
   */
  fingerprint?: (opts: {
    session?: string;
    project?: string;
  }) => Promise<SdkFingerprintResult>;
  ledgerFreshness?: () => Promise<LedgerFreshness>;
}

/**
 * `burn__fingerprint` — cheap polling primitive over the ledger.
 *
 * Returns a `{count}:{maxMtimeUnix}:{totalBytes}` string. Clients store
 * the last-seen value and skip work when it's unchanged.
 */
export function createFingerprintTool(deps: FingerprintDeps = {}): ToolDefinition {
  const callFingerprint = deps.fingerprint ?? sdkFingerprint;
  const callLedgerFreshness = deps.ledgerFreshness ?? sdkLedgerFreshness;
  return {
    name: 'burn__fingerprint',
    description:
      'Cheap polling primitive over the burn ledger. Returns ' +
      '`{count}:{maxMtimeUnix}:{totalBytes}` joined by colons. ' +
      "Clients keep the last-seen value and skip re-querying when it's " +
      'unchanged. The response also includes ledgerFreshness; check ' +
      'ledgerFreshness.stale before relying on ledger reads. Optionally scoped ' +
      'to a session id or project path. Read-only.',
    inputSchema: {
      type: 'object',
      properties: {
        sessionId: {
          type: 'string',
          description:
            'Restrict to a single session_id. Mutually exclusive with project.',
        },
        project: {
          type: 'string',
          description:
            'Restrict to rows whose project path matches. Mutually exclusive with sessionId.',
        },
      },
      required: [],
      additionalProperties: false,
    },
    handler: async (raw) => {
      validateObjectInput(raw, 'fingerprint', ['sessionId', 'project']);
      const session = optionalString(raw, 'sessionId', 'fingerprint');
      const project = optionalString(raw, 'project', 'fingerprint');
      if (session !== undefined && project !== undefined) {
        throw new Error('fingerprint: pass at most one of sessionId / project');
      }
      const opts: { session?: string; project?: string } = {};
      if (session !== undefined) opts.session = session;
      if (project !== undefined) opts.project = project;
      const [result, ledgerFreshness] = await Promise.all([
        callFingerprint(opts),
        callLedgerFreshness(),
      ]);
      return { ...result, ledgerFreshness };
    },
  };
}
