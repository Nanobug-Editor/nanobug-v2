//! Lazy horizontal checkpoints keep long comparison lines out of per-frame full scans.
use crate::ui::text::{TextSpacing, UNITS_PER_COLUMN};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
pub(super) struct Checkpoint {
    pub byte: usize,
    pub column: usize,
    pub units: usize,
}
struct Line {
    identity: (usize, usize, u64, (gpui::FontId, u32), usize),
    points: Vec<Checkpoint>,
    stride: usize,
}
#[derive(Clone, Copy)]
enum Target {
    Units(usize),
    Byte(usize),
}
impl Target {
    fn includes(self, point: Checkpoint) -> bool {
        match self {
            Self::Units(units) => point.units <= units,
            Self::Byte(byte) => point.byte <= byte,
        }
    }
}
#[derive(Default)]
pub(super) struct LineMetrics {
    lines: BTreeMap<usize, Line>,
}

impl LineMetrics {
    /// Measure only up to `target`, reusing glyph/tab-aware positions; keep bounded checkpoint storage.
    pub(super) fn checkpoint(
        &mut self,
        row: usize,
        text: &str,
        revision: u64,
        spacing: &TextSpacing,
        tabstop: usize,
        target: usize,
    ) -> Checkpoint {
        self.locate(row, text, revision, spacing, tabstop, Target::Units(target))
    }
    /// Caret positioning shares the same checkpoints; subsequent frames never rescan a long prefix.
    pub(super) fn byte_checkpoint(
        &mut self,
        row: usize,
        text: &str,
        revision: u64,
        spacing: &TextSpacing,
        tabstop: usize,
        target: usize,
    ) -> Checkpoint {
        self.locate(row, text, revision, spacing, tabstop, Target::Byte(target))
    }
    fn locate(
        &mut self,
        row: usize,
        text: &str,
        revision: u64,
        spacing: &TextSpacing,
        tabstop: usize,
        target: Target,
    ) -> Checkpoint {
        if !self.lines.contains_key(&row) && self.lines.len() >= 128 {
            self.lines.pop_first();
        }
        let identity = (
            text.as_ptr() as usize,
            text.len(),
            revision,
            spacing.metric_key(),
            tabstop,
        );
        let line = self.lines.entry(row).or_insert_with(|| Line {
            identity,
            points: vec![Checkpoint::default()],
            stride: 256 * UNITS_PER_COLUMN,
        });
        if line.identity != identity {
            *line = Line {
                identity,
                points: vec![Checkpoint::default()],
                stride: 256 * UNITS_PER_COLUMN,
            };
        }
        let origin = line.points[line
            .points
            .partition_point(|p| target.includes(*p))
            .saturating_sub(1)];
        let mut result = origin;
        for cell in spacing.buffer_cells(&text[origin.byte..], origin.byte, origin.column, tabstop)
        {
            let next = Checkpoint {
                byte: cell.byte + cell.text.len(),
                column: result.column + cell.columns,
                units: origin.units + cell.end,
            };
            if !target.includes(next) {
                break;
            }
            result = next;
            if result.units >= line.points.last().unwrap().units + line.stride {
                line.points.push(result);
                if line.points.len() > 4096 {
                    line.points = line.points.iter().step_by(2).copied().collect();
                    line.stride *= 2;
                }
            }
        }
        result
    }
}
