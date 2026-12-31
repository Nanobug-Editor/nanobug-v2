//! Read-only labels for a live human response, without dispatch or hit targets.
use super::Workspace;
use crate::grid::keymap::key_label;
use nanobug::{
    i18n,
    shortcuts::bindings::{Binding, Resolver},
};
use std::time::Instant;

pub(in crate::grid::workspace) struct PassiveHint {
    pub(super) deadline: Instant,
    pub(super) title: String,
    pub(super) rows: Vec<(String, String)>,
}

impl Workspace {
    pub(in crate::grid::workspace) fn passive_hint<'a>(
        &'a self,
        resolver: &Resolver,
        extra: impl IntoIterator<Item = (String, String)>,
        title: impl Fn(&Binding) -> Option<&'a str>,
    ) -> Option<PassiveHint> {
        let prefix = resolver.prefix()?;
        let deadline = resolver.deadline()?;
        if Instant::now() >= deadline || self.has_active_composition() {
            return None;
        }
        let delay = i18n::format(
            "shortcut_feedback.timeout",
            &[("ms", &resolver.delay()?.as_millis())],
        );
        let mut rows = Vec::new();
        let stop_keys = self.stop_keys();
        for (sequence, binding) in resolver.candidates() {
            if !stop_keys.reachable(&sequence.strokes()[prefix.strokes().len()..]) {
                continue;
            }
            let Some(name) = title(binding) else {
                continue;
            };
            let label = if sequence == prefix {
                delay.clone()
            } else {
                key_label(sequence)
                    .split_whitespace()
                    .skip(prefix.strokes().len())
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            rows.push((label, name.to_owned()));
        }
        rows.extend(extra);
        (!rows.is_empty()).then(|| PassiveHint {
            deadline,
            title: format!("{}   {delay}", key_label(prefix)),
            rows,
        })
    }
}
