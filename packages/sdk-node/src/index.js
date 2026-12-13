// Bundle the shared facade and resolve the platform-specific binding at runtime.
import { createRequire } from 'node:module';
import createFacade from './facade.cjs';

const require = createRequire(import.meta.url);

export const {
  Ledger,
  ingest,
  summary,
  summaryReport,
  summaryTimeseries,
  capabilities,
  ledgerFreshness,
  sessionCost,
  measureSession,
  priceUsage,
  analyzeSession,
  fingerprint,
  turnSpanTree,
  sessionSpanTrees,
  flowGraph,
  contextDelta,
  overhead,
  overheadTrim,
  hotspots,
  compare,
  writePendingStamp,
  writeStamp,
  computeCompareExcluded,
  search,
  exportLedger,
  exportStamps,
  BurnErrorCode,
  OverheadFileKind,
  HotspotsGroupBy,
} = createFacade(require('./binding.cjs'));
