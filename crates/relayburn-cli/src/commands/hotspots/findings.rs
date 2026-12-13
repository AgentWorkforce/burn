use super::human::truncate;
use super::FindingsView;
use crate::render::format::{format_uint, format_usd, render_table};
use crate::render::stdout::write_stdout;
use relayburn_sdk::{FindingPricingStatus, WasteFinding, WasteSeverity};

pub(super) fn emit_findings(
    findings: &[WasteFinding],
    view: FindingsView,
    limit: usize,
) -> std::io::Result<()> {
    match view {
        FindingsView::Unified => emit_findings_unified(findings),
        FindingsView::Grouped => emit_findings_grouped(findings, limit),
    }
}

fn emit_findings_unified(findings: &[WasteFinding]) -> std::io::Result<()> {
    let mut out: Vec<String> = Vec::new();
    out.push(String::new());
    out.push(format!("findings: {}", format_uint(findings.len() as u64)));
    out.push(String::new());
    if findings.is_empty() {
        out.push("  (no hotspot findings)".to_string());
        out.push(String::new());
        write_stdout(&out.join("\n"))?;
        return Ok(());
    }
    let mut rows: Vec<Vec<String>> = vec![vec![
        "severity".into(),
        "kind".into(),
        "session".into(),
        "usd".into(),
        "title".into(),
    ]];
    for f in findings {
        let usd = finding_cost_label(f);
        rows.push(vec![
            severity_label(f.severity).to_string(),
            f.kind.clone(),
            f.session_id.chars().take(8).collect(),
            usd,
            truncate(&f.title, 80),
        ]);
    }
    out.push(render_table(&rows));
    out.push(String::new());
    write_stdout(&out.join("\n"))
}

fn emit_findings_grouped(findings: &[WasteFinding], limit: usize) -> std::io::Result<()> {
    let mut out: Vec<String> = Vec::new();
    out.push(String::new());
    out.push(format!("findings: {}", format_uint(findings.len() as u64)));
    out.push(String::new());
    if findings.is_empty() {
        out.push("  (no hotspot findings)".to_string());
        out.push(String::new());
        write_stdout(&out.join("\n"))?;
        return Ok(());
    }
    // Group by detector kind, preserving severity-sorted order of the
    // sdk-emitted slice. Within each group we cap at `limit`.
    use std::collections::BTreeMap;
    let mut groups: BTreeMap<&str, Vec<&WasteFinding>> = BTreeMap::new();
    for f in findings {
        groups.entry(f.kind.as_str()).or_default().push(f);
    }
    for (kind, items) in &groups {
        out.push(format!("{} ({})", kind, format_uint(items.len() as u64)));
        let mut rows: Vec<Vec<String>> = vec![vec![
            "severity".into(),
            "session".into(),
            "usd".into(),
            "title".into(),
        ]];
        for f in items.iter().take(limit) {
            let usd = finding_cost_label(f);
            rows.push(vec![
                severity_label(f.severity).to_string(),
                f.session_id.chars().take(8).collect(),
                usd,
                truncate(&f.title, 70),
            ]);
        }
        out.push(render_table(&rows));
        out.push(String::new());
    }
    write_stdout(&out.join("\n"))
}

fn finding_cost_label(finding: &WasteFinding) -> String {
    match finding.pricing_status {
        FindingPricingStatus::Unpriced => "unpriced".to_string(),
        FindingPricingStatus::Priced => finding
            .estimated_savings
            .usd_per_session
            .map(format_usd)
            .unwrap_or_else(|| "—".to_string()),
    }
}

fn severity_label(s: WasteSeverity) -> &'static str {
    match s {
        WasteSeverity::High => "high",
        WasteSeverity::Warn => "warn",
        WasteSeverity::Info => "info",
    }
}
