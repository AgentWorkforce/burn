// Shared Node facade. index.js re-exports the same functions for ESM so
// both entrypoints validate inputs and convert native counters identically.
// Wrap synchronous verbs in async functions to preserve the SDK's Promise
// contract and the native error codes on rejected calls.

'use strict';

// napi-rs serializes Rust `u64` / `i64` as JS `BigInt`.
// We downcast safe-range BigInts to match common
// JavaScript caller expectations while keeping larger values precise.
const MIN_SAFE = BigInt(Number.MIN_SAFE_INTEGER);
const MAX_SAFE = BigInt(Number.MAX_SAFE_INTEGER);

function coerceBigInts(value) {
  if (typeof value === 'bigint') {
    return value >= MIN_SAFE && value <= MAX_SAFE ? Number(value) : value;
  }
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i++) {
      value[i] = coerceBigInts(value[i]);
    }
    return value;
  }
  if (value !== null && typeof value === 'object') {
    const proto = Object.getPrototypeOf(value);
    if (proto === null || proto === Object.prototype) {
      for (const key of Object.keys(value)) {
        value[key] = coerceBigInts(value[key]);
      }
    }
    return value;
  }
  return value;
}

function normalizeSearchOptions(opts) {
  if (!opts || typeof opts !== 'object' || typeof opts.limit !== 'number') {
    return opts;
  }
  if (!Number.isSafeInteger(opts.limit) || opts.limit < 0) {
    throw new RangeError('search limit must be a non-negative safe integer');
  }
  return { ...opts, limit: BigInt(opts.limit) };
}

function computeCompareExcluded(summary, minimum) {
  const out = { total: 0, aggregateOnly: 0, costOnly: 0, partial: 0, usageOnly: 0 };
  if (minimum === 'partial') return out;
  const order = ['cost-only', 'aggregate-only', 'partial', 'usage-only', 'full'];
  const need = order.indexOf(minimum);
  if (need < 0) {
    throw new Error(
      `invalid minimum fidelity: ${minimum} (expected one of ${order.join(', ')})`,
    );
  }
  const byClass = summary?.byClass ?? {};
  for (const cls of order) {
    if (order.indexOf(cls) >= need) continue;
    const n = Number(byClass[cls] ?? 0);
    if (!n) continue;
    out.total += n;
    if (cls === 'aggregate-only') out.aggregateOnly += n;
    else if (cls === 'cost-only') out.costOnly += n;
    else if (cls === 'partial') out.partial += n;
    else if (cls === 'usage-only') out.usageOnly += n;
  }
  return out;
}

function normalizeHotspotsOptions(opts) {
  if (
    !opts ||
    typeof opts !== 'object' ||
    typeof opts.contextOutputMinTokens !== 'number'
  ) {
    return opts;
  }
  if (!Number.isSafeInteger(opts.contextOutputMinTokens) || opts.contextOutputMinTokens < 0) {
    throw new RangeError(
      'hotspots contextOutputMinTokens must be a non-negative safe integer',
    );
  }
  return { ...opts, contextOutputMinTokens: BigInt(opts.contextOutputMinTokens) };
}

// Both package entrypoints can load in one process. Keep a single set of
// functions and a single Ledger class for each native binding.
const facades = new WeakMap();

module.exports = function createFacade(binding) {
  if (facades.has(binding)) return facades.get(binding);

  class Ledger {
    constructor(home) {
      this.home = home;
    }
    static async open(opts) {
      const home = binding.ledgerOpen(opts);
      return new Ledger(home);
    }
  }

  async function compare(opts) {
    // N-API's u32 conversion would silently truncate fractions and wrap overflow.
    const { minSample } = opts;
    if (
      minSample !== undefined &&
      (!Number.isSafeInteger(minSample) || minSample < 0 || minSample > 0xffff_ffff)
    ) {
      throw new RangeError('compare minSample must be a 32-bit unsigned integer');
    }
    // Read declared properties directly, including class getters and
    // non-enumerable fields. Pass the validated sample size unchanged.
    const result = await binding.compare({
      per: opts.per,
      models: opts.models,
      session: opts.session,
      project: opts.project,
      since: opts.since,
      workflow: opts.workflow,
      agent: opts.agent,
      provider: opts.provider,
      minSample,
      minFidelity: opts.minFidelity,
      ledgerHome: opts.ledgerHome,
    });
    return coerceBigInts(result);
  }

  const facade = {
    Ledger,
    ingest: async (opts) => coerceBigInts(await binding.ingest(opts)),
    summary: async (opts) => coerceBigInts(await binding.summary(opts)),
    summaryReport: async (opts) => coerceBigInts(await binding.summaryReport(opts)),
    summaryTimeseries: async (opts) => coerceBigInts(await binding.summaryTimeseries(opts)),
    capabilities: () => coerceBigInts(binding.capabilities()),
    ledgerFreshness: async (opts) => binding.ledgerFreshness(opts),
    sessionCost: async (opts) => coerceBigInts(await binding.sessionCost(opts)),
    measureSession: async (opts) => coerceBigInts(await binding.measureSession(opts)),
    priceUsage: async (opts) => coerceBigInts(binding.priceUsage(opts)),
    analyzeSession: async (opts) => coerceBigInts(await binding.analyzeSession(opts)),
    fingerprint: async (opts) => coerceBigInts(await binding.fingerprint(opts)),
    turnSpanTree: async (opts) => coerceBigInts(await binding.turnSpanTree(opts)),
    sessionSpanTrees: async (opts) => coerceBigInts(await binding.sessionSpanTrees(opts)),
    flowGraph: async (opts) => coerceBigInts(await binding.flowGraph(opts)),
    contextDelta: async (opts) => coerceBigInts(await binding.contextDelta(opts)),
    overhead: async (opts) => coerceBigInts(await binding.overhead(opts)),
    overheadTrim: async (opts) => coerceBigInts(await binding.overheadTrim(opts)),
    hotspots: async (opts) =>
      coerceBigInts(await binding.hotspots(normalizeHotspotsOptions(opts))),
    compare,
    writePendingStamp: async (opts) => coerceBigInts(await binding.writePendingStamp(opts)),
    writeStamp: async (opts) => {
      await binding.writeStamp(opts);
    },
    computeCompareExcluded,
    search: async (opts) => coerceBigInts(await binding.search(normalizeSearchOptions(opts))),
    exportLedger: async (opts) => coerceBigInts(await binding.exportLedger(opts)),
    exportStamps: async (opts) => coerceBigInts(await binding.exportStamps(opts)),
    BurnErrorCode: binding.BurnErrorCode,
    OverheadFileKind: binding.OverheadFileKind,
    HotspotsGroupBy: binding.HotspotsGroupBy,
  };

  facades.set(binding, facade);
  return facade;
};
