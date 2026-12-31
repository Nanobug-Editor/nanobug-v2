//! Bounded native workspace actions retain owner and runtime generation until their one-shot reply.
use super::*;
impl Engine {
    pub(super) fn prepare_workspace_request(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        user_event: bool,
        request: nanobug_plugin_sdk::WorkspaceRequest,
    ) {
        let valid = (|| -> anyhow::Result<()> {
            anyhow::ensure!(
                user_event,
                "Workspace navigation requires an explicit user action or its live continuation"
            );
            anyhow::ensure!(
                self.records
                    .get(&key.namespace)
                    .is_some_and(|r| r.grants.contains(&Permission::ReadProject)),
                "Workspace actions require ReadProject permission"
            );
            anyhow::ensure!(
                self.lifecycle.wanted.contains_key(&key)
                    && self.projects.contains_key(&key.instance.project),
                "Originating project is closed"
            );
            anyhow::ensure!(
                self.view.workspace_requests.len()
                    < crate::plugins::session::delivery::WORKSPACE_REQUESTS
                    && !self
                        .view
                        .workspace_requests
                        .values()
                        .any(|r| r.owner == key),
                "A workspace action is already pending"
            );
            match &request {
                nanobug_plugin_sdk::WorkspaceRequest::ChooseDirectory { initial } => {
                    anyhow::ensure!(user_event, "A chooser requires an explicit user action");
                    anyhow::ensure!(
                        initial.as_ref().is_none_or(|s| s.len() <= 32768),
                        "Initial path exceeds bounds"
                    );
                }
                nanobug_plugin_sdk::WorkspaceRequest::OpenProject { path } => {
                    anyhow::ensure!(
                        path.len() <= 32768 && PathBuf::from(path).is_absolute(),
                        "Project path must be absolute"
                    );
                    anyhow::ensure!(
                        self.records
                            .get(&key.namespace)
                            .is_some_and(|r| r.grants.contains(&Permission::ChangeFiles)),
                        "Opening a created project requires ChangeFiles permission"
                    );
                }
            }
            Ok(())
        })();
        *self
            .requests
            .service_pending
            .entry(key.namespace.clone())
            .or_default() += 1;
        if let Err(error) = valid {
            let _ = self.finish.send(ResultEvent::Service(
                key,
                generation,
                ServiceResult {
                    token,
                    value: Err(format!("{error:#}")),
                },
            ));
            return;
        }
        let id = self.next();
        self.view.workspace_requests.insert(
            id,
            crate::plugins::session::WorkspaceRequest {
                project: key.instance.project,
                request,
                owner: key,
                generation,
                token,
            },
        );
        self.changed = true;
    }
    pub(super) fn workspace_result(&mut self, id: u64, value: Result<serde_json::Value, String>) {
        let Some(request) = self.view.workspace_requests.remove(&id) else {
            return;
        };
        self.changed = true;
        let _ = self.finish.send(ResultEvent::Service(
            request.owner,
            request.generation,
            ServiceResult {
                token: request.token,
                value,
            },
        ));
    }
}
