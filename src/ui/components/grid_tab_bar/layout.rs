use std::ops::Range;

/// How to grow or retain a contiguous strip around the active tab.
pub(crate) enum TabGrowth {
    Narrowest,
    LeftFirst,
    /// Preserve the previous first tab until it crowds the active one.
    Retain(usize),
    /// Retain visible tabs, revealing an outside active tab without filling farther past it.
    /// When they no longer fit, discard tabs from the opposite edge of that navigation.
    RetainRange(Range<usize>),
}

pub(crate) enum TabAlign {
    Start,
    End,
    Fill,
}

/// Placement policies chosen by the enclosing tab strip.
pub(crate) struct TabOptions {
    pub(crate) gap: usize,
    /// Extra layout units on each side that belong to a tab's pointer target.
    pub(crate) hit_padding: usize,
    /// Leave this much of the active caption visible before offering overflow arrows.
    pub(crate) minimum: usize,
    pub(crate) growth: TabGrowth,
    pub(crate) align: TabAlign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabKind {
    Tab(usize),
    Gap,
    Before { count: usize, target: usize },
    After { count: usize, target: usize },
}

/// A caption, separator or overflow arrow, measured in the caller's layout units.
pub(crate) struct TabSlot {
    pub(crate) kind: TabKind,
    pub(crate) columns: Range<usize>,
    pub(crate) hit: Range<usize>,
}

impl TabSlot {
    pub(crate) fn target(&self) -> Option<usize> {
        match self.kind {
            TabKind::Tab(index) => Some(index),
            TabKind::Before { target, .. } | TabKind::After { target, .. } => Some(target),
            TabKind::Gap => None,
        }
    }
}

/// One measured strip for drawing, hit testing and retaining the first visible tab.
pub(crate) struct GridTabBar {
    pub(crate) visible: Range<usize>,
    pub(crate) slots: Vec<TabSlot>,
}

/// Decimal count, arrow and one separating blank.
fn counter(count: usize) -> usize {
    count.checked_ilog10().map_or(0, |power| power as usize + 3)
}

impl GridTabBar {
    /// Measure only adjacent candidate widths; the active tab may be shortened in a narrow viewport.
    pub(crate) fn fit(
        count: usize,
        width: impl Fn(usize) -> usize,
        active: usize,
        columns: Range<usize>,
        options: TabOptions,
    ) -> Self {
        Self::fit_in_units(count, width, active, columns, options, 1)
    }

    /// Fit `count` tabs with measured `width`, zero-based `active` and placement `options`.
    /// `columns`, widths and option distances share the same units; `units_per_column` is positive
    /// and scales overflow counters and the separator's inert center for fractional-column layouts.
    pub(crate) fn fit_in_units(
        count: usize,
        width: impl Fn(usize) -> usize,
        active: usize,
        columns: Range<usize>,
        options: TabOptions,
        units_per_column: usize,
    ) -> Self {
        debug_assert!(units_per_column > 0);
        Self::fit_with_counter(
            count,
            width,
            active,
            columns,
            options,
            units_per_column,
            |count| counter(count) * units_per_column,
        )
    }

    /// Fit tabs using the caller's measured `counter` width for a hidden count (zero means absent).
    /// Other arguments use the same units and semantics as `fit_in_units`.
    pub(crate) fn fit_with_counter(
        count: usize,
        width: impl Fn(usize) -> usize,
        active: usize,
        columns: Range<usize>,
        options: TabOptions,
        units_per_column: usize,
        counter: impl Fn(usize) -> usize,
    ) -> Self {
        debug_assert!(units_per_column > 0);
        if count == 0 || columns.is_empty() {
            return Self {
                visible: 0..0,
                slots: Vec::new(),
            };
        }
        let budget = columns.len();
        let gap = options.gap;
        let active = active.min(count - 1);
        let mut start = match &options.growth {
            TabGrowth::Retain(first) => (*first).min(active),
            TabGrowth::RetainRange(visible) => visible.start.min(active),
            _ => active,
        };
        let mut end = match &options.growth {
            TabGrowth::RetainRange(visible) => visible.end.max(active + 1).min(count),
            _ => active + 1,
        };
        let mut used = (start..end).map(&width).sum::<usize>() + (end - start - 1) * gap;
        let fits = |start: usize, end: usize, used: usize| {
            used + counter(start) + counter(count - end) <= budget
        };
        while !fits(start, end, used) {
            let trim_right = matches!(&options.growth,
                TabGrowth::RetainRange(visible) if active < visible.end)
                && end > active + 1;
            if trim_right {
                end -= 1;
                used -= width(end) + gap;
            } else if start < active {
                used -= width(start) + gap;
                start += 1;
            } else {
                break;
            }
        }
        loop {
            if matches!(options.growth, TabGrowth::RetainRange(_)) {
                break;
            }
            let left = start
                .checked_sub(1)
                .map(&width)
                .filter(|add| fits(start - 1, end, used + gap + add));
            let right = (end < count)
                .then(|| width(end))
                .filter(|add| fits(start, end + 1, used + gap + add));
            let take_left = match (left, right) {
                (None, None) => break,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some(a), Some(b)) => match options.growth {
                    TabGrowth::Narrowest => a <= b,
                    TabGrowth::LeftFirst => true,
                    TabGrowth::Retain(_) => false,
                    TabGrowth::RetainRange(_) => unreachable!(),
                },
            };
            if take_left {
                start -= 1;
                used += gap + width(start);
            } else {
                used += gap + width(end);
                end += 1;
            }
        }

        let room = budget.saturating_sub(options.minimum.min(used));
        let left = counter(start);
        let left = if left <= room { left } else { 0 };
        let right = counter(count - end);
        let right = if right <= room - left { right } else { 0 };
        let mut x = match options.align {
            TabAlign::End => columns
                .end
                .saturating_sub(used.min(budget - left - right) + left + right),
            _ => columns.start,
        };
        let limit = columns.end - right;
        let mut slots = Vec::new();
        if left > 0 {
            let columns = x..x + left;
            slots.push(TabSlot {
                kind: TabKind::Before {
                    count: start,
                    target: start - 1,
                },
                hit: columns.clone(),
                columns,
            });
            x += left;
        }
        for index in start..end {
            if index != start {
                slots.push(TabSlot {
                    kind: TabKind::Gap,
                    columns: x..x + gap,
                    hit: x..x,
                });
                x += gap;
            }
            let next = (x + width(index)).min(limit);
            // Keep the separator's middle cell inert even when the caller requests extra hit padding.
            let inside = options
                .hit_padding
                .min(gap.saturating_sub(units_per_column) / 2);
            let before = if index > start {
                inside
            } else if left == 0 {
                options.hit_padding
            } else {
                0
            };
            let after = if index + 1 < end {
                inside
            } else if right == 0 {
                options.hit_padding
            } else {
                0
            };
            let begin = x.saturating_sub(before);
            let stop = next.saturating_add(after);
            slots.push(TabSlot {
                kind: TabKind::Tab(index),
                columns: x..next,
                hit: begin..stop,
            });
            x = next;
        }
        if right > 0 {
            if matches!(options.align, TabAlign::Fill) {
                x = limit;
            }
            let columns = x..x + right;
            slots.push(TabSlot {
                kind: TabKind::After {
                    count: count - end,
                    target: end,
                },
                hit: columns.clone(),
                columns,
            });
        }
        Self {
            visible: start..end,
            slots,
        }
    }
}
