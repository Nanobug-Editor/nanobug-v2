//! Transfer decisions must come from direct user interaction, including Enter.
use super::*;
use crate::grid::windows::palette::center::transfer::Stage;

impl Workspace {
    /// Confirm is normally the user's answer, not a new prompted operation.
    /// An imported shortcut for that answer must itself be reviewed first.
    pub(in crate::grid::workspace) fn confirms_import(id: &str, args: &serde_json::Value) -> bool {
        id == CONTROL.id && *args == action(Op::Confirm)
    }

    pub(super) fn manage_transfer(
        &mut self,
        op: Op,
        call: &Call,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        authorize_center_write(call)?;
        self.finish_text_input(w, cx);
        let result = self.process_transfer(op, w, cx);
        self.sync(w, cx);
        result
    }

    // Keep the actual failure in the command receipt. Only the UI caller displays
    // it, once, whether the action came from Enter, the mouse or a binding.
    pub(super) fn transfer_feedback(&self, id: &str, error: &Failure) -> Option<&'static str> {
        if ![CONTROL.id, super::super::RUN.id].contains(&id) {
            return None;
        }
        Some(match error.code.as_str() {
            "stale_keymap" => "key_center.changed",
            "export_failed" => "transfer.export_failed",
            "transfer.occupied" => "transfer.occupied",
            "transfer.finish" => "transfer.finish",
            "key_center.invalid_keys" => "key_center.invalid_keys",
            "keymap_write_failed" => "key_center.write_failed",
            "keymap_restore_failed" => "transfer.rollback_failed",
            "no_shortcut_backup" => "transfer.no_backup",
            "invalid_replacement" => "transfer.invalid_replacement",
            "invalid_transfer" | "keymap_read_failed" => "transfer.invalid",
            _ if error.status == nanobug::commands::Status::Failed
                && self.palette.as_ref().is_some_and(Palette::in_transfer) =>
            {
                "key_center.invalid"
            }
            _ => return None,
        })
    }

    fn process_transfer(
        &mut self,
        op: Op,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let generation = self.keymap_generation();
        if op == Op::ReviewImports {
            let review = self.review_imports()?;
            self.palette
                .as_mut()
                .ok_or_else(|| Failure::unavailable("palette_closed"))?
                .show_transfer(generation, Stage::Pending(review));
            return Ok(());
        }
        if op == Op::Restore {
            let restore = self.preview_restore()?;
            self.palette
                .as_mut()
                .ok_or_else(|| Failure::unavailable("palette_closed"))?
                .show_transfer(generation, Stage::Restore(restore));
            return Ok(());
        }
        if op == Op::Export {
            let mut selection = crate::grid::keymap::transfer::Selection::default();
            selection.append(Scope::Global, self.keymap_bindings(Scope::Global)?);
            if let Ok(local) = self.keymap_bindings(Scope::Project) {
                selection.project = Some(false);
                selection.append(Scope::Project, local);
            }
            let page = self
                .palette
                .as_mut()
                .ok_or_else(|| Failure::unavailable("palette_closed"))?;
            page.show_transfer(generation, Stage::Export(selection));
            return Ok(());
        }
        let page = self
            .palette
            .as_mut()
            .ok_or_else(|| Failure::unavailable("palette_closed"))?;
        match op {
            Op::Import => page.show_transfer(generation, Stage::Import),
            Op::Confirm => {
                let draft = page
                    .transfer_page()
                    .ok_or_else(|| Failure::unavailable("palette_closed"))?;
                let Stage::Check(fingerprint, item) = &draft.stage else {
                    return Err(Failure::denied("risk_unverified"));
                };
                if generation != draft.generation {
                    return Err(Failure::unavailable("stale_keymap"));
                }
                let (fingerprint, item) = (*fingerprint, item.clone());
                self.decide_import(fingerprint, item, None, w, cx)?;
                let next = self.review_imports()?;
                let generation = self.keymap_generation();
                if let Some(page) = self.palette.as_mut() {
                    page.back();
                    page.show_transfer(generation, Stage::Pending(next));
                }
            }
            Op::Edit | Op::More => {
                page.activate_transfer(op == Op::More)
                    .map_err(Failure::failed)?;
                if matches!(
                    page.transfer_page().map(|p| &p.stage),
                    Some(Stage::Preview(_))
                ) {
                    let mut page = self.palette.take().unwrap();
                    let result =
                        page.refresh_decisions(|preview| self.refresh_import_preview(preview));
                    self.palette = Some(page);
                    result?;
                }
            }
            Op::Save => {
                page.finish_field(false)
                    .map_err(|_| Failure::failed("invalid_binding"))?;
                let draft = page
                    .transfer_page()
                    .ok_or_else(|| Failure::unavailable("palette_closed"))?;
                if generation != draft.generation {
                    return Err(Failure::unavailable("stale_keymap"));
                }
                let path = std::path::PathBuf::from(&draft.path);
                let message = match draft.stage.clone() {
                    Stage::Repair(fingerprint, item) => {
                        let id = draft.path.clone();
                        self.decide_import(fingerprint, item, Some(&id), w, cx)?;
                        let next = self.review_imports()?;
                        let generation = self.keymap_generation();
                        if let Some(page) = self.palette.as_mut() {
                            page.back();
                            page.back();
                            page.show_transfer(generation, Stage::Pending(next));
                        }
                        return Ok(());
                    }
                    Stage::Export(selection) => {
                        self.export_shortcuts(&path, &selection)?;
                        "transfer.exported"
                    }
                    Stage::Restore(restore) => {
                        self.restore_shortcuts(restore, w, cx)?;
                        "transfer.restored"
                    }
                    Stage::Import => {
                        let preview = self.preview_shortcuts(&path)?;
                        self.palette
                            .as_mut()
                            .unwrap()
                            .show_transfer(generation, Stage::Preview(preview));
                        return Ok(());
                    }
                    Stage::Resolve(_) | Stage::Manual(_) | Stage::Pending(_) | Stage::Check(..) => {
                        return Err(Failure::unavailable("palette_closed"));
                    }
                    Stage::Preview(preview) => {
                        self.import_shortcuts(preview, w, cx)?;
                        "transfer.imported"
                    }
                };
                self.close_palette(w, cx);
                self.show_notice(MessageLevel::Info, i18n::text(message).into(), w, cx);
            }
            _ => return Err(Failure::unavailable("palette_closed")),
        }
        Ok(())
    }
}
