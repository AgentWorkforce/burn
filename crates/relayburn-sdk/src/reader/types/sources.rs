//! Harness identities and stable wire labels shared by Burn records.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The source of a ledger record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    /// Claude Code session.
    ClaudeCode,
    /// Codex session.
    Codex,
    /// OpenCode session.
    Opencode,
    /// Cursor agent transcript.
    Cursor,
    /// Grok CLI session.
    Grok,
    /// GitHub Copilot CLI session.
    CopilotCli,
    /// Direct Anthropic API usage.
    AnthropicApi,
    /// Direct OpenAI API usage.
    OpenaiApi,
    /// Direct Gemini API usage.
    GeminiApi,
}

impl SourceKind {
    /// Kebab-case label as emitted on the wire (matches `#[serde(rename_all = "kebab-case")]`).
    pub fn wire_str(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Cursor => "cursor",
            Self::Grok => "grok",
            Self::CopilotCli => "copilot-cli",
            Self::AnthropicApi => "anthropic-api",
            Self::OpenaiApi => "openai-api",
            Self::GeminiApi => "gemini-api",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.wire_str())
    }
}

/// The evidence identifying a session or its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelationshipSourceKind {
    /// Claude Code session.
    ClaudeCode,
    /// Codex session.
    Codex,
    /// OpenCode session.
    Opencode,
    /// Cursor agent transcript.
    Cursor,
    /// Grok CLI session.
    Grok,
    /// GitHub Copilot CLI session.
    CopilotCli,
    /// Direct Anthropic API usage.
    AnthropicApi,
    /// Direct OpenAI API usage.
    OpenaiApi,
    /// Direct Gemini API usage.
    GeminiApi,
    /// Delegation identified from a launcher stamp.
    SpawnEnv,
    /// Native Claude Code subagent relationship.
    NativeClaude,
    /// Native OpenCode parent relationship.
    NativeOpencode,
    /// Delegation with a child session id reported by Grok.
    NativeGrok,
}

impl RelationshipSourceKind {
    /// Kebab-case label as emitted on the wire.
    pub fn wire_str(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Cursor => "cursor",
            Self::Grok => "grok",
            Self::CopilotCli => "copilot-cli",
            Self::AnthropicApi => "anthropic-api",
            Self::OpenaiApi => "openai-api",
            Self::GeminiApi => "gemini-api",
            Self::SpawnEnv => "spawn-env",
            Self::NativeClaude => "native-claude",
            Self::NativeOpencode => "native-opencode",
            Self::NativeGrok => "native-grok",
        }
    }
}

impl fmt::Display for RelationshipSourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.wire_str())
    }
}

/// Coarse harness identity. Mirrors `SourceKind` but exists as a separate type
/// because some downstream consumers (CLI/SDK) want to talk about a "harness"
/// without forcing an opinion on the underlying log format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    /// Claude Code session.
    ClaudeCode,
    /// Codex session.
    Codex,
    /// OpenCode session.
    Opencode,
    /// Cursor agent transcript.
    Cursor,
    /// Grok CLI session.
    Grok,
}

impl Harness {
    /// Stable harness label in session reports.
    pub fn wire_str(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Cursor => "cursor",
            Self::Grok => "grok",
        }
    }
}

impl fmt::Display for Harness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.wire_str())
    }
}
