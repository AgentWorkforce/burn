//! Top-level clap derive root for the `burn` binary.
//!
//! Mirrors the global flag set of the TypeScript CLI (`packages/cli`):
//!
//! - `--json` toggles structured-output mode; honored by every read-path
//!   command via [`render::json::render_json`](crate::render::json::render_json).
//! - `--ledger-path <PATH>` overrides the resolved `RELAYBURN_HOME`
//!   directory for this invocation. Per-command handlers translate this
//!   into a `relayburn_sdk::LedgerOpenOptions::with_home(...)`.
//! - `--no-color` disables ANSI escape sequences in human-rendered
//!   output. Wave 2 commands branch on this when calling into the table
//!   renderer / colorized status output.
//!
//! Per-command flags (e.g. `--since`, `--by-tool`, `--top`) are NOT
//! defined here — they live on the individual `*Args` structs that the
//! Wave 2 fan-out PRs add to each `commands/*.rs`.

use std::path::PathBuf;

use clap::{Args as ClapArgs, Parser, Subcommand, ValueEnum};

/// Parsed top-level argv — what every command handler receives via
/// [`Args::globals`].
#[derive(Debug, Clone)]
pub struct GlobalArgs {
    /// Emit machine-readable JSON instead of human-formatted output.
    /// Read-path commands consult this when picking a renderer; error
    /// reporting also flips to a `{"error": ...}` JSON envelope.
    pub json: bool,
    /// Optional override for the relayburn home directory (the dir
    /// containing `burn.sqlite` + `content.sqlite`). When `None`,
    /// commands fall through to the SDK's env-var / `~/.agentworkforce/burn`
    /// resolution.
    pub ledger_path: Option<PathBuf>,
    /// Suppress ANSI color output. Honored by the table renderer and
    /// any human-formatted status messages.
    pub no_color: bool,
}

/// `burn` — token usage & cost attribution for agent CLIs.
#[derive(Debug, Parser)]
#[command(
    name = "burn",
    bin_name = "burn",
    about = "token usage & cost attribution for agent CLIs",
    long_about = None,
    version,
    propagate_version = true,
    // The TS CLI emits its own help block; clap's auto-generated one is
    // close enough for the scaffold and is what every Wave 2 PR will
    // extend with per-command flag docs.
    disable_help_subcommand = false,
)]
pub struct Args {
    /// Emit machine-readable JSON instead of human-formatted output.
    #[arg(long, global = true)]
    pub json: bool,

    /// Override the relayburn home directory (the dir containing
    /// `burn.sqlite` + `content.sqlite`). Defaults to `$RELAYBURN_HOME`
    /// or `~/.agentworkforce/burn`.
    #[arg(long, global = true, value_name = "PATH")]
    pub ledger_path: Option<PathBuf>,

    /// Disable ANSI color output.
    #[arg(long, global = true)]
    pub no_color: bool,

    #[command(subcommand)]
    pub command: Command,
}

impl Args {
    /// Bundle the global flags into a single struct passed to every
    /// command handler. Cheap clone — three small fields.
    pub fn globals(&self) -> GlobalArgs {
        GlobalArgs {
            json: self.json,
            ledger_path: self.ledger_path.clone(),
            no_color: self.no_color,
        }
    }
}

/// Top-level subcommand enum. One variant per binary subcommand, each
/// carrying its fully-typed `*Args` struct (`Summary(SummaryArgs)`, etc.)
/// and dispatched to the matching presenter in `main`.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Measure one explicit session artifact without discovery or a ledger.
    Measure(MeasureArgs),

    /// Diagnose one session's token spend without a ledger.
    Analyze(crate::commands::analyze::AnalyzeArgs),

    /// Aggregate session usage and cost.
    Summary(crate::commands::summary::SummaryArgs),

    /// Surface high-cost / high-overhead hotspots from the ledger.
    Hotspots(crate::commands::hotspots::HotspotsArgs),

    /// Estimate context overhead and (optionally) trim it.
    Overhead(OverheadArgs),

    /// Compare cost across two or more models on the same workload.
    Compare(CompareArgs),

    /// Inspect or rebuild derived state under `~/.agentworkforce/burn`.
    State(StateArgs),

    /// Enumerate sessions in the ledger.
    Sessions(SessionsArgs),

    /// Search ingested session content with SQLite FTS5.
    Search(SearchArgs),

    /// Visualize a session's inference flow as an SVG / Mermaid DAG.
    Flow(FlowArgs),

    /// Inspect or export stamps in the ledger.
    Stamps(StampsArgs),

    /// Sync session history and append new turns to the ledger.
    Ingest(IngestArgs),

    /// Stdio MCP server exposing read-only ledger queries for
    /// in-session self-query.
    #[command(name = "mcp-server")]
    McpServer(McpServerArgs),

    /// Check for, install, or configure `burn` self-updates.
    Update(UpdateArgs),
}

/// `burn search <query>` — full-text search over the content sidecar.
///
/// Use `--snippet` for excerpts in human output. JSON always includes
/// snippets with `<b>...</b>` around matches and HTML entities for
/// literal ampersands and angle brackets.
#[derive(Debug, Clone, ClapArgs)]
pub struct SearchArgs {
    /// FTS5 query. Supports phrases, boolean expressions, and prefix terms.
    #[arg(value_name = "QUERY")]
    pub query: String,

    /// Restrict matches to one session id.
    #[arg(long, value_name = "ID")]
    pub session: Option<String>,

    /// Maximum number of hits. Defaults to 25.
    #[arg(long, value_name = "N", value_parser = parse_search_limit)]
    pub limit: Option<std::num::NonZeroUsize>,

    /// Include highlighted content excerpts in human output.
    #[arg(long)]
    pub snippet: bool,
}

fn parse_search_limit(raw: &str) -> Result<std::num::NonZeroUsize, String> {
    let parsed = raw
        .parse::<u64>()
        .map_err(|_| "limit must be a positive integer".to_string())?;
    if parsed == 0 {
        return Err("limit must be greater than zero".into());
    }
    if parsed > i64::MAX as u64 {
        return Err(format!("limit must not exceed {}", i64::MAX));
    }
    let value =
        usize::try_from(parsed).map_err(|_| "limit is too large for this platform".to_string())?;
    std::num::NonZeroUsize::new(value).ok_or_else(|| "limit must be greater than zero".into())
}

#[derive(Debug, Clone, ClapArgs)]
pub struct MeasureArgs {
    /// Exact session source to parse. OpenCode expects its session metadata
    /// file inside a complete storage tree.
    #[arg(long, value_name = "PATH")]
    pub input: PathBuf,

    /// Harness format of the input artifact.
    #[arg(long, value_enum, value_name = "HARNESS")]
    pub harness: HarnessArg,

    /// Optional models.dev-compatible pricing overlay.
    #[arg(long, value_name = "PATH")]
    pub pricing: Option<PathBuf>,
}

/// A harness burn reads sessions from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum HarnessArg {
    #[value(name = "claude-code", alias = "claude")]
    ClaudeCode,
    Codex,
    Opencode,
    /// Cursor agent transcript.
    Cursor,
    /// Grok CLI session.
    Grok,
}

impl From<HarnessArg> for relayburn_sdk::Harness {
    fn from(value: HarnessArg) -> Self {
        match value {
            HarnessArg::ClaudeCode => relayburn_sdk::Harness::ClaudeCode,
            HarnessArg::Codex => relayburn_sdk::Harness::Codex,
            HarnessArg::Opencode => relayburn_sdk::Harness::Opencode,
            HarnessArg::Cursor => relayburn_sdk::Harness::Cursor,
            HarnessArg::Grok => relayburn_sdk::Harness::Grok,
        }
    }
}

/// Per-command flags for `burn update`.
///
/// Bare `burn update` upgrades to the latest published release through
/// whichever package manager installed the binary (npm or cargo). The
/// `toggle-auto-update` subcommand flips the on-launch update check that
/// every other command runs.
#[derive(Debug, Clone, ClapArgs)]
pub struct UpdateArgs {
    /// Report whether a newer release exists, but install nothing.
    #[arg(long, conflicts_with = "force")]
    pub check: bool,

    /// Reinstall the latest release even if already up to date.
    #[arg(long)]
    pub force: bool,

    #[command(subcommand)]
    pub action: Option<UpdateAction>,
}

/// Nested subcommand for `burn update`.
#[derive(Debug, Clone, Subcommand)]
pub enum UpdateAction {
    /// Turn the on-launch update check on or off (bare form flips it).
    #[command(name = "toggle-auto-update")]
    ToggleAutoUpdate(ToggleAutoUpdateArgs),
}

/// `burn update toggle-auto-update` flags. With neither `--on` nor
/// `--off`, the current setting is flipped.
#[derive(Debug, Clone, ClapArgs)]
pub struct ToggleAutoUpdateArgs {
    /// Force the on-launch check on.
    #[arg(long, conflicts_with = "off")]
    pub on: bool,

    /// Force the on-launch check off.
    #[arg(long)]
    pub off: bool,
}

/// Per-command flags for `burn ingest`.
///
/// Three modes, exactly one applies per invocation:
///
/// - No flags: sync the relayhistory store once, append what changed, exit.
/// - `--watch` (optionally with `--interval <MS>`): foreground loop driven
///   by [`relayburn_sdk::watch_ingest`].
/// - `--hook <HARNESS>`: stdin-driven hook entrypoint. Today only
///   `--hook claude` is supported.
///
/// `--quiet` is accepted in every mode and suppresses non-error stderr
/// breadcrumbs (progress spinner, watch banner, hook summary). One-shot
/// mode still writes its final summary line to stdout regardless.
///
/// `--watch` and `--hook` are mutually exclusive; the presenter rejects
/// the combination at runtime with exit 2 (matching TS).
#[derive(Debug, Clone, ClapArgs)]
pub struct IngestArgs {
    /// Stay running and ingest as sessions change.
    /// Mutually exclusive with `--hook`.
    #[arg(long)]
    pub watch: bool,

    /// Poll interval for `--watch` when filesystem events are off or
    /// unavailable, in milliseconds. Defaults to 1000. Ignored without
    /// `--watch`.
    #[arg(long, value_name = "MS")]
    pub interval: Option<u64>,

    /// Read a harness-specific hook payload from stdin and ingest the
    /// transcript it references. Today only `claude` is supported.
    /// Mutually exclusive with `--watch`.
    #[arg(long, value_name = "HARNESS")]
    pub hook: Option<String>,

    /// Suppress non-error stderr breadcrumbs (progress spinner, watch
    /// banner, and per-tick `[burn] ingest: …` summaries). Useful for
    /// hook callers so the surrounding tool invocation isn't blocked by
    /// a noisy pipeline, and for automation/cron drivers of `--watch` /
    /// one-shot mode. One-shot mode still writes its final summary line
    /// to stdout so pipelines can capture it.
    #[arg(long)]
    pub quiet: bool,

    /// Force the polling driver in `--watch` mode instead of the
    /// default filesystem-event driver. Use this on filesystems where
    /// FS events are unreliable (network mounts, some Docker setups).
    /// Ignored without `--watch`.
    #[arg(long, requires = "watch")]
    pub no_fsevents: bool,
}

/// Per-command flags for `burn mcp-server`. The stdio MCP server speaks
/// JSON-RPC 2.0 line-delimited frames over stdin/stdout and exposes the
/// read-only burn MCP tool catalog.
///
/// Global `--ledger-path` (on [`Args`]) is consulted as the SDK ledger
/// home. `--session-id` registers a default session id so MCP clients that
/// omit a session selector get a useful answer (the running agent's own
/// session).
#[derive(Debug, Clone, ClapArgs)]
pub struct McpServerArgs {
    /// Default sessionId used by sessionCost, summary, and hotspots when
    /// their session argument is omitted. Lets the host register the running
    /// agent's own session so it can self-query without knowing the id.
    #[arg(long = "session-id", value_name = "ID")]
    pub session_id: Option<String>,

    /// Emit protocol-level diagnostics to stderr. Off by default so a
    /// well-behaved client doesn't see unexpected noise on the channel.
    #[arg(long)]
    pub debug: bool,
}

/// Per-command flag set for `burn compare`. Mirrors
/// `packages/cli/src/commands/compare.ts` so the CLI surfaces match
/// byte-for-byte; see that file for the canonical help text.
///
/// The first positional argument is a comma-separated model list
/// (`claude-sonnet-4-6,claude-haiku-4-5`). The presenter rejects fewer
/// than two distinct models with exit code 2 and a stderr message; this
/// is enforced at runtime rather than by clap so we get the same error
/// message shape as the TS CLI (`burn compare: needs at least 2
/// models...`).
#[derive(Debug, Clone, ClapArgs)]
pub struct CompareArgs {
    /// Compare cost per Codex request (default) or per task turn.
    #[arg(long, default_value = "request", value_name = "request|turn")]
    pub per: relayburn_sdk::CountUnit,

    /// Comma-separated model list (e.g. `claude-sonnet-4-6,claude-haiku-4-5`).
    /// Required at runtime — see the struct doc comment for the
    /// minimum-models contract.
    #[arg(value_name = "MODELS")]
    pub models: Option<String>,

    /// Comma-separated list of effective providers to include
    /// (e.g. `synthetic,anthropic,openai`).
    #[arg(long, value_name = "LIST")]
    pub provider: Option<String>,

    /// Relative range (e.g. `24h`, `7d`, `4w`) or ISO timestamp.
    /// Defaults to all time.
    #[arg(long, value_name = "WHEN")]
    pub since: Option<String>,

    /// Filter by project path or git-canonical projectKey.
    #[arg(long, value_name = "PATH")]
    pub project: Option<String>,

    /// Filter by sessionId.
    #[arg(long, value_name = "ID")]
    pub session: Option<String>,

    /// Filter by stamped workflowId.
    #[arg(long, value_name = "ID")]
    pub workflow: Option<String>,

    /// Filter by stamped agentId.
    #[arg(long, value_name = "ID")]
    pub agent: Option<String>,

    /// Insufficient-sample threshold; cells below this get flagged in
    /// the coverage-notes block. Default 5.
    #[arg(long = "min-sample", value_name = "N")]
    pub min_sample: Option<u64>,

    /// Minimum fidelity class to include
    /// (`full | usage-only | aggregate-only | cost-only | partial`).
    /// Default `usage-only`.
    #[arg(long, value_name = "CLASS")]
    pub fidelity: Option<String>,

    /// Shorthand for `--fidelity partial`.
    #[arg(long = "include-partial")]
    pub include_partial: bool,

    /// Emit a stable CSV with one row per (model, category) pair.
    #[arg(long)]
    pub csv: bool,

    /// Accepted for TS CLI flag parity; a no-op against the Rust SDK,
    /// which is SQLite-native and has no archive layer to bypass.
    #[arg(long = "no-archive")]
    pub no_archive: bool,

    /// Emit a per-bucket time-series across the `--since` window instead of a
    /// single comparison. Duration grammar: `30s`, `5m` (minutes), `1h`, `1d`,
    /// `7d`. Note: small buckets thin each cell's sample, so `insufficientSample`
    /// trips more often.
    #[arg(long, value_name = "DURATION")]
    pub bucket: Option<String>,
}

/// `burn overhead [trim]` argument set. The top-level form takes the
/// shared `--project` / `--since` / `--kind` flags; the optional
/// `trim` subcommand layers on `--top` for recommendation count.
#[derive(Debug, ClapArgs)]
pub struct OverheadArgs {
    /// Project root to scan for overhead files (CLAUDE.md, .claude/CLAUDE.md,
    /// AGENTS.md). Defaults to the current working directory.
    #[arg(long, value_name = "PATH")]
    pub project: Option<PathBuf>,

    /// Time window to attribute over: a relative range (`24h`, `7d`,
    /// `4w`, `2m`) or an ISO timestamp. Defaults to all time.
    #[arg(long, value_name = "RANGE")]
    pub since: Option<String>,

    /// Narrow to a single overhead-file kind.
    #[arg(long, value_enum, value_name = "KIND")]
    pub kind: Option<OverheadKind>,

    #[command(subcommand)]
    pub action: Option<OverheadAction>,
}

/// CLI-facing mirror of [`relayburn_sdk::OverheadFileKind`]. Lives here
/// so the SDK enum doesn't have to take a `clap` dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OverheadKind {
    #[value(name = "claude-md")]
    ClaudeMd,
    #[value(name = "agents-md")]
    AgentsMd,
}

impl From<OverheadKind> for relayburn_sdk::OverheadFileKind {
    fn from(k: OverheadKind) -> Self {
        match k {
            OverheadKind::ClaudeMd => relayburn_sdk::OverheadFileKind::ClaudeMd,
            OverheadKind::AgentsMd => relayburn_sdk::OverheadFileKind::AgentsMd,
        }
    }
}

/// `burn overhead <action>`.
#[derive(Debug, Subcommand)]
pub enum OverheadAction {
    /// Surface trim recommendations for the highest-cost sections of
    /// each overhead file. Recommendations only — `burn` never
    /// modifies the source files.
    Trim(OverheadTrimArgs),
    /// Per-inference context-window deltas: "what blew up my context
    /// between inference N and inference N+1?" See AgentWorkforce/burn#432.
    Deltas(OverheadDeltasArgs),
}

/// `burn overhead trim` flags layered on top of [`OverheadArgs`].
#[derive(Debug, ClapArgs)]
pub struct OverheadTrimArgs {
    /// Project root to scan for overhead files. Defaults to the current
    /// working directory.
    #[arg(long, value_name = "PATH")]
    pub project: Option<PathBuf>,

    /// Time window to attribute over: a relative range (`24h`, `7d`,
    /// `4w`, `2m`) or an ISO timestamp. Defaults to all time.
    #[arg(long, value_name = "RANGE")]
    pub since: Option<String>,

    /// Narrow to a single overhead-file kind.
    #[arg(long, value_enum, value_name = "KIND")]
    pub kind: Option<OverheadKind>,

    /// Number of recommendations per file. Defaults to 3.
    #[arg(long, value_name = "N")]
    pub top: Option<u64>,
}

/// `burn overhead deltas` flags layered on top of [`OverheadArgs`].
#[derive(Debug, ClapArgs)]
pub struct OverheadDeltasArgs {
    /// Restrict ledger sessions to this project. Relative paths are resolved
    /// from the current working directory. Defaults to all projects.
    #[arg(long, value_name = "PATH")]
    pub project: Option<PathBuf>,

    /// Inclusive lower bound for the current inference in each delta: a
    /// relative range (`24h`, `7d`, `4w`, `2m`) or an ISO timestamp. The
    /// preceding baseline inference may be older. Defaults to all time.
    #[arg(long, value_name = "RANGE")]
    pub since: Option<String>,

    /// Restrict to a single session id. When unset, every session in the
    /// ledger window contributes.
    #[arg(long, value_name = "ID")]
    pub session: Option<String>,

    /// Row cap. Defaults to 20.
    #[arg(long, value_name = "N")]
    pub top: Option<u32>,

    /// Hide deltas below this many tokens. Defaults to 1000 (the noise
    /// floor). Compaction rows always show through regardless.
    #[arg(long, value_name = "TOKENS")]
    pub min_delta: Option<u64>,

    /// Rail filter: `main` (top-level conversation), `subagent`, or
    /// `all` (default).
    #[arg(long, value_enum, value_name = "RAIL", default_value = "all")]
    pub owner: OverheadDeltasOwner,

    /// Expand intervening steps in the human table. Without this, only
    /// the driver step is shown per row.
    #[arg(long)]
    pub explain: bool,
}

/// CLI-facing mirror of [`relayburn_sdk::ContextDeltaOwnerFilter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OverheadDeltasOwner {
    All,
    Main,
    Subagent,
}

impl From<OverheadDeltasOwner> for relayburn_sdk::ContextDeltaOwnerFilter {
    fn from(o: OverheadDeltasOwner) -> Self {
        match o {
            OverheadDeltasOwner::All => relayburn_sdk::ContextDeltaOwnerFilter::All,
            OverheadDeltasOwner::Main => relayburn_sdk::ContextDeltaOwnerFilter::Main,
            OverheadDeltasOwner::Subagent => relayburn_sdk::ContextDeltaOwnerFilter::Subagent,
        }
    }
}

// ---------------------------------------------------------------------------
// `burn state` — typed args + nested subcommand
// ---------------------------------------------------------------------------

/// `burn state [...]` — derived-state inspection / maintenance verbs.
/// Mirrors the TS surface in `packages/cli/src/commands/state.ts`:
///
/// - `burn state status` (default when no subcommand): print the row /
///   file / archive_state report.
/// - `burn state rebuild <target>`: drop derivable tables so the next
///   ingest rebuilds them from the relayhistory store.
/// - `burn state prune`: TTL-based content sidecar prune.
/// - `burn state reset`: wipe derived state and (optionally) re-ingest.
#[derive(Debug, Clone, ClapArgs)]
pub struct StateArgs {
    #[command(subcommand)]
    pub command: Option<StateSubcommand>,
}

/// Nested subcommand for `burn state`. `None` (no positional) is treated
/// as `Status` to match the TS default.
#[derive(Debug, Clone, Subcommand)]
pub enum StateSubcommand {
    /// Print derived-artifact status: file paths, sizes, row counts,
    /// archive-state metadata, resolved retention config.
    Status(StateStatusArgs),

    /// Drop derived ledger artifacts so the next ingest rebuilds them from session history.
    Rebuild(StateRebuildArgs),

    /// Prune expired content sidecars below the TTL window.
    Prune(StatePruneArgs),

    /// Wipe derived state under `$RELAYBURN_HOME` (and optionally
    /// re-ingest from session history).
    Reset(StateResetArgs),

    /// Print a cheap polling fingerprint over `turns`:
    /// `{count}:{maxMtimeUnix}:{totalBytes}`. Suitable for shell-level
    /// poll loops — `while [[ $(burn state fingerprint) != $LAST ]]; do …`.
    Fingerprint(StateFingerprintArgs),
}

/// `burn state status` — flags. `--json` is global and lives on
/// [`Args::json`]; nothing local today, but keep an args struct so
/// future flags (`--minimal`, `--quiet`) land without churning the
/// dispatch sig.
#[derive(Debug, Clone, ClapArgs, Default)]
pub struct StateStatusArgs {}

/// `burn state rebuild` — drop and replay derivable artifacts.
#[derive(Debug, Clone, ClapArgs)]
pub struct StateRebuildArgs {
    #[command(subcommand)]
    pub target: StateRebuildTarget,
}

#[derive(Debug, Clone, Subcommand)]
pub enum StateRebuildTarget {
    /// Rebuild the derivable tables from session history.
    /// In the 2.0 SQLite layout there is one rebuild path
    /// (`rebuild_derivable`) which drops + replays every derivable
    /// table — `index`, `classify`, `content`, `archive`, and `all`
    /// all collapse onto the same SQL transaction.
    Index,
    /// Drop every derivable table and stage them for re-ingest.
    /// Classification happens at ingest time
    /// (`reader/classifier.rs`), so follow with `burn ingest` to
    /// repopulate the derivable tables with fresh classifications.
    Classify,
    /// Re-derive content rows from session history.
    Content,
    /// Apply / rebuild the archive_state metadata.
    Archive,
    /// Run content + index + classify + archive in one pass.
    All,
}

#[derive(Debug, Clone, ClapArgs, Default)]
pub struct StatePruneArgs {
    /// Override the configured retention window. Accepts a number
    /// (days) or the literal `forever`.
    #[arg(long)]
    pub days: Option<String>,
}

#[derive(Debug, Clone, ClapArgs, Default)]
pub struct StateResetArgs {
    /// Actually delete. Without this flag, reset is a dry-run.
    #[arg(long)]
    pub force: bool,
    /// After a successful `--force` wipe, re-ingest every session from
    /// session history. Only meaningful with `--force`; clap rejects
    /// `--reingest` on its own so a typo can't silently no-op.
    #[arg(long, requires = "force")]
    pub reingest: bool,
}

/// `burn state fingerprint` — print the polling fingerprint.
///
/// At most one of `--session` / `--project` may be passed; pass neither
/// to fingerprint every session.
#[derive(Debug, Clone, ClapArgs, Default)]
pub struct StateFingerprintArgs {
    /// Restrict to a single `session_id`.
    #[arg(long, conflicts_with = "project")]
    pub session: Option<String>,
    /// Restrict to rows whose `project` (or normalized `project_key`)
    /// matches this path string.
    #[arg(long, conflicts_with = "session")]
    pub project: Option<std::path::PathBuf>,
}

// ---------------------------------------------------------------------------
// `burn sessions` — typed args + nested subcommand
// ---------------------------------------------------------------------------

/// `burn sessions [...]` — session enumeration verbs.
///
/// Today the only nested verb is `list`, which prints recent sessions
/// most-recent first so callers can find a session id to feed into
/// `burn summary --session <id>` / `burn hotspots --session <id>`.
/// The args struct exists so future verbs (`show`, `tag`, …) can land
/// without churning the dispatcher.
#[derive(Debug, Clone, ClapArgs)]
pub struct SessionsArgs {
    #[command(subcommand)]
    pub command: SessionsSubcommand,
}

/// Nested subcommand for `burn sessions`. Required (no positional default)
/// — the subcommand surface is small enough that `burn sessions` on its
/// own is more confusing than `burn sessions list` would be helpful.
#[derive(Debug, Clone, Subcommand)]
pub enum SessionsSubcommand {
    /// Print a table of recent sessions (most-recent first).
    List(SessionsListArgs),
}

/// `burn sessions list` — flags. `--json`, `--ledger-path`, `--no-color`
/// are inherited via [`Args`].
#[derive(Debug, Clone, ClapArgs)]
pub struct SessionsListArgs {
    /// Slice the ledger to events at or after `<since>`. Accepts either an
    /// ISO timestamp or a relative range (`24h`, `7d`, `4w`, `2m`).
    /// Defaults to `7d` so the table is bounded for a typical "what did
    /// I run recently" lookup; pass an explicit value (e.g. `--since 30d`)
    /// to widen the window.
    #[arg(long, value_name = "WHEN")]
    pub since: Option<String>,

    /// Restrict to a single project (matches `project` or `projectKey`).
    #[arg(long, value_name = "PROJECT")]
    pub project: Option<String>,

    /// Case-insensitive substring filter. Matched against `session_id` and
    /// the resolved project label.
    #[arg(long, value_name = "PATTERN")]
    pub grep: Option<String>,

    /// Row cap. Defaults to 20.
    #[arg(long, value_name = "N")]
    pub limit: Option<u64>,
}

// ---------------------------------------------------------------------------
// `burn stamps` — typed args + nested subcommand
// ---------------------------------------------------------------------------

/// `burn stamps [...]` — stamp inspection / export verbs.
///
/// Today the only nested verb is `export`, which dumps the stamps table
/// as JSONL to stdout or a file for backup / version-control workflows.
/// The args struct exists so future verbs (`import`, `show`, …) can land
/// without churning the dispatcher.
#[derive(Debug, Clone, ClapArgs)]
pub struct StampsArgs {
    #[command(subcommand)]
    pub command: StampsSubcommand,
}

/// Nested subcommand for `burn stamps`. Required (no positional default)
/// — the subcommand surface is small enough that `burn stamps` on its
/// own is more confusing than `burn stamps export` would be helpful.
#[derive(Debug, Clone, Subcommand)]
pub enum StampsSubcommand {
    /// Export the stamps table as JSONL to stdout (default) or a file.
    Export(StampsExportArgs),
}

/// `burn stamps export` — flags. `--json`, `--ledger-path`, `--no-color`
/// are inherited via [`Args`].
#[derive(Debug, Clone, ClapArgs)]
pub struct StampsExportArgs {
    /// Output file path. If `-` (default) or omitted, streams JSONL to stdout.
    /// Otherwise, writes to the specified file.
    #[arg(short, long, value_name = "PATH")]
    pub out: Option<String>,
}

// ---------------------------------------------------------------------------
// `burn flow` — inference-flow DAG visualization
// ---------------------------------------------------------------------------

/// `burn flow --session <id>` — render a session's inference-flow DAG.
///
/// Default: emit a Mermaid `graph LR` block to stdout (handy for pasting
/// into PR descriptions and markdown notes). Pass `--output flow.svg` to
/// write an SVG to disk instead, or `--json` for the raw `FlowGraph`
/// projection for downstream tooling.
///
/// `--mermaid` forces Mermaid output to stdout even when `--output` is
/// set; this is how you snapshot Mermaid alongside an SVG render.
///
/// `--serve` (local web view) is intentionally not in scope for this
/// command yet — see the follow-up issue.
#[derive(Debug, Clone, ClapArgs)]
pub struct FlowArgs {
    /// Session id to render. Required — the flow view is single-session.
    #[arg(long, value_name = "ID")]
    pub session: String,

    /// Write SVG to this path. Without `--output` (and without
    /// `--mermaid` / `--json`), Mermaid is emitted to stdout.
    #[arg(long, short = 'o', value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// Force Mermaid output to stdout regardless of `--output`. Useful
    /// for piping both an SVG file and a Mermaid block in one
    /// invocation: `burn flow --session ... --output flow.svg --mermaid`.
    #[arg(long)]
    pub mermaid: bool,

    /// Cap the number of turns rendered. Defaults to 50 — 200-turn
    /// sessions get too wide to read in static SVG / Mermaid. Pass
    /// `0` to disable the cap.
    #[arg(long, value_name = "N")]
    pub max_turns: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::parse_search_limit;

    #[test]
    fn search_limit_accepts_the_sqlite_maximum_and_rejects_beyond() {
        let max = i64::MAX.to_string();
        assert_eq!(
            parse_search_limit(&max).map(|n| n.get() as u64),
            Ok(i64::MAX as u64)
        );
        let beyond = (i64::MAX as u64 + 1).to_string();
        assert!(parse_search_limit(&beyond).is_err());
        assert!(parse_search_limit("0").is_err());
        assert!(parse_search_limit("-1").is_err());
    }
}
