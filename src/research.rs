//! Local research inputs, reproducibility records and paired analyses.
use crate::{save as write, sha as hash_file};
use anyhow::Result;
use serde::Serialize;

mod comparison;
mod inventory;
mod ledger;
mod provenance;
mod revision;
mod study;
mod svg;
pub(crate) use revision::similarity;

const OUTPUT: &str = "paper_rewriting_output";

#[derive(clap::Subcommand)]
pub enum Commands {
    /// Index material names, sizes and modification times without reading their content.
    #[command(alias = "material_inventory")]
    MaterialInventory(inventory::Materials),
    /// Create a deduplicated index of local reference files.
    #[command(alias = "reference_inventory")]
    ReferenceInventory(inventory::References),
    /// Compare manuscript paragraphs and flag a potentially shallow revision.
    #[command(alias = "revision_audit")]
    RevisionAudit(revision::Revision),
    /// Record or verify SHA-256 snapshots for an operation (exit 3 on a miss).
    #[command(alias = "execution_receipt")]
    ExecutionReceipt(provenance::Receipt),
    /// Validate usage_ledger.jsonl and sum observed token counts by stage.
    #[command(alias = "usage_ledger")]
    UsageLedger(ledger::Ledger),
    /// Archive specific paper-relative files in a named revision without overwriting previous ones.
    #[command(alias = "preserve_figure_revision")]
    PreserveFigureRevision(provenance::Preserve),
    /// Compute a two-sided paired t-test on numeric CSV columns.
    Study(study::Pairs),
    /// Plot paired CSV observations as editable SVG and record provenance.
    #[command(alias = "figure")]
    Figures(study::Figure),
    /// Inspect text geometry in an SVG without executing its producer.
    #[command(alias = "figure_layout_probe")]
    FigureLayoutProbe(svg::Probe),
    /// Compare labelled SVG, PNG, JPEG or PDF views in a new PDF.
    #[command(alias = "figure_comparison")]
    FigureComparison(comparison::Comparison),
}

impl Commands {
    pub fn failure_code(&self) -> u8 {
        if matches!(self, Self::ExecutionReceipt(_)) {
            3
        } else {
            1
        }
    }

    pub fn run(self) -> Result<bool> {
        match self {
            Self::MaterialInventory(a) => a.run(),
            Self::ReferenceInventory(a) => a.run(),
            Self::RevisionAudit(a) => a.run(),
            Self::ExecutionReceipt(a) => a.run(),
            Self::UsageLedger(a) => a.run(),
            Self::PreserveFigureRevision(a) => a.run(),
            Self::Study(a) => a.run(),
            Self::Figures(a) => a.run(),
            Self::FigureLayoutProbe(a) => a.run(),
            Self::FigureComparison(a) => a.run(),
        }
    }
}

fn pretty(value: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string_pretty(value)? + "\n")
}

fn md(s: &str) -> String {
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}
