//! The last successful import is reversible. Local before-images are never interchange data.
//! File roles map back to the active profile; no path from a manifest is ever opened.
use super::*;
use crate::grid::keymap::transfer::Restore;
use batch::{FileEdit, read_text};
use sequences::profile::Profile;

const DIRECTORY: &str = "backups/shortcut-import";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    before: Option<String>,
    after: String,
    target: String,
}

fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value))
}
fn stale() -> Failure {
    Failure::unavailable("stale_keymap")
}
fn missing() -> Failure {
    Failure::unavailable("no_shortcut_backup")
}

impl Workspace {
    fn transfer_root(&self) -> CommandResult<&Path> {
        self.keymap.config.data.as_deref().ok_or_else(stale)
    }

    fn transfer_paths(&self) -> Vec<(&'static str, Location, bool, String)> {
        let mut paths = vec![];
        for (scope, cmd, keys) in [
            (Location::Global, "global-commands", "global-bindings"),
            (Location::Project, "project-commands", "project-bindings"),
        ] {
            if let (Some(a), Some(b)) = (self.sequence_source(scope), self.keymap_source(scope)) {
                paths.push((cmd, scope, true, a));
                paths.push((keys, scope, false, b));
            }
        }
        paths
    }

    pub(super) fn backup_shortcuts(&self, edits: &mut Vec<FileEdit>) -> CommandResult<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let root = self.transfer_root()?;
        let folder = root.join(DIRECTORY);
        let mut records = BTreeMap::new();
        let paths = self.transfer_paths();
        let mut backup = vec![];
        for edit in edits.iter() {
            let &(slot, _, _, ref relative) = paths
                .iter()
                .find(|(_, _, _, path)| edit.path == root.join(path))
                .ok_or_else(stale)?;
            let path = folder.join(format!("{slot}.toml"));
            let before = edit.original.as_deref().map(digest);
            let after = digest(edit.next.as_deref().ok_or_else(stale)?);
            records.insert(
                slot,
                Record {
                    before,
                    after,
                    target: digest(relative),
                },
            );
            backup.push(FileEdit {
                original: read_text(&path)?,
                path,
                next: edit.original.clone(),
            });
        }
        let path = folder.join("last.toml");
        let next = toml::to_string(&records).map_err(|_| Failure::failed("keymap_write_failed"))?;
        backup.push(FileEdit {
            original: read_text(&path)?,
            path,
            next: Some(next),
        });
        edits.extend(backup);
        Ok(())
    }

    fn reverse_import(&self, profile: &mut Profile) -> CommandResult<(Restore, Vec<FileEdit>)> {
        let root = self.transfer_root()?;
        let folder = root.join(DIRECTORY);
        let path = folder.join("last.toml");
        let raw = read_text(&path)?.ok_or_else(missing)?;
        let mut records: BTreeMap<String, Record> = toml::from_str(&raw).map_err(|_| missing())?;
        let mut hash = Sha256::new();
        hash.update(profile.fingerprint());
        hash.update(raw.as_bytes());
        let mut edits = vec![FileEdit {
            path,
            original: Some(raw),
            next: None,
        }];
        let mut paths = vec![];
        for (slot, scope, command, relative) in self.transfer_paths() {
            let Some(record) = records.remove(slot) else {
                continue;
            };
            let path = root.join(&relative);
            let original = read_text(&path)?.ok_or_else(stale)?;
            if digest(&relative) != record.target || digest(&original) != record.after {
                return Err(stale());
            }
            let copy = folder.join(format!("{slot}.toml"));
            let before = read_text(&copy)?;
            if record.before != before.as_deref().map(digest) {
                return Err(stale());
            }
            let (catalog, bindings) = profile.layer_mut(scope)?;
            if command {
                *catalog =
                    toml::from_str(before.as_deref().unwrap_or_default()).map_err(|_| missing())?;
            } else {
                *bindings = toml::from_str::<Document>(before.as_deref().unwrap_or_default())
                    .map_err(|_| missing())?
                    .bindings;
            }
            paths.push((relative, before.is_some()));
            edits.push(FileEdit {
                path,
                original: Some(original),
                next: before.clone(),
            });
            if before.is_some() {
                edits.push(FileEdit {
                    path: copy,
                    original: before,
                    next: None,
                })
            }
        }
        if !records.is_empty() || paths.is_empty() {
            return Err(stale());
        }
        profile.validate()?;
        Ok((
            Restore {
                paths,
                stamp: hash.finalize().into(),
            },
            edits,
        ))
    }

    pub(in crate::grid::workspace) fn preview_restore(&self) -> CommandResult<Restore> {
        let mut profile = self.command_profile(true)?;
        self.reverse_import(&mut profile)
            .map(|(preview, _)| preview)
    }

    pub(in crate::grid::workspace) fn restore_shortcuts(
        &mut self,
        preview: Restore,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(true)?;
        let (current, edits) = self.reverse_import(&mut profile)?;
        if current != preview {
            return Err(stale());
        }
        profile.commit_prepared(self, w, cx, &edits)
    }
}

// Updating the local import decision must not itself make an otherwise intact backup stale.
impl Workspace {
    pub(super) fn track_review_in_backup(&self, edits: &mut Vec<FileEdit>) -> CommandResult<()> {
        let root = self.transfer_root()?;
        let path = root.join(DIRECTORY).join("last.toml");
        let Some(raw) = read_text(&path)? else {
            return Ok(());
        };
        let mut records: BTreeMap<String, Record> = toml::from_str(&raw).map_err(|_| missing())?;
        let mut changed = false;
        for (slot, _, _, relative) in self.transfer_paths() {
            if let Some(record) = records.get_mut(slot)
                && digest(&relative) == record.target
                && let Some(edit) = edits.iter().find(|e| e.path == root.join(&relative))
                && edit.original.as_deref().map(digest).as_ref() == Some(&record.after)
                && let Some(next) = edit.next.as_deref()
            {
                record.after = digest(next);
                changed = true;
            }
        }
        if changed {
            let next = toml::to_string(&records).map_err(|_| missing())?;
            edits.push(FileEdit {
                path,
                original: Some(raw),
                next: Some(next),
            });
        }
        Ok(())
    }
}
