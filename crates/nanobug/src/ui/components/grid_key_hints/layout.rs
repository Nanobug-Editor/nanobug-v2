use crate::ui::text::{TextSpacing, UNITS_PER_COLUMN};

/// One complete caption and its right edge in the same units used for painting.
struct Caption {
    /// Localized action and its displayed binding, without the leading separator.
    label: String,
    /// Distance from the start of the row, including all preceding separators.
    end: usize,
}

/// A single footer row in display order. Earlier items have priority.
pub(crate) struct GridKeyHints {
    /// Only complete items within the original budget are retained.
    captions: Vec<Caption>,
    /// Row width in fixed-point spacing units.
    limit: usize,
    /// Missing bindings are omitted unless the caller supplies a localized placeholder.
    unbound: Option<&'static str>,
}

impl GridKeyHints {
    /// Shared separator for measuring and drawing adjacent captions.
    pub(crate) const SEPARATOR: &'static str = " | ";

    /// Start an empty row within the available `columns`.
    pub(crate) fn new(columns: usize) -> Self {
        Self {
            captions: Vec::new(),
            limit: columns.saturating_mul(UNITS_PER_COLUMN),
            unbound: None,
        }
    }

    /// Show `placeholder` for unassigned keys, including the missing half of a pair.
    pub(crate) fn with_unbound(mut self, placeholder: &'static str) -> Self {
        self.unbound = Some(placeholder.trim()).filter(|s| !s.is_empty());
        self
    }

    /// Whole columns reserved by the row, rounding only the final edge.
    pub(crate) fn width(&self) -> usize {
        self.captions
            .last()
            .map_or(0, |item| item.end.div_ceil(UNITS_PER_COLUMN))
    }

    /// Number of complete captions that fit the original budget.
    pub(crate) fn len(&self) -> usize {
        self.captions.len()
    }

    /// Complete captions still visible if the frame has only `columns` left.
    pub(crate) fn visible(&self, columns: usize) -> impl Iterator<Item = &str> {
        let limit = columns.saturating_mul(UNITS_PER_COLUMN);
        self.captions
            .iter()
            .take_while(move |item| item.end <= limit)
            .map(|item| item.label.as_str())
    }

    /// Try one `action` and `key` measured with `spacing`. Failure leaves the row unchanged.
    pub(crate) fn push(&mut self, action: &str, key: &str, spacing: &TextSpacing) -> bool {
        self.push_keys(action, [Some(key)], spacing)
    }

    /// Append `action` with its ordered `keys` separated by slashes, measured using `spacing`.
    /// Keep multi-stroke bindings intact. An entirely unbound group shows at most one placeholder.
    pub(crate) fn push_keys<K: AsRef<str>>(
        &mut self,
        action: &str,
        keys: impl IntoIterator<Item = Option<K>>,
        spacing: &TextSpacing,
    ) -> bool {
        let action = action.trim();
        if action.is_empty() {
            return false;
        }
        let mut label = format!("{action}: ");
        let prefix = label.len();
        let mut bound = false;
        for key in keys {
            let key = key
                .as_ref()
                .map(|key| key.as_ref().trim())
                .filter(|key| !key.is_empty());
            bound |= key.is_some();
            if let Some(key) = key.or(self.unbound) {
                if label.len() > prefix {
                    label.push('/');
                }
                label.push_str(key);
            }
        }
        if label.len() == prefix {
            return false;
        }
        if !bound && let Some(unbound) = self.unbound {
            label.truncate(prefix + unbound.len());
        }
        if label.contains(['\r', '\n']) {
            return false;
        }
        let measure = |text: &str| spacing.cells(text).last().map_or(0, |cell| cell.end);
        let start = self
            .captions
            .last()
            .map_or(0, |item| item.end + measure(Self::SEPARATOR));
        let end = start + measure(&label);
        if end > self.limit {
            return false;
        }
        self.captions.push(Caption { label, end });
        true
    }

    /// Fit a prefix of assigned `items` within `columns` using the frame's `spacing`.
    /// For independent priorities, call `push` again after a longer item fails to fit.
    pub(crate) fn fit<'a>(
        columns: usize,
        items: impl IntoIterator<Item = (&'a str, &'a str)>,
        spacing: &TextSpacing,
    ) -> Self {
        let mut row = Self::new(columns);
        for (action, key) in items {
            if action.trim().is_empty() || key.trim().is_empty() {
                continue;
            }
            if !row.push(action, key, spacing) {
                break;
            }
        }
        row
    }
}
