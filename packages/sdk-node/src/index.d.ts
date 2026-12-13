// Type surface for `@relayburn/sdk@2.x`.
//
// Mirrors the Rust SDK verb surface through the napi-rs facade, with
// compatibility affordances for callers migrating from the 1.x JS SDK:
//   - `bigint` is allowed alongside `number` for u64-typed token counts (the
//     napi-rs binding emits `BigInt` for `u64`; the facade downcasts safe-range
//     values at runtime).
//   - Async fns return `Promise<T>` — the napi-rs binding uses `async fn`
//     where the Rust SDK does, which is everywhere except the `Ledger.open`
//     constructor.

export interface LedgerOpenOptions { home?: string; contentHome?: string }
/**
 * Stateful ledger handle. The Node facade exposes the static `open()`
 * constructor; instances carry the resolved home for callers that want
 * to confirm which ledger they attached to. Verb methods are reserved
 * for a future facade expansion.
 */
export declare class Ledger {
  readonly home: string;
  static open(opts?: LedgerOpenOptions): Promise<Ledger>;
}

export interface IngestOptions {
  ledgerHome?: string;
  /** ai-hist database sessions are read from; defaults to `$AI_HIST_DB`, then the XDG data path. */
  storeDbPath?: string;
  /** Provider home whose harness stores are read, instead of `$HOME`. */
  home?: string;
}
export interface IngestReport {
  scannedSessions: number | bigint;
  ingestedSessions: number | bigint;
  appendedTurns: number | bigint;
  appliedPendingStamps: number | bigint;
}
export declare function ingest(opts?: IngestOptions): Promise<IngestReport>

export type PendingStampHarness = 'claude' | 'codex' | 'opencode' | 'cursor' | 'grok';
export interface WritePendingStampOptions {
  harness: PendingStampHarness;
  cwd: string;
  enrichment: Record<string, string>;
  sessionDirHint?: string;
  /** ISO timestamp, e.g. `2026-04-23T00:00:00.000Z`. Defaults to now. */
  spawnStartTs?: string;
  spawnerPid?: number;
  ledgerHome?: string;
}
export interface PendingStamp {
  v: number;
  harness: PendingStampHarness;
  spawnerPid: number;
  spawnStartTs: string;
  cwd: string;
  enrichment: Record<string, string>;
  sessionDirHint?: string;
}
export interface PendingStampWriteResult {
  file: string;
  stamp: PendingStamp;
}
export declare function writePendingStamp(
  opts: WritePendingStampOptions,
): Promise<PendingStampWriteResult>

export interface WriteStampOptions {
  /** Target a session by exact id. At least one of `sessionId` or `messageId` must be set. */
  sessionId?: string;
  /** Target a single turn by exact message id. At least one of `sessionId` or `messageId` must be set. */
  messageId?: string;
  /** Enrichment key/value pairs to fold onto matched turns. Must be non-empty. */
  enrichment: Record<string, string>;
  /** ISO timestamp the caller observed, e.g. `2026-05-21T12:00:00Z`. Defaults to now when omitted. */
  ts?: string;
  ledgerHome?: string;
}

/**
 * Write a stamp targeting an exact session id or message id. Use when the
 * launcher knows the session id up front — for example, a Claude launcher
 * that preallocates `--session-id <uuid>` before spawn — so the
 * enrichment lands by selector without going through the sidecar
 * `writePendingStamp` manifest matching path.
 */
export declare function writeStamp(opts: WriteStampOptions): Promise<void>

export interface SummaryOptions {
  session?: string;
  project?: string;
  /** ISO timestamp (e.g. `2026-04-01T00:00:00Z`) or relative range (`24h`, `7d`, `4w`, `2m`). */
  since?: string;
  /** Folded enrichment tag filters; every key/value pair must match. */
  tags?: Record<string, string>;
  /** Group summary costs/tokens by this folded enrichment tag key. */
  groupByTag?: string;
  ledgerHome?: string;
}

export interface ContextSizeDistribution {
  p50: number | bigint;
  p95: number | bigint;
  max: number | bigint;
}

export interface SessionContextEfficiency {
  sessionId: string;
  turnCount: number | bigint;
  contextTokens: number | bigint;
  /** All generated tokens, with separately reported reasoning included. */
  outputTokens: number | bigint;
  /** Null when outputTokens is zero; inspect `unbounded` to distinguish context-consuming 0-output sessions. */
  contextTokensPerOutputToken: number | null;
  unbounded: boolean;
  zeroOutputTurnsWithContext: number | bigint;
  contextSize: ContextSizeDistribution;
}

/**
 * Context tokens are input + cache-read + both cache-creation buckets.
 * All generated output is the denominator: Codex already includes reasoning
 * in output, while separately reported reasoning is added for other harnesses.
 */
export interface ContextEfficiencySummary {
  contextTokens: number | bigint;
  /** All generated tokens, with separately reported reasoning included. */
  outputTokens: number | bigint;
  contextTokensPerOutputToken: number | null;
  unbounded: boolean;
  zeroOutputTurnsWithContext: number | bigint;
  /** All distinct sessions in the filtered slice. */
  totalSessions: number | bigint;
  /** Sessions meeting the default 1M-context findings eligibility floor. */
  eligibleSessions: number | bigint;
  /** At most the ten highest-ratio sessions. */
  sessions: SessionContextEfficiency[];
}

export declare function summary(opts?: SummaryOptions): Promise<{
  totalTokens: number | bigint;
  totalCost: number;
  turnCount: number;
  contextEfficiency: ContextEfficiencySummary;
  byTool: Array<{ tool: string; tokens: number | bigint; cost: number; count: number }>;
  byModel: Array<{ model: string; tokens: number | bigint; cost: number }>;
  byTag?: Array<{
    tag: string;
    value?: string;
    tokens: number | bigint;
    cost: number;
    turnCount: number | bigint;
  }>;
  replacementSavings?: {
    calls: number | bigint;
    collapsedCalls: number | bigint;
    estimatedTokensSaved: number | bigint;
    byTool: Array<{
      tool: string;
      calls: number | bigint;
      collapsedCalls: number | bigint;
      estimatedTokensSaved: number | bigint;
    }>;
  };
  stopReasons: StopReasonCounts;
  /** Turns with unknown prices contribute no cost to the reported total. */
  unpricedTurns: number | bigint;
  /** Distinct model names (first-seen order) that had no pricing entry. */
  unpricedModels?: string[];
}>

export interface ReportSchemaVersion {
  name: 'relayburn.report.summary.v1' | 'relayburn.report.summaryTimeseries.v1' | string;
  version: number;
}

export interface ReportCapabilities {
  packageName: string;
  packageVersion: string;
  features: string[];
}

export interface ReportWindow {
  since: string | null;
  until: string | null;
  bucket: { seconds: number | bigint } | null;
}

export type SummaryGroupBy = 'model' | 'provider' | 'tag' | 'project' | 'harness';
export type SummaryReportMode =
  | { kind: 'grouped'; byProvider?: boolean }
  | { kind: 'byProject' }
  | { kind: 'byHarness' }
  | { kind: 'byTool' }
  | { kind: 'bySubagentType' }
  | { kind: 'byRelationship'; subagent?: boolean }
  | { kind: 'subagentTree'; sessionId?: string };

export interface SummaryReportOptions {
  per?: 'request' | 'turn';
  session?: string;
  project?: string;
  since?: string;
  /** Inclusive upper bound (ISO timestamp or relative range); a bound without sub-second digits covers its whole final second. */
  until?: string;
  workflow?: string;
  tags?: Record<string, string>;
  groupByTag?: string;
  agent?: string;
  providers?: string[];
  mode?: SummaryReportMode;
  includeQuality?: boolean;
  ledgerHome?: string;
}

export interface SummaryCostBreakdown {
  model: string;
  total: number;
  input: number;
  output: number;
  reasoning: number;
  cacheRead: number;
  cacheCreate: number;
}

export interface SummaryUsage {
  input: number | bigint;
  output: number | bigint;
  reasoning: number | bigint;
  cacheRead: number | bigint;
  cacheCreate5m: number | bigint;
  cacheCreate1h: number | bigint;
}

export interface SummaryAggregateRow {
  totalTokens: number | bigint;
  label: string;
  turns: number | bigint;
  usage: SummaryUsage;
  cost: SummaryCostBreakdown;
  coverage: unknown;
}

export interface StopReasonCounts {
  endTurn: number | bigint;
  maxTokens: number | bigint;
  pauseTurn: number | bigint;
  stopSequence: number | bigint;
  toolUse: number | bigint;
  refusal: number | bigint;
  aborted: number | bigint;
  silent: number | bigint;
  none: number | bigint;
}

export interface SummaryGroupedReport {
  requests: number | bigint;
  turnRecords: number | bigint;
  costPerRequest: number | null;
  groupBy: SummaryGroupBy;
  tagKey?: string;
  tagValues?: Array<string | null>;
  turnCount: number | bigint;
  rows: SummaryAggregateRow[];
  totalCost: SummaryCostBreakdown;
  fidelity: unknown;
  perCellFidelity: unknown;
  replacementSavings: unknown;
  stopReasons: StopReasonCounts;
  subagents?: unknown;
  quality?: unknown;
  unpricedTurns: number | bigint;
  unpricedModels?: string[];
}

export type SummaryReportPayload =
  | { grouped: SummaryGroupedReport }
  | { byTool: unknown }
  | { bySubagentType: unknown }
  | { relationship: unknown }
  | { subagentTree: unknown };

export interface SummaryReportEnvelope {
  schema: ReportSchemaVersion;
  capabilities: ReportCapabilities;
  window: ReportWindow;
  report: SummaryReportPayload;
}

export interface SummaryTimeseriesOptions extends SummaryReportOptions {
  /** Positive bucket size in seconds. */
  bucketSeconds: number;
}

export interface SummaryBucket {
  start: string;
  end: string;
  turnCount: number | bigint;
  totalTokens: number | bigint;
  totalCost: SummaryCostBreakdown;
  groupBy: SummaryGroupBy;
  rows: SummaryAggregateRow[];
}

export interface SummaryTimeseries {
  bucketSeconds: number | bigint;
  buckets: SummaryBucket[];
}

export interface SummaryTimeseriesEnvelope {
  schema: ReportSchemaVersion;
  capabilities: ReportCapabilities;
  window: ReportWindow;
  timeseries: SummaryTimeseries;
}

export declare function summaryReport(opts?: SummaryReportOptions): Promise<SummaryReportEnvelope>
export declare function summaryTimeseries(opts: SummaryTimeseriesOptions): Promise<SummaryTimeseriesEnvelope>
export declare function capabilities(): ReportCapabilities

export interface SessionCostOptions {
  /** Session id to total. Omit for `{ note: 'no session id provided' }`. */
  session?: string;
  ledgerHome?: string;
}
export interface SessionCostResult {
  sessionId: string | null;
  totalUSD: number;
  totalTokens: number | bigint;
  turnCount: number;
  models: string[];
  note?: string;
}
/** Compact session-scoped cost shape; powers the MCP `burn__sessionCost` tool. */
export declare function sessionCost(opts?: SessionCostOptions): Promise<SessionCostResult>

/** Harness the usage came from; selects billing-provider and reasoning rules. */
export type UsagePriceSource =
  | 'claude-code'
  | 'codex'
  | 'opencode'
  | 'copilot-cli'
  | 'cursor'
  | 'grok'
  | 'anthropic-api'
  | 'openai-api'
  | 'gemini-api';
/**
 * Token counters for one request. Missing counters read as zero; an unknown
 * counter name is rejected. Counts must be safe integers (< 2^53).
 */
export interface UsageTokens {
  input?: number;
  output?: number;
  reasoning?: number;
  cacheRead?: number;
  /** Cache writes at the default 5-minute TTL. */
  cacheCreate5m?: number;
  /** Cache writes at the 1-hour TTL. */
  cacheCreate1h?: number;
}
export interface UsagePriceRequest {
  model: string;
  /**
   * Required. Selects Copilot's billing provider and Codex/Copilot's
   * reasoning-in-output rule; `null` for a harness burn does not model.
   */
  source: UsagePriceSource | null;
  usage: UsageTokens;
  /** The usage sums requests of unknown size: base rates, no context tier. */
  aggregate?: boolean;
  /** The counters were measured: all-zero usage then costs $0 even unpriced. */
  measured?: boolean;
}
export interface PriceUsageOptions {
  requests: UsagePriceRequest[];
  /** Optional models.dev-compatible pricing overlay. */
  pricingPath?: string;
}
export interface UsagePrice {
  /** False when burn could not establish the cost; the fields below are then null. */
  costKnown: boolean;
  /**
   * This request's total rounded to micro-USD. To match `measureSession`,
   * sum `breakdown.total` and round once instead of adding these.
   */
  costUsdMicros: number | bigint | null;
  /** Unrounded per-bucket USD. */
  breakdown: {
    model: string;
    total: number;
    input: number;
    output: number;
    reasoning: number;
    cacheRead: number;
    cacheCreate: number;
  } | null;
}
export interface UsagePrices {
  schema: 'burn.usage-prices.v1';
  pricing: {
    /** relayburn-sdk version: the code-level pricing rules. */
    sdkVersion: string;
    /** Hex SHA-256 of the bundled pricing data compiled into this build. */
    builtinPricingSha256: string;
    /** Hex SHA-256 of the merged override file; null when none was applied. */
    overrideSha256: string | null;
  };
  /** One entry per request, in request order. */
  prices: UsagePrice[];
}
/** Price already-counted usage with burn's tariffs. No session read, no ledger. */
export declare function priceUsage(opts: PriceUsageOptions): Promise<UsagePrices>

export type MeasureSessionHarness = 'claude-code' | 'claude' | 'codex' | 'opencode' | 'cursor' | 'grok';
export interface MeasureSessionOptions {
  /**
   * Exact session source. Claude Code and Codex use transcript files.
   * OpenCode uses the selected session metadata file inside a complete storage tree.
   */
  inputPath: string;
  harness: MeasureSessionHarness;
  /** Optional models.dev-compatible pricing overlay. */
  pricingPath?: string;
}
export interface SessionTokenMetrics {
  inputTokens: number | bigint;
  outputTokens: number | bigint;
  cacheReadTokens: number | bigint;
  cacheWriteTokens: number | bigint;
  reasoningTokens: number | bigint;
  totalTokens: number | bigint;
}
export interface SessionModelMetrics {
  provider: string;
  model: string;
  turnCount: number | bigint;
  usage: SessionTokenMetrics;
  /** Null means at least one contributing turn had no known price. */
  costUsdMicros: number | bigint | null;
  pricedTurns: number | bigint;
  unpricedTurns: number | bigint;
}
export interface SessionMetrics {
  schema: 'burn.session-metrics.v1';
  sessionId: string | null;
  harness: 'claude-code' | 'codex' | 'opencode' | 'cursor' | 'grok';
  turnCount: number | bigint;
  usage: SessionTokenMetrics;
  /** Null means at least one turn had no known price. */
  costUsdMicros: number | bigint | null;
  pricedTurns: number | bigint;
  unpricedTurns: number | bigint;
  models: SessionModelMetrics[];
}
/** One explicit session in, one versioned metrics document out. No discovery or ledger. */
export declare function measureSession(opts: MeasureSessionOptions): Promise<SessionMetrics>

/**
 * Which session `analyzeSession` reads. Pass `sessionId` to look the session
 * up in a relayhistory store (discovered on demand from `home`), or `path` to
 * analyze a session artifact directly: a Claude Code or Codex transcript, or an
 * OpenCode `storage/session/<scope>/<id>.json`.
 */
export interface AnalyzeSessionOptions {
  harness: MeasureSessionHarness;
  sessionId?: string;
  path?: string;
  /** ai-hist database that resolves `sessionId`. */
  storeDbPath?: string;
  /** Provider home searched for `sessionId`, instead of `$HOME`. */
  home?: string;
  /** Optional models.dev-compatible pricing overlay. */
  pricingPath?: string;
  /** Project whose instruction files to price; defaults to the session cwd. */
  projectDir?: string;
}
/** A typed action a finding suggests. */
export type WasteAction =
  | { type: 'paste'; label: string; text: string }
  | { type: 'command'; label: string; text: string }
  | { type: 'file-content'; label: string; path: string; content: string };
export interface SubagentTreeNode {
  nodeId: string;
  label: string;
  relationshipType: string;
  subagentType?: string;
  description?: string;
  models: string[];
  selfTurns: number | bigint;
  selfTokens: number | bigint;
  /** `null` when any of the node's own turns is unpriced. */
  selfCost: number | null;
  cumulativeTurns: number | bigint;
  cumulativeTokens: number | bigint;
  /** `null` when any turn in the subtree is unpriced. */
  cumulativeCost: number | null;
  depth: number;
  children: SubagentTreeNode[];
}
/** A section's data, or why burn could not produce it. */
export type AnalysisSection<T> =
  | { status: 'available'; data: T }
  | { status: 'unavailable'; reason: string };
export interface SessionIdentity {
  harness: 'claude-code' | 'codex' | 'opencode' | 'cursor' | 'grok';
  sessionId: string;
  /** The artifact analyzed: the caller's path, else where relayhistory found it. */
  transcriptPath: string | null;
  cwd: string | null;
  project: string | null;
  gitBranch: string | null;
  agentVersion: string | null;
  models: string[];
  firstActivity: string | null;
  lastActivity: string | null;
  turnCount: number | bigint;
  userTurnCount: number | bigint;
  toolCallCount: number | bigint;
  compactionCount: number | bigint;
}
export interface SessionFidelityReport {
  /** `{ total, byClass, byGranularity, missingCoverage, unknown }`. */
  summary: Record<string, unknown>;
  attributableTurns: number | bigint;
  evidenceKinds: string[];
}
export interface ActivityRow {
  /** Null for turns the classifier left unlabeled. */
  category: string | null;
  turns: number | bigint;
  tokens: number | bigint;
  /** Null when any contributing turn's model is unpriced. */
  costUsd: number | null;
}
export interface ToolActivityRow {
  tool: string;
  calls: number | bigint;
  errors: number | bigint;
  turns: number | bigint;
  tokens: number | bigint;
  /** Null when any contributing turn's model is unpriced. */
  costUsd: number | null;
}
export interface ActivityBreakdown {
  categories: ActivityRow[];
  /** Tokens / cost of the turns that called each tool. */
  tools: ToolActivityRow[];
  replacementSavings: Record<string, unknown> | null;
}
export interface ReasoningEffortRow {
  /** The effort as the harness recorded it (`low`, `high`, …); null for turns that recorded none. */
  effort: string | null;
  turns: number | bigint;
  tokens: number | bigint;
  reasoningTokens: number | bigint;
  /** Null when any contributing turn's model is unpriced. */
  costUsd: number | null;
  /** What the reasoning tokens alone cost; null when unpriced. */
  reasoningCostUsd: number | null;
  /** The same turns per classified activity, most expensive first. */
  activities: ActivityRow[];
}
export interface ReasoningEffortChange {
  turnIndex: number | bigint;
  turnId: string;
  from: string;
  to: string;
}
export interface ReasoningBreakdown {
  /** Lowest effort first; turns that recorded no effort last. */
  levels: ReasoningEffortRow[];
  /** Turns whose effort differs from the previous turn that recorded one. */
  changes: ReasoningEffortChange[];
}
export interface SessionOverheadReport {
  projectDir: string;
  attribution: OverheadResult;
  trim: OverheadTrimResult;
}
export interface FlowSummary {
  turns: number | bigint;
  inferences: number | bigint;
  toolUses: number | bigint;
  subagents: number | bigint;
  skills: number | bigint;
  rails: number | bigint;
  edges: number | bigint;
}
export interface SessionContextReport {
  peakContextTokens: number | bigint;
  peakTurnId: string | null;
  compactions: Array<Record<string, unknown>>;
  /** Largest per-inference context growths, with what caused them. */
  largestGrowth: ContextDelta[];
}
export interface SessionQualityReport {
  outcome: Record<string, unknown> | null;
  oneShot: Record<string, unknown> | null;
}
export interface FindingEvidence {
  turnIds: string[];
  turnIndexes: number[];
  tools: string[];
  files: string[];
  /** Commands, skills, sections or other targets the finding concerns. */
  targets: string[];
  models: string[];
}
export interface Finding {
  /** Stable identifier (`retry-loop`, `tool-output-bloat`, …). */
  code: string;
  severity: 'info' | 'warn' | 'high';
  title: string;
  /** What happened in this session and why it costs tokens. */
  explanation: string;
  evidence: FindingEvidence;
  impact: {
    tokens: number | bigint | null;
    /** Null when unpriced or not expressible in USD. */
    costUsd: number | null;
    pricing: 'priced' | 'unpriced';
  };
  /** The concrete change that avoids the cost. */
  suggestion: string;
  actions: WasteAction[];
}
export interface SessionAnalysis {
  schema: 'burn.session-analysis.v1';
  session: SessionIdentity;
  fidelity: SessionFidelityReport;
  metrics: AnalysisSection<SessionMetrics>;
  activity: AnalysisSection<ActivityBreakdown>;
  /** Turns, tokens and cost per recorded reasoning effort. */
  reasoning: AnalysisSection<ReasoningBreakdown>;
  hotspots: AnalysisSection<HotspotsAttributionResult>;
  overhead: AnalysisSection<SessionOverheadReport>;
  subagents: AnalysisSection<SubagentTreeNode>;
  flow: AnalysisSection<FlowSummary>;
  context: AnalysisSection<SessionContextReport>;
  quality: AnalysisSection<SessionQualityReport>;
  stopReasons: AnalysisSection<Record<string, number | bigint>>;
  /** Diagnoses, most severe and most expensive first. */
  findings: Finding[];
  /** Finding checks that did not run, and why. */
  skippedChecks: Array<{ check: string; reason: string }>;
}
/** Every burn analyzer over one session, read through relayhistory. No ledger or ingest. */
export declare function analyzeSession(opts: AnalyzeSessionOptions): Promise<SessionAnalysis>

export interface FingerprintOptions {
  /** Restrict to a single `session_id`. Mutually exclusive with `project`. */
  session?: string;
  /** Restrict to rows whose `project` (or normalized `project_key`) matches. Mutually exclusive with `session`. */
  project?: string;
  ledgerHome?: string;
}

export interface FingerprintResult {
  /** `{count}:{maxMtimeUnix}:{totalBytes}`. Compare by string equality. */
  fingerprint: string;
}

/**
 * Cheap polling primitive over the burn ledger. Returns
 * `{count}:{maxMtimeUnix}:{totalBytes}` joined by colons — clients keep
 * the last-seen value and skip re-querying when it's unchanged.
 * Powers the MCP `burn__fingerprint` tool.
 */
export declare function fingerprint(opts?: FingerprintOptions): Promise<FingerprintResult>

export type SpanKind =
  | 'turn'
  | 'inference'
  | 'tool-use'
  | 'subagent'
  | 'skill'
  | 'user-prompt'
  | 'tool-result';

export type SpanStatus = { code: 'ok' } | { code: 'error'; msg: string };
export type SpanAttrValue = string | number | bigint | boolean;

export interface SpanEvent {
  ts: number;
  name: string;
  attributes: Record<string, SpanAttrValue>;
}

export interface SpanNode {
  kind: SpanKind;
  name: string;
  startMs: number;
  endMs: number;
  status: SpanStatus;
  attributes: Record<string, SpanAttrValue>;
  events: SpanEvent[];
  children: SpanNode[];
}

export interface TurnSpanTree {
  sessionId: string;
  turnId: string;
  turnNumber: number;
  root: SpanNode;
}

export interface TurnSpanTreeOptions {
  sessionId: string;
  turnId: string;
  ledgerHome?: string;
}

/** Per-turn span tree for one `(sessionId, turnId)` pair. */
export declare function turnSpanTree(opts: TurnSpanTreeOptions): Promise<TurnSpanTree>

export interface SessionSpanTreesOptions {
  sessionId: string;
  ledgerHome?: string;
}

/** Span tree for every turn in a session, in stored order. */
export declare function sessionSpanTrees(opts: SessionSpanTreesOptions): Promise<TurnSpanTree[]>

export type FlowNodeKind = 'inference' | 'tool-use' | 'subagent' | 'skill';
export type FlowEdgeKind = 'default' | 'dispatch' | 'return' | 'subagent' | 'unattached';

export interface FlowTurnTokens {
  input: number | bigint;
  output: number | bigint;
  cacheRead: number | bigint;
  cacheWrite: number | bigint;
  reasoning: number | bigint;
}

export interface FlowNode {
  id: string;
  kind: FlowNodeKind;
  turnNumber: number;
  rail: number;
  label: string;
  model: string | null;
  tokens: FlowTurnTokens;
  durationMs: number;
  status: SpanStatus;
  x: number;
  y: number;
}

export interface FlowEdge {
  from: string;
  to: string;
  kind: FlowEdgeKind;
}

export interface FlowGraph {
  sessionId: string;
  turnCount: number;
  totalTurnCount: number;
  truncated: boolean;
  nodes: FlowNode[];
  edges: FlowEdge[];
}

export interface FlowGraphOptions {
  sessionId: string;
  /** Cap rendered turns. Omit for the SDK default (50); pass `0` to disable. */
  maxTurns?: number;
  ledgerHome?: string;
}

/** Per-session inference-flow DAG projected from the session's span trees. */
export declare function flowGraph(opts: FlowGraphOptions): Promise<FlowGraph>

export type ContextDeltaOwnerRail =
  | { kind: 'main' }
  | { kind: 'subagent'; agentId: string };
export type ContextDeltaOwnerFilter = 'all' | 'main' | 'subagent';
export type ReminderSource = 'relaycast' | 'harness' | 'other';

export type InterveningStep =
  | {
      kind: 'tool-result';
      toolUseId: string;
      toolName: string;
      approxTokens: number | bigint;
      approxBytes: number | bigint;
      truncated: boolean;
    }
  | { kind: 'user-prompt'; approxTokens: number | bigint; hasSystemReminder: boolean }
  | { kind: 'system-reminder'; source: ReminderSource; approxTokens: number | bigint }
  | { kind: 'compaction'; tokensFreed: number | bigint }
  | { kind: 'other' };

export interface ContextDelta {
  sessionId: string;
  turnId: string;
  inferenceIdx: number;
  ownerRail: ContextDeltaOwnerRail;
  priorContextTokens: number | bigint;
  currentContextTokens: number | bigint;
  deltaTokens: number | bigint;
  intervening: InterveningStep[];
  attributedCostUSD: number;
}

export interface ContextDeltaOptions {
  session?: string;
  /** Project path or project key. */
  project?: string;
  /** Relative range (`24h`, `7d`, `4w`, `2m`) or ISO timestamp. */
  since?: string;
  top?: number;
  minDelta?: number;
  owner?: ContextDeltaOwnerFilter;
  ledgerHome?: string;
}

/** Per-inference context-window deltas. Powers `burn overhead deltas`. */
export declare function contextDelta(opts?: ContextDeltaOptions): Promise<ContextDelta[]>

export type OverheadFileKind = 'claude-md' | 'agents-md';
export type OverheadFileScope = 'user' | 'ancestor' | 'project';
export type OverheadHarness = 'claude-code' | 'codex' | 'opencode' | 'cursor' | 'grok';

export interface OverheadOptions {
  project?: string;
  since?: string;
  kind?: OverheadFileKind;
  ledgerHome?: string;
  harnessHome?: string;
}

export interface OverheadSection {
  heading: string;
  startLine: number;
  endLine: number;
  tokens: number | bigint;
}

export interface OverheadSectionCost {
  filePath: string;
  section: OverheadSection;
  tokenShare: number;
  costPerSession: number;
  totalCost: number;
}

export interface OverheadAttributionDetail {
  sessionCount: number;
  perSessionAvg: number;
  perSessionP95: number;
  totalCost: number;
  sectionCosts: OverheadSectionCost[];
}

export interface OverheadFileSummary {
  kind: OverheadFileKind;
  path: string;
  scope: OverheadFileScope;
  appliesTo: OverheadHarness[];
  totalLines: number;
  bytes: number | bigint;
  tokens: number | bigint;
  sections: OverheadSection[];
  groupingLevel: number;
}

export interface OverheadPerFileEntry {
  path: string;
  kind: OverheadFileKind;
  scope: OverheadFileScope;
  appliesTo: OverheadHarness[];
  attribution: OverheadAttributionDetail;
}

export interface OverheadResult {
  project: string;
  files: OverheadFileSummary[];
  perFile: OverheadPerFileEntry[];
  grandTotal: number;
}

/** Per-file + per-section overhead cost attribution. Powers `burn overhead`. */
export declare function overhead(opts?: OverheadOptions): Promise<OverheadResult>

export interface OverheadTrimOptions extends OverheadOptions {
  top?: number;
  includeDiff?: boolean;
}

export interface OverheadTrimRecommendation {
  file: string;
  kind: OverheadFileKind;
  scope: OverheadFileScope;
  appliesTo: OverheadHarness[];
  section: { heading: string; startLine: number; endLine: number; tokens: number | bigint };
  projectedSavings: {
    perSessionUsd: number;
    acrossWindowUsd: number;
    tokens: number | bigint;
    tokenShare: number;
  };
  diff?: string;
}

export interface OverheadTrimResult {
  project: string;
  since: string;
  recommendations: OverheadTrimRecommendation[];
  summary: {
    filesAnalyzed: number;
    filesWithRecommendations: number;
    totalRecommendations: number;
    totalProjectedSavingsPerSession: number;
    totalProjectedSavingsAcrossWindow: number;
  };
}

/** Trim recommendations for high-cost overhead-file sections. Powers `burn overhead trim`. */
export declare function overheadTrim(opts?: OverheadTrimOptions): Promise<OverheadTrimResult>

export type HotspotsGroupBy =
  | 'attribution'
  | 'bash'
  | 'bash-verb'
  | 'file'
  | 'subagent'
  | 'project'
  | 'findings';

export interface HotspotsOptions {
  session?: string;
  project?: string;
  since?: string;
  groupBy?: HotspotsGroupBy;
  patterns?: string[];
  /** Restrict to turns folded under a `workflowId` enrichment stamp. */
  workflow?: string;
  /** Provider allow-list (case-insensitive). */
  provider?: string[];
  /** Context:output ratio threshold for findings; defaults to 382. */
  contextOutputRatioThreshold?: number;
  /** Minimum session context-token volume for ratio findings; defaults to 1,000,000. */
  contextOutputMinTokens?: number | bigint;
  ledgerHome?: string;
}

export interface HotspotsFileRow {
  path: string;
  firstEmitTurnIndex: number;
  initialTokens: number | bigint;
  persistenceTokens: number | bigint;
  ridingTurns: number;
  totalCost: number;
}

export interface HotspotsBashRow {
  command: string | undefined;
  argsHash: string;
  callCount: number;
  initialTokens: number | bigint;
  persistenceTokens: number | bigint;
  totalCost: number;
}

export interface HotspotsBashVerbRow {
  verb: string;
  callCount: number;
  distinctCommands: number;
  initialTokens: number | bigint;
  persistenceTokens: number | bigint;
  avgPersistenceTurns: number;
  totalCost: number;
  topExamples: string[];
}

export interface HotspotsSubagentRow {
  subagentType: string;
  callCount: number;
  initialTokens: number | bigint;
  persistenceTokens: number | bigint;
  totalCost: number;
}

export interface HotspotsMcpServerRow {
  /** MCP server name (the `<server>` segment of `mcp__<server>__<tool>`). */
  server: string;
  callCount: number;
  initialTokens: number | bigint;
  persistenceTokens: number | bigint;
  ridingTurns: number;
  totalCost: number;
  /** Up to three representative tool basenames (cost desc, then name asc). */
  topTools: string[];
}

export interface HotspotsSessionTotal {
  sessionId: string;
  grandCost: number;
  attributedCost: number;
  unattributedCost: number;
  attributionMethod: 'sized' | 'even-split';
}

export interface HotspotsFidelityBlock {
  analyzed: number;
  excluded: number;
  summary: unknown;
  refused: boolean;
}

export interface HotspotsAttributionResult {
  kind: 'attribution';
  turnsAnalyzed: number;
  grandTotal: number;
  attributedTotal: number;
  unattributedTotal: number;
  attributionDegraded: boolean;
  sessions: HotspotsSessionTotal[];
  files: HotspotsFileRow[];
  bashVerbs: HotspotsBashVerbRow[];
  bash: HotspotsBashRow[];
  subagents: HotspotsSubagentRow[];
  mcpServers: HotspotsMcpServerRow[];
  fidelity: HotspotsFidelityBlock;
  refused?: boolean;
  refusalReason?: string;
}

export interface HotspotsBashResult { kind: 'bash'; rows: HotspotsBashRow[]; refused?: boolean; refusalReason?: string }
export interface HotspotsBashVerbResult { kind: 'bash-verb'; rows: HotspotsBashVerbRow[]; refused?: boolean; refusalReason?: string }
export interface HotspotsFileResult { kind: 'file'; rows: HotspotsFileRow[]; refused?: boolean; refusalReason?: string }
export interface HotspotsSubagentResult { kind: 'subagent'; rows: HotspotsSubagentRow[]; refused?: boolean; refusalReason?: string }

export interface HotspotsFinding {
  kind: string;
  severity: string;
  sessionId: string;
  title: string;
  estimatedSavings: { tokensPerSession?: number | bigint; usdPerSession?: number; [k: string]: unknown };
  /** Present when no model tariff exists and this finding is ranked by tokens. */
  pricingStatus?: 'unpriced';
  [k: string]: unknown;
}

export interface HotspotsFindingsResult {
  kind: 'findings';
  findings: HotspotsFinding[];
  summary: unknown;
}

export interface HotspotsProjectResult {
  kind: 'project';
  rows: Array<{
    project: string;
    totalTokens: number | bigint;
    totalCost: number | null;
    report: HotspotsAttributionResult | HotspotsFindingsResult;
  }>;
}

export type HotspotsResult =
  | HotspotsProjectResult
  | HotspotsAttributionResult
  | HotspotsBashResult
  | HotspotsBashVerbResult
  | HotspotsFileResult
  | HotspotsSubagentResult
  | HotspotsFindingsResult;

/**
 * Per-axis hotspot attribution + pattern-finding queries. Returns a
 * discriminated union — see `HotspotsResult`.
 */
export declare function hotspots(opts?: HotspotsOptions): Promise<HotspotsResult>

export type FidelityClass = 'full' | 'usage-only' | 'aggregate-only' | 'cost-only' | 'partial';

export interface FidelitySummaryShape {
  total: number;
  byClass: Record<FidelityClass, number>;
  unknown: number;
  missingCoverage: Record<string, number>;
}

export interface CompareExcludedBreakdown {
  total: number;
  aggregateOnly: number;
  costOnly: number;
  partial: number;
  usageOnly: number;
}

export interface CompareCellResult {
  model: string;
  category: string;
  turns: number;
  editTurns: number;
  oneShotTurns: number;
  pricedTurns: number;
  totalCost: number;
  costPerTurn: number | null;
  oneShotRate: number | null;
  cacheHitRate: number | null;
  medianRetries: number | null;
  noData: boolean;
  insufficientSample: boolean;
}

export interface CompareOptions {
  per?: 'request' | 'turn';
  models: string[];
  session?: string;
  project?: string;
  since?: string;
  workflow?: string;
  agent?: string;
  provider?: string[];
  /** Integer from 0 through 4,294,967,295 inclusive. */
  minSample?: number;
  minFidelity?: FidelityClass;
  ledgerHome?: string;
}

export interface CompareResult {
  /** Model-request count; `fidelity.summary.total` counts turn records. */
  analyzedTurns: number;
  minSample: number;
  models: string[];
  categories: string[];
  totals: Record<string, { turns: number; totalCost: number }>;
  cells: CompareCellResult[];
  fidelity: {
    minimum: FidelityClass;
    excluded: CompareExcludedBreakdown;
    summary: FidelitySummaryShape;
  };
}

/** Per-(model, activity) comparison shape. Powers `burn compare`. */
export declare function compare(opts: CompareOptions): Promise<CompareResult>
export declare function computeCompareExcluded(
  summary: FidelitySummaryShape,
  minimum: FidelityClass
): CompareExcludedBreakdown

// ---------------------------------------------------------------------------
// 2.x extensions — surfaces present in `relayburn-sdk` (the Rust crate)
// but not in the TS 1.x `packages/sdk/index.d.ts`. Pre-1.0 widening per
// the SDK shape rule; embedders that pinned to 1.x won't see these names.
// The 1.x `onLog` callback is intentionally omitted: it surfaced the
// archive-fallback path that no longer exists in the SQLite-native 2.x
// stack (see issue #374), so there is nothing to log.
// ---------------------------------------------------------------------------

export interface LedgerFreshnessOptions { ledgerHome?: string }
export interface LedgerFreshness {
  /** Unix epoch milliseconds of the most recent ledger mutation. */
  lastWriteAtMs?: number;
  /** Null when staleness warnings are disabled. */
  staleAfterMs: number | null;
  stale: boolean;
}

/** Inspect whether read/report data is older than the configured threshold. */
export declare function ledgerFreshness(opts?: LedgerFreshnessOptions): Promise<LedgerFreshness>

export interface SearchQueryOptions {
  /** FTS5 query string. Phrase, boolean, and prefix syntax supported. */
  query: string;
  /** Hit cap. Defaults to 25 when omitted. */
  limit?: number | bigint;
  /** Restrict to a single session_id. Omit to search all sessions. */
  sessionId?: string;
  ledgerHome?: string;
}

export interface SearchHit {
  sessionId: string;
  messageId: string;
  source: string;
  /** FTS5 BM25 rank (lower = better match). */
  rank: number;
  /** `<b>…</b>` marks matches. Source `&`, `<`, `>` use `&amp;`, `&lt;`, `&gt;`. */
  snippet: string;
}

export interface SearchResult {
  query: string;
  hits: SearchHit[];
}

/** FTS5-backed message-content search. 2.x extension over the TS surface. */
export declare function search(opts: SearchQueryOptions): Promise<SearchResult>

export interface ExportLedgerOptions { ledgerHome?: string }
export interface ExportStampsOptions { ledgerHome?: string }

/**
 * Stream every event row as a JSONL-shaped JSON object. Each value has
 * the form `{ v: 1, kind: '<kind>', record: <json> }`. 2.x extension.
 */
export declare function exportLedger(opts?: ExportLedgerOptions): Promise<unknown[]>

/** Stream every stamp row as a JSONL-shaped JSON object. 2.x extension. */
export declare function exportStamps(opts?: ExportStampsOptions): Promise<unknown[]>

/**
 * Tagged error code surfaced on the thrown JS `Error.code` property.
 * Sync verbs reject with one of these; the async `ingest` verb's
 * rejection currently sets `code: 'GenericFailure'` — see the binding
 * crate's `ingest` doc comment for the napi-rs-2.x rationale.
 *
 * The values are the literal strings written to `e.code`, matching the
 * Rust constants `SDK_ERROR_CODE` / `IO_ERROR_CODE` / `INVALID_ARGUMENT_ERROR_CODE`.
 */
export declare const BurnErrorCode: {
  readonly Sdk: 'BURN_SDK';
  readonly Io: 'BURN_IO';
  readonly InvalidArgument: 'BURN_INVALID_ARGUMENT';
};
export type BurnErrorCodeValue = (typeof BurnErrorCode)[keyof typeof BurnErrorCode];

/** Wire-value enum for `OverheadOptions.kind` and `OverheadTrimOptions.kind`. */
export declare const OverheadFileKind: {
  readonly ClaudeMd: 'claude-md';
  readonly AgentsMd: 'agents-md';
};

/** Wire-value enum for `HotspotsOptions.groupBy`. */
export declare const HotspotsGroupBy: {
  readonly Attribution: 'attribution';
  readonly Bash: 'bash';
  readonly BashVerb: 'bash-verb';
  readonly File: 'file';
  readonly Subagent: 'subagent';
  readonly Project: 'project';
  readonly Findings: 'findings';
};
