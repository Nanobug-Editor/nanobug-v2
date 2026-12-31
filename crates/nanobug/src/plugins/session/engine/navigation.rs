//! Explicit navigation is an acknowledged business operation, never replaceable view state.
use super::*;

impl Engine {
    pub(super) fn open_file_intent(
        &mut self,
        key: &Key,
        generation: u64,
        token: u64,
        path: String,
        user: bool,
    ) -> Result<(), String> {
        if !user
            || !self
                .records
                .get(&key.namespace)
                .is_some_and(|record| record.grants.contains(&Permission::ReadProject))
        {
            return Err("Only a user action with project read permission can open a file".into());
        }
        if path.is_empty() || path.len() > 4096 {
            return Err("Invalid file navigation path".into());
        }
        let root = &self
            .projects
            .get(&key.instance.project)
            .ok_or("File navigation project closed")?
            .root;
        let path = crate::plugins::project_path(root, &path).map_err(|error| error.to_string())?;
        if self.view.open_files.len() >= 64 {
            return Err("File navigation queue is busy; please retry the operation".into());
        }
        self.view.open_files.push(super::super::OpenFileIntent {
            key: key.clone(),
            generation,
            surface_revision: self
                .view
                .surfaces
                .get(key)
                .filter(|surface| surface.generation == generation)
                .map(|surface| surface.revision),
            token,
            path,
        });
        self.changed = true;
        Ok(())
    }
}
