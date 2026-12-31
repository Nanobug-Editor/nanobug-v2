//! Warnings are advisory. The resolver and the typed store decide validity.
use super::*;
use nanobug::shortcuts::bindings::Sequence;

fn overlaps<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
    a.is_none() || b.is_none() || a == b
}

impl Workspace {
    /// Leave the original failure in the receipt. The UI alone formats its notice.
    pub(in crate::grid::workspace) fn center_feedback(
        &self,
        id: &str,
        error: &Failure,
    ) -> Option<String> {
        if !self.is_keymap_center()
            || ![CONTROL.id, super::super::RUN.id, super::super::MOVE.id].contains(&id)
            || !matches!(error.status, Status::Failed | Status::Unavailable)
        {
            return None;
        }
        if self.palette.as_ref().is_some_and(Palette::in_sequences) {
            let reason = match error.code.as_str() {
                "stale_keymap" => i18n::text("composites.changed"),
                "keymap_write_failed" => i18n::text("composites.write_failed"),
                "duplicate_id" => i18n::text("composites.duplicate"),
                _ => i18n::text("composites.invalid"),
            };
            let owner = self
                .palette
                .as_ref()
                .and_then(Palette::sequence_draft)
                .map(|d| d.owner.as_str());
            let location = error.field.as_deref().or(owner).unwrap_or_default();
            return Some(format!("{reason}  {location} · {}", error.code));
        }
        // A restore can fail before its preview has opened. Only the binding
        // editor and its replacement review have a specific draft path.
        if self
            .palette
            .as_ref()
            .is_some_and(|p| p.draft().is_none() && p.review().is_none())
            && let Some(label) = self.transfer_feedback(id, error)
        {
            return Some(i18n::text(label).into());
        }
        Some(match error.code.as_str() {
            "keymap_write_failed" | "stale_keymap" => {
                let source = self
                    .palette
                    .as_ref()
                    .and_then(Palette::center_scope)
                    .and_then(|scope| self.keymap_source(scope))
                    .unwrap_or_default();
                let label = if error.code == "stale_keymap" {
                    "key_center.changed"
                } else {
                    "key_center.write_failed"
                };
                format!("{source} · {}", i18n::text(label))
            }
            code if code.starts_with("key_center.") => i18n::lookup(code)?.into(),
            _ => i18n::text("key_center.invalid").into(),
        })
    }

    fn key_risk(&self, entry: &Entry) -> Option<String> {
        let keys = entry.keys.parse::<Sequence>().ok()?;
        let label = key_label(&keys);
        if crate::grid::workspace::input_fields::conflicts_with_prompt_interrupt(
            entry.modal.as_deref(),
            &keys,
        ) {
            return Some(i18n::format(
                "key_center.prompt_interrupt",
                &[("key", &label)],
            ));
        }
        let reserved = keys.strokes().iter().any(|stroke| {
            let name = stroke.as_str();
            name.starts_with("Meta+")
                || matches!(
                    name,
                    "Ctrl+Alt+Delete"
                        | "Ctrl+Shift+Escape"
                        | "Ctrl+Escape"
                        | "Alt+Tab"
                        | "Alt+Shift+Tab"
                        | "Alt+Escape"
                        | "Alt+F4"
                        | "Alt+Space"
                )
        });
        if reserved {
            return Some(i18n::format("key_center.reserved", &[("key", &label)]));
        }
        let other = self.keymap.resolver.map().bindings().find(|binding| {
            binding.enabled
                && binding.modal == entry.modal
                && overlaps(&binding.mode, &entry.mode)
                && overlaps(&binding.focus, &entry.focus)
                && overlaps(&binding.text, &entry.text)
                && overlaps(&binding.profile, &entry.profile)
                && binding.command != entry.command
                && binding.keys == keys
        });
        let vim = |id: Option<&str>| id.is_some_and(|id| id.starts_with("vim."));
        if matches!(
            keys.strokes().first()?.as_str(),
            "Ctrl+s" | "Ctrl+w" | "Space" | "<Leader>" | "Escape"
        ) || vim(entry.command.as_deref())
            || vim(other.and_then(|b| b.command.as_deref()))
        {
            return Some(i18n::format("key_center.essential", &[("key", &label)]));
        }
        let id = other?
            .command
            .as_deref()
            .unwrap_or_else(|| i18n::text("diagnosis.unbound"));
        Some(i18n::format(
            "key_center.overlap",
            &[("key", &label), ("command", &id)],
        ))
    }

    pub(super) fn warn_center_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.palette.as_ref() else {
            return;
        };
        let warning = if let Some(draft) = page.draft() {
            self.key_risk(&draft.entry).or_else(|| {
                if !draft.adding && draft.entry.keys != draft.source.entry.keys {
                    self.key_risk(&draft.source.entry)
                } else {
                    None
                }
            })
        } else {
            page.assignment()
                .and_then(|(source, _)| self.key_risk(&source.entry))
        };
        if let Some(message) = warning {
            self.show_notice(MessageLevel::Warning, message, window, cx);
        }
    }
}
