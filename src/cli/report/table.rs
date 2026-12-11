//! The dimension table: one row per dimension, plus a totals row for multi-dimension runs.

use std::fmt::Write as _;

use console::style;
use rori::{ChunkStats, Config, ProcessingResult};

use crate::cli::report::INDENT;
use crate::cli::report::summary::thousands;

/// One row of the result table. Every cell is pre-formatted, so the table only has to align them.
struct Row {
    label: String,
    regions: String,
    chunks: String,
    inhabited: String,
    compacted: String,
    deleted: String,
    failed: String,
}

impl Row {
    fn new(
        label: &str,
        regions: usize,
        compacted: usize,
        deleted: usize,
        failed: usize,
        chunks: ChunkStats,
    ) -> Self {
        Self {
            label: label.to_owned(),
            regions: thousands(regions as u64),
            chunks: thousands(u64::from(chunks.total)),
            inhabited: format!(
                "{} ({:.1}%)",
                thousands(u64::from(chunks.inhabited)),
                chunks.inhabited_percentage()
            ),
            compacted: thousands(compacted as u64),
            deleted: thousands(deleted as u64),
            failed: thousands(failed as u64),
        }
    }

    fn cells(&self, show_failed: bool) -> Vec<&str> {
        let mut cells = vec![
            self.label.as_str(),
            self.regions.as_str(),
            self.chunks.as_str(),
            self.inhabited.as_str(),
            self.compacted.as_str(),
            self.deleted.as_str(),
        ];
        if show_failed {
            cells.push(self.failed.as_str());
        }
        cells
    }
}

/// Renders the result table, labelling the action columns for a dry run.
pub(super) fn table(result: &ProcessingResult, config: &Config) -> String {
    let (compacted_label, deleted_label) = if config.dry_run {
        ("Compact", "Delete")
    } else {
        ("Compacted", "Deleted")
    };
    let show_failed = !result.failures.is_empty();
    let with_total = result.dimensions.len() > 1;

    let mut rows: Vec<Row> = result
        .dimensions
        .iter()
        .map(|dimension| {
            Row::new(
                dimension.dimension.name(),
                dimension.total_regions,
                dimension.compacted_regions,
                dimension.deleted_regions,
                dimension.failures.len(),
                dimension.total_chunk_stats,
            )
        })
        .collect();

    if with_total {
        rows.push(Row::new(
            "Total",
            result.total_regions,
            result.compacted_regions,
            result.deleted_regions,
            result.failures.len(),
            result.total_chunk_stats,
        ));
    }

    let mut header = vec![
        "Dimension",
        "Regions",
        "Chunks",
        "Inhabited",
        compacted_label,
        deleted_label,
    ];
    if show_failed {
        header.push("Failed");
    }

    let cells: Vec<Vec<&str>> = rows.iter().map(|row| row.cells(show_failed)).collect();
    render(&header, &cells, with_total)
}

/// Aligns the header and the rows into a table, and marks the totals row.
fn render(header: &[&str], rows: &[Vec<&str>], with_total: bool) -> String {
    let mut widths: Vec<usize> = header.iter().map(|cell| cell.chars().count()).collect();
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }

    let mut out = String::new();
    let header_line = line(header, &widths);
    let _ = writeln!(out, "{INDENT}{}", style(&header_line).bold());
    for (index, row) in rows.iter().enumerate() {
        let text = line(row, &widths);
        if with_total && index + 1 == rows.len() {
            let _ = writeln!(out, "{INDENT}{}", style("─".repeat(text.len())).dim());
            let _ = writeln!(out, "{INDENT}{}", style(text).bold());
        } else {
            let _ = writeln!(out, "{INDENT}{text}");
        }
    }
    out
}

/// Joins one row's cells, right-aligning everything but the label.
fn line(cells: &[&str], widths: &[usize]) -> String {
    let mut out = String::new();
    for (index, cell) in cells.iter().enumerate() {
        let padding = widths[index].saturating_sub(cell.chars().count());
        if index > 0 {
            out.push_str("   ");
            out.push_str(&" ".repeat(padding));
        }
        out.push_str(cell);
        if index == 0 {
            out.push_str(&" ".repeat(padding));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_right_aligns_numbers_under_their_headers() {
        // Styling would embed escape codes in the comparisons below. The setting is
        // process-wide, and no other test renders styled output.
        console::set_colors_enabled(false);

        let header = ["Dimension", "Regions", "Failed"];
        let rows = vec![
            vec!["Overworld", "222", "3"],
            vec!["End", "8", "0"],
            vec!["Total", "230", "3"],
        ];
        let rendered = render(&header, &rows, true);
        let lines: Vec<&str> = rendered.lines().collect();

        assert_eq!(lines[0], "  Dimension   Regions   Failed");
        assert_eq!(lines[1], "  Overworld       222        3");
        assert_eq!(lines[2], "  End               8        0");
        assert!(
            lines[3].starts_with("  ───"),
            "expected a rule: {}",
            lines[3]
        );
        assert_eq!(lines[4], "  Total           230        3");
    }
}
