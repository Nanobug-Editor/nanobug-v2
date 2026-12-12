//! Merge version-bound server, saved-file and supplemental diagnostics.
use super::*;
#[derive(Default)]
pub(super) struct Reports {
    native: Option<Vec<Value>>,
    members: Vec<Value>,
    /// Cargo reads this disk text while native analysis reads the editor overlay.
    pub(super) disk: Option<Arc<str>>,
    pub(super) compiler: Vec<Value>,
    /// A previous Cargo invocation was still active when the baseline changed.
    pub(super) awaiting_check: bool,
    pub(super) extra: Option<Value>,
    /// A module or library cannot acquire an entry requirement until the project model changes.
    pub(super) cache: Value,
    pub(super) suppress: BTreeSet<String>,
}

impl Open {
    /// Publish native diagnostics immediately, including any known unresolved Rust members.
    pub(super) fn report_diagnostics(&mut self, items: Vec<Value>, event: &impl Fn(Event)) {
        if let Some(reports) = &mut self.reports {
            reports.native = Some(items);
            reports.publish(&self.snapshot, event);
        } else {
            event(Event::Diagnostics {
                snapshot: self.snapshot.clone(),
                items,
                profile_generation: self.profile_generation,
            });
        }
    }
}

impl Reports {
    /// Keep disk reports for undo, but reset every overlay-derived result on an edit.
    pub(super) fn next_revision(&mut self) -> Self {
        Self {
            disk: self.disk.clone(),
            compiler: std::mem::take(&mut self.compiler),
            cache: self.cache.clone(),
            suppress: self.suppress.clone(),
            awaiting_check: self.awaiting_check,
            ..Default::default()
        }
    }

    /// A save may be immediately followed by another edit before the worker wakes.
    pub(super) fn saved(&mut self, text: Option<String>) {
        if self.disk.as_deref() != text.as_deref() {
            self.compiler.clear();
            self.disk = text.map(Into::into);
        }
    }

    /// Rust-analyzer pushes Cargo results separately from its native diagnostic pull.
    pub(super) fn pushed(
        &mut self,
        items: Vec<Value>,
        sources: &BTreeSet<String>,
        pull: bool,
        versioned: bool,
        snapshot: &Arc<DocumentSnapshot>,
        event: &impl Fn(Event),
    ) {
        let (compiler, native) = items
            .into_iter()
            .partition(|item| saved_reports::matches_source(item, sources));
        if !self.awaiting_check {
            self.compiler = compiler
        }
        if !pull && versioned {
            self.native = Some(native);
        }
        self.publish(snapshot, event);
    }

    /// Recheck the merged report when a semantic refresh changes the unresolved members.
    pub(super) fn update_members(
        &mut self,
        members: Vec<Value>,
        snapshot: &Arc<DocumentSnapshot>,
        event: &impl Fn(Event),
    ) {
        if self.members != members {
            self.members = members;
            self.publish(snapshot, event);
        }
    }

    /// Prefer the server's explanation on overlapping errors and ignore inactive cfg regions.
    pub(super) fn publish(&self, snapshot: &Arc<DocumentSnapshot>, event: &impl Fn(Event)) {
        let native = self.native.as_deref().unwrap_or_default();
        let mut items = native.to_vec();
        if self.disk.as_deref() == Some(&snapshot.text) {
            items.extend(
                self.compiler
                    .iter()
                    .filter(|entry| {
                        !native.iter().any(|item| {
                            item["range"] == entry["range"] && item["code"] == entry["code"]
                        })
                    })
                    .map(|item| {
                        let mut item = item.clone();
                        if let Some(entry) = &self.extra
                            && !entry["code"].is_null()
                            && item["code"] == entry["code"]
                        {
                            item["range"] = entry["range"].clone();
                        }
                        item
                    }),
            );
        }
        if let Some(entry) = &self.extra
            && !items.iter().any(|item| item["code"] == entry["code"])
        {
            items.push(entry.clone());
        }
        if self.native.is_none() && items.is_empty() {
            return;
        }
        if !self.members.is_empty() {
            let ranges: Vec<_> = items
                .iter()
                .filter(|item| {
                    item["code"]
                        .as_str()
                        .is_some_and(|s| self.suppress.contains(s))
                        || item["severity"] == 1
                        || item["severity"].is_null()
                })
                .filter_map(diagnostic_range)
                .collect();
            items.extend(
                self.members
                    .iter()
                    .filter(|member| {
                        diagnostic_range(member).is_some_and(|(start, end)| {
                            !ranges.iter().any(|&(from, to)| from < end && start < to)
                        })
                    })
                    .take(512usize.saturating_sub(items.len()))
                    .cloned(),
            );
        }
        event(Event::Diagnostics {
            profile_generation: None,
            snapshot: snapshot.clone(),
            items,
        });
    }
}

/// UTF-16 positions compare lexicographically across lines without rescanning the overlay.
fn diagnostic_range(item: &Value) -> Option<([u64; 2], [u64; 2])> {
    let position = |value: &Value| Some([value["line"].as_u64()?, value["character"].as_u64()?]);
    let range = &item["range"];
    Some((position(&range["start"])?, position(&range["end"])?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn native_errors_and_inactive_code_take_precedence_in_both_reply_orders() {
        let snapshot = Arc::new(DocumentSnapshot {
            opening: 1,
            revision: 1,
            path: None,
            text: String::new(),
        });
        let item = |line, severity, code| {
            json!({
                "range":{"start":{"line":line,"character":0},"end":{"line":line,"character":2}},
                "severity":severity,"code":code
            })
        };
        let members = vec![
            item(0, 1, "member"),
            item(1, 1, "member"),
            item(2, 1, "member"),
        ];
        let native = vec![item(0, 1, "E0425"), item(1, 4, "inactive-code")];
        for semantic_first in [true, false] {
            let mut open = Open {
                snapshot: snapshot.clone(),
                language: "rust".into(),
                version: 1,
                profile_generation: None,
                save_generation: 0,
                diagnose_at: None,
                semantic_at: None,
                reports: Some(Reports {
                    suppress: BTreeSet::from(["inactive-code".into()]),
                    ..Default::default()
                }),
            };
            let reports = RefCell::new(Vec::new());
            let publish = |event| {
                if let Event::Diagnostics { items, .. } = event {
                    reports.borrow_mut().push(items);
                }
            };
            if semantic_first {
                open.reports
                    .as_mut()
                    .unwrap()
                    .update_members(members.clone(), &snapshot, &publish);
                assert!(reports.borrow().is_empty());
            }
            open.report_diagnostics(native.clone(), &publish);
            if !semantic_first {
                assert_eq!(reports.borrow().last(), Some(&native));
                open.reports
                    .as_mut()
                    .unwrap()
                    .update_members(members.clone(), &snapshot, &publish);
            }
            assert_eq!(
                reports.borrow().last().unwrap(),
                &[native[0].clone(), native[1].clone(), members[2].clone()]
            );
        }
    }
}
