//! Smooth viewport movement that settles on whole character rows or columns.
/// Analytically integrated second-order spring; retargeting preserves both position and velocity.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Spring {
    /// Current scalar position, in the caller's coordinate units.
    pub value: f64,
    /// Current velocity, in coordinate units per second.
    pub velocity: f64,
}
impl Spring {
    /// Integrate `seconds` toward `target`; `duration` is the approximate settling time and `damping` the damping ratio.
    pub fn advance(&mut self, target: f64, seconds: f64, duration: f64, damping: f64) {
        if seconds <= 0. {
            return;
        }
        let omega = 6.64 / duration.max(0.012);
        let offset = self.value - target;
        if damping >= 1. {
            let b = self.velocity + omega * offset;
            let decay = (-omega * seconds).exp();
            self.value = target + (offset + b * seconds) * decay;
            self.velocity = (self.velocity - omega * b * seconds) * decay;
        } else {
            let rate = damping * omega;
            let frequency = omega * (1. - damping * damping).sqrt();
            let (sin, cos) = (frequency * seconds).sin_cos();
            let decay = (-rate * seconds).exp();
            self.value =
                target + decay * (offset * cos + (self.velocity + rate * offset) / frequency * sin);
            self.velocity = decay
                * (self.velocity * cos
                    - (rate * self.velocity + omega * omega * offset) / frequency * sin);
        }
    }
    /// Snap exactly to `target` and clear residual velocity.
    pub fn snap(&mut self, target: f64) {
        self.value = target;
        self.velocity = 0.;
    }
}

use std::ops::Range;

mod viewport;
pub use viewport::{ScrollMode, ScrollViewport};

/// Complete rows kept between the caret and a scrollable edge.
const ROW_CARET_MARGIN: usize = 3;
/// Complete display columns kept between the caret and a scrollable edge.
const COLUMN_CARET_MARGIN: usize = 7;
/// Approximate time in seconds for an isolated step to cover 99% of its distance.
const SCROLL_RESPONSE: f64 = 0.24;
/// Cells animated next to the destination after a jump beyond one viewport.
const FAR_SCROLL_TAIL: f64 = 2.;

/// How the next viewport update treats its logical caret.
#[derive(Clone, Copy)]
pub enum ScrollInput {
    /// Continue the current scroll without choosing a new destination.
    Advance,
    /// Reveal a caret moved by editing or navigation.
    Reveal,
    /// Place the viewport at an explicit first cell, retaining the caret.
    Position(usize),
    /// Place a viewport explicitly, allowing blank cells beyond its content.
    PositionWithTail(usize),
    /// Scroll to a linked viewport's destination, carrying the caret as the view moves.
    Follow(usize),
    /// Scroll by a signed number of cells. Row scrolling can carry the caret along.
    Wheel(isize),
}

/// Smooth movement along one viewport axis, with a whole-cell logical target.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct GridScroll {
    /// Axis policy shared by every viewport; direct motion requests obey `None` too.
    mode: ScrollMode,
    /// Continuous offset and velocity in cells.
    spring: Spring,
    /// Integer destination.
    target: usize,
    /// Largest permitted first cell after accounting for viewport size.
    maximum: usize,
    /// Last integrated monotonic timestamp, in seconds.
    last_time: f64,
    /// Last tracked caret row or column, retained while a prompt owns the cursor.
    caret_cell: Option<usize>,
    /// Whether the wheel controls this axis instead of caret navigation.
    wheeling: bool,
    /// Explicit placement can leave empty space after the last row or column.
    tail: bool,
}

impl GridScroll {
    /// Return the configured capability, independent of current content size.
    pub fn mode(&self) -> ScrollMode {
        self.mode
    }

    /// Whether wheel motion still owns this axis, including its deceleration frames.
    pub fn wheel_active(&self) -> bool {
        self.wheeling
    }

    /// Whether this axis accepts scrolling at its last measured content boundary.
    pub fn accepts_scroll(&self) -> bool {
        match self.mode {
            ScrollMode::None => false,
            ScrollMode::Auto => self.maximum > 0,
            ScrollMode::Scroll => true,
        }
    }

    /// Adopt `mode`; disabling an axis clears its animation and wheel ownership at `now`.
    fn set_mode(&mut self, mode: ScrollMode, now: f64) {
        self.mode = mode;
        if mode == ScrollMode::None {
            self.snap(0, now);
            self.maximum = 0;
        }
    }

    /// Update a viewport of `height` rows over `rows` content rows at monotonic `now`.
    /// `input` chooses the scroll intent and `caret` names the row to keep visible, if present.
    /// Return the new caret row and the animated offset in rows, excluding any jump needed to reveal it.
    pub fn track_rows(
        &mut self,
        input: ScrollInput,
        caret: Option<usize>,
        height: usize,
        rows: usize,
        now: f64,
    ) -> (Option<usize>, f32) {
        self.track_rows_with_margin(input, caret, height, rows, now, ROW_CARET_MARGIN)
    }

    /// Track the viewport using `margin` visible rows on either side of a moving caret.
    pub fn track_rows_with_margin(
        &mut self,
        input: ScrollInput,
        caret: Option<usize>,
        height: usize,
        rows: usize,
        now: f64,
        margin: usize,
    ) -> (Option<usize>, f32) {
        if self.mode == ScrollMode::None || height == 0 {
            self.snap(0, now);
            self.maximum = 0;
            return (caret, 0.);
        }
        let height = height.max(1);
        let full_top = rows.saturating_sub(height);
        let maximum = match input {
            ScrollInput::PositionWithTail(top) => full_top.max(top.min(rows.saturating_sub(1))),
            ScrollInput::Position(_) | ScrollInput::Follow(_) => full_top,
            _ if self.tail => full_top.max(self.target.min(rows.saturating_sub(1))),
            _ => full_top,
        };
        let caret = caret.filter(|_| rows > 0).map(|row| row.min(rows - 1));
        let before = self.spring.value;
        let previous_target = self.target;
        let target = match input {
            ScrollInput::Advance => self.target.min(maximum),
            ScrollInput::Position(top) | ScrollInput::PositionWithTail(top) => {
                self.wheeling = false;
                top
            }
            ScrollInput::Follow(top) => self.follow_target(top, maximum),
            ScrollInput::Reveal => {
                let top = if std::mem::take(&mut self.wheeling) && caret.is_some() {
                    self.first_cell()
                } else {
                    self.target
                }
                .min(maximum);
                caret.map_or(top, |row| {
                    self.reveal_row(top, row, height, maximum, margin)
                })
            }
            ScrollInput::Wheel(delta) => {
                let target = self.wheel_target(delta, maximum, now);
                self.wheeling |= target != self.target;
                target
            }
        };
        let limits = caret
            .filter(|_| !self.wheeling)
            .map(|row| (row.saturating_sub(height - 1), row.min(maximum)));
        let target = limits.map_or(target, |(first, last)| target.clamp(first, last));
        self.request(target, maximum, now);
        self.tail = self.target > full_top;

        if height == 1 && self.wheeling {
            self.spring.snap(self.target as f64);
        }
        let delta = (self.spring.value - before) as f32;
        self.keep_caret_visible(limits);
        self.limit_far_scroll(previous_target, height);
        let caret = if self.wheeling {
            caret.map(|row| {
                let (first, last) = self.complete_rows(height, rows);
                let (above, below) = self.wheel_row_insets_with_margin(height, rows, margin);
                row.clamp(first + above, last - below)
            })
        } else {
            caret
        };
        self.caret_cell = caret.or(self.caret_cell);
        self.wheeling &= self.is_active();
        (caret, delta)
    }

    /// Apply horizontal `input` to a `width`-column viewport at monotonic `now`.
    /// `caret` is the display-cell span to reveal. `columns` bounds new scroll requests
    /// when supplied. Return the animated displacement, excluding jumps to reveal the caret.
    pub fn track_columns(
        &mut self,
        input: ScrollInput,
        caret: Option<Range<usize>>,
        width: usize,
        columns: Option<usize>,
        now: f64,
    ) -> f32 {
        if self.mode == ScrollMode::None || width == 0 {
            self.snap(0, now);
            self.maximum = 0;
            return 0.;
        }
        let width = width.max(1);
        let full_maximum = columns.map_or(self.maximum, |columns| columns.saturating_sub(width));
        let maximum = match input {
            ScrollInput::PositionWithTail(first) => full_maximum.max(first),
            ScrollInput::Position(_) | ScrollInput::Follow(_) => full_maximum,
            _ if self.tail => full_maximum.max(self.target),
            _ => full_maximum,
        };
        let before = self.spring.value;
        let previous_target = self.target;
        let target = match input {
            ScrollInput::Advance => self.target.min(maximum),
            ScrollInput::Position(first) | ScrollInput::PositionWithTail(first) => {
                self.wheeling = false;
                first.min(maximum)
            }
            ScrollInput::Follow(first) => self.follow_target(first, maximum),
            ScrollInput::Reveal => {
                if let Some(caret) = &caret {
                    let first = if std::mem::take(&mut self.wheeling) {
                        self.first_cell()
                    } else {
                        self.target
                    };
                    self.reveal_column(first, caret, width, maximum)
                } else {
                    self.target
                }
            }
            ScrollInput::Wheel(delta) => {
                let target = self.wheel_target(delta, maximum, now);
                self.wheeling |= target != self.target;
                target
            }
        };
        // A resize or shorter line can remove overflow while Reveal still owns the axis.
        let target = target.min(maximum);
        let limits = caret.as_ref().filter(|_| !self.wheeling).map(|caret| {
            let end = caret.end.min(caret.start + width);
            (end.saturating_sub(width), caret.start)
        });
        let target = limits.map_or(target, |(first, last)| target.clamp(first, last));
        self.request(target, maximum.max(target), now);
        self.tail = match input {
            ScrollInput::Position(_) | ScrollInput::Follow(_) => false,
            ScrollInput::Reveal | ScrollInput::PositionWithTail(_) if columns.is_some() => {
                self.target > full_maximum
            }
            _ => self.tail,
        };
        let delta = (self.spring.value - before) as f32;
        self.keep_caret_visible(limits);
        self.limit_far_scroll(previous_target, width);
        self.caret_cell = caret.map(|caret| caret.start).or(self.caret_cell);
        delta
    }

    /// Start from `first` and keep `caret` on the eighth visible column from a scrollable edge.
    /// Reduce the margin for a narrow viewport and cap rightward scrolling at `maximum`.
    fn reveal_column(
        &self,
        first: usize,
        caret: &Range<usize>,
        width: usize,
        maximum: usize,
    ) -> usize {
        let cells = (caret.end - caret.start).min(width);
        let end = caret.start + cells;
        let inset = COLUMN_CARET_MARGIN.min((width - cells) / 2);
        if self
            .caret_cell
            .is_some_and(|previous| caret.start < previous)
            && caret.start < first + inset
        {
            caret.start.saturating_sub(inset)
        } else if self
            .caret_cell
            .is_some_and(|previous| caret.start > previous)
            && first < maximum
            && end > first + width - inset
        {
            end.saturating_sub(width - inset).min(maximum)
        } else {
            first
        }
    }

    /// Snap the spring if its position would put the caret outside the viewport's `limits`.
    fn keep_caret_visible(&mut self, limits: Option<(usize, usize)>) {
        if let Some((first, last)) = limits {
            let bounded = self.spring.value.clamp(first as f64, last as f64);
            if bounded != self.spring.value {
                self.spring.snap(bounded);
            }
        }
    }

    /// Rebase a new jump larger than `viewport` from `previous_target` to a short visible tail.
    /// The caller measures the animated displacement first so cursor effects exclude the jump.
    fn limit_far_scroll(&mut self, previous_target: usize, viewport: usize) {
        let target = self.target as f64;
        let remaining = self.spring.value - target;
        if self.target.abs_diff(previous_target) > viewport && remaining.abs() > viewport as f64 {
            self.spring
                .snap(target + remaining.signum() * FAR_SCROLL_TAIL.min(viewport as f64));
        }
    }

    /// Start from `top` and scroll when `row` moves past the fourth row from a scrollable edge.
    /// `height` is the viewport's row count and `maximum` is the final legal top row.
    fn reveal_row(
        &self,
        top: usize,
        row: usize,
        height: usize,
        maximum: usize,
        margin: usize,
    ) -> usize {
        let inset = margin.min((height - 1) / 2);
        let bottom = top + height - 1;
        if self.caret_cell.is_some_and(|previous| row < previous)
            && top > margin
            && row < top + inset
        {
            row.saturating_sub(inset)
        } else if self.caret_cell.is_some_and(|previous| row > previous)
            && maximum - top > margin
            && row > bottom - inset
        {
            row.saturating_sub(height - 1 - inset).min(maximum)
        } else {
            top
        }
    }

    /// First and last whole content rows in a viewport of `height` over `rows` total rows.
    fn complete_rows(&self, height: usize, rows: usize) -> (usize, usize) {
        let first = self.spring.value.ceil() as usize;
        let last = (self.first_cell() + height).min(rows).saturating_sub(1);
        (first, last)
    }

    /// Top and bottom caret padding while the wheel scrolls a viewport of `height` over `rows` rows.
    pub fn wheel_row_insets(&self, height: usize, rows: usize) -> (usize, usize) {
        self.wheel_row_insets_with_margin(height, rows, ROW_CARET_MARGIN)
    }

    /// Top and bottom padding based on the `margin` configured for this editor.
    pub fn wheel_row_insets_with_margin(
        &self,
        height: usize,
        rows: usize,
        margin: usize,
    ) -> (usize, usize) {
        if !self.wheeling {
            return (0, 0);
        }
        let (first, last) = self.complete_rows(height, rows);
        let margin = margin.min(last.saturating_sub(first) / 2);
        (
            if first > 0 { margin } else { 0 },
            if last + 1 < rows { margin } else { 0 },
        )
    }

    /// A linked view has already resolved direction changes into an absolute destination.
    fn follow_target(&mut self, first: usize, maximum: usize) -> usize {
        let target = first.min(maximum);
        self.wheeling |= target != self.target;
        target
    }

    /// Cancel unfinished motion opposite to signed wheel `delta` at `now`, then bound its target.
    /// Reversals start at the last displayed position; same-direction ticks still accumulate.
    fn wheel_target(&mut self, delta: isize, maximum: usize, now: f64) -> usize {
        let direction = delta.signum() as f64;
        if (self.target as f64 - self.spring.value) * direction < 0.
            || self.spring.velocity * direction < 0.
        {
            self.target = self.spring.value.round().max(0.) as usize;
            self.spring.velocity = 0.;
            // Do not integrate an obsolete direction before accepting the reversing event.
            self.last_time = self.last_time.max(now);
        }
        self.target.saturating_add_signed(delta).min(maximum)
    }

    /// Integrate the old destination, then request integer `target` within `maximum` at `now`.
    pub fn request(&mut self, target: usize, maximum: usize, now: f64) {
        let maximum = if self.mode == ScrollMode::None {
            0
        } else {
            maximum
        };
        self.advance(now);
        self.maximum = maximum;
        self.target = target.min(maximum);
        self.spring.value = self.spring.value.clamp(0., maximum as f64);
        if maximum == 0 {
            self.spring.snap(0.);
        }
    }
    /// Advance to monotonic `now`, snapping exactly to a whole cell once the spring settles.
    pub fn advance(&mut self, now: f64) -> bool {
        let elapsed = (now - self.last_time).max(0.);
        self.last_time = self.last_time.max(now);
        self.spring
            .advance(self.target as f64, elapsed, SCROLL_RESPONSE, 1.);
        let bounded = self.spring.value.clamp(0., self.maximum as f64);
        if bounded != self.spring.value {
            self.spring.snap(bounded);
        }
        if (self.spring.value - self.target as f64).abs() < 0.01 && self.spring.velocity.abs() < 0.5
        {
            self.spring.snap(self.target as f64);
        }
        self.is_active()
    }
    /// Visual position in fractional cells, used only for drawing and pointer hit testing.
    pub fn position(&self) -> f32 {
        self.spring.value as f32
    }
    /// Current signed viewport speed in cells per second.
    pub fn velocity(&self) -> f32 {
        self.spring.velocity as f32
    }
    /// Whether the viewport is decelerating into its final half cell.
    pub fn settling(&self) -> bool {
        (self.spring.value - self.target as f64).abs() < 0.5 && self.spring.velocity.abs() < 12.
    }
    /// First cell required by the retained viewport body.
    pub fn first_cell(&self) -> usize {
        self.spring.value.floor().max(0.) as usize
    }
    /// Fractional cell displacement, exactly zero when scrolling has stopped.
    pub fn fraction(&self) -> f32 {
        (self.spring.value - self.spring.value.floor()) as f32
    }
    /// Clamped logical destination.
    pub fn target(&self) -> usize {
        self.target
    }
    /// Shift the content coordinate system by `cells`, preserving velocity and wheel ownership.
    /// Call after keeping a stable row anchor across inserted or removed rows.
    pub fn rebase(&mut self, cells: isize) {
        if self.mode == ScrollMode::None || cells == 0 {
            return;
        }
        self.target = self.target.saturating_add_signed(cells);
        self.maximum = self.maximum.saturating_add_signed(cells).max(self.target);
        self.spring.value = (self.spring.value + cells as f64).max(0.);
        self.caret_cell = self
            .caret_cell
            .map(|cell| cell.saturating_add_signed(cells));
    }

    /// Adopt `source` motion in the same display coordinates, retaining local caret and axis policy.
    /// Linked comparisons share position, velocity and destination instead of replaying wheel input.
    pub fn synchronize(&mut self, source: &Self) {
        if self.mode == ScrollMode::None {
            self.snap(0, source.last_time);
            return;
        }
        self.spring = source.spring;
        self.target = source.target;
        self.maximum = source.maximum;
        self.last_time = source.last_time;
        self.wheeling = source.wheeling;
        self.tail = source.tail;
    }

    /// Follow an already animated `position` from another viewport within `maximum`.
    /// Use fractional cells while it moves, then settle on the nearest whole cell at `now`.
    pub fn follow(&mut self, position: f32, maximum: usize, moving: bool, now: f64) {
        let maximum = if self.mode == ScrollMode::None {
            0
        } else {
            maximum
        };
        let position = f64::from(position).clamp(0., maximum as f64);
        self.maximum = maximum;
        self.target = position.round() as usize;
        self.spring
            .snap(if moving { position } else { self.target as f64 });
        self.last_time = now;
        self.wheeling = false;
        self.tail = false;
    }
    /// Whether another viewport animation frame is necessary.
    pub fn is_active(&self) -> bool {
        self.spring.value != self.target as f64 || self.spring.velocity != 0.
    }
    /// Restore an inactive buffer directly to its integer `cell` at `now`.
    pub fn snap(&mut self, cell: usize, now: f64) {
        let cell = if self.mode == ScrollMode::None {
            0
        } else {
            cell
        };
        self.target = cell;
        self.maximum = self.maximum.max(cell);
        self.spring.snap(cell as f64);
        self.last_time = now;
        self.wheeling = false;
        self.tail = false;
    }
}
