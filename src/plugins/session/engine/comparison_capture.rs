//! Native output is converted to owner-scoped documents before any payload enters WASM.
use super::*;
use crate::{
    comparison_service::{self, Cancellation, Captured},
    plugins::tools::{self, Run},
};

impl Engine {
    /// Execute an authorized provider and capture its optional complete comparison at `pair_pointer`.
    pub(super) fn run_comparison_tool(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        user: bool,
        tool: String,
        args: Vec<String>,
        stdin: String,
        pair_pointer: String,
    ) {
        let source = self.tool_source(&key, &tool, user).and_then(|source| {
            anyhow::ensure!(
                !self.config_apply_waits_for(&key),
                "Configuration is waiting for native operations"
            );
            anyhow::ensure!(
                pair_pointer.starts_with('/') && pair_pointer.len() <= 512,
                "Invalid comparison pointer"
            );
            anyhow::ensure!(
                source.declaration.background.is_none(),
                "Comparison capture requires a one-shot tool"
            );
            tools::check_args(&args)?;
            Ok(source)
        });
        let source = match source {
            Ok(source) => source,
            Err(error) => {
                self.tool_reply(key, generation, token, Err(format!("{error:#}")));
                return;
            }
        };
        let handle = self.next();
        let cancel = Cancellation::default();
        if let Some((_, previous)) = self
            .comparison_requests
            .insert(key.clone(), (handle, cancel.clone()))
        {
            previous.cancel();
        }
        let finish = self.finish.clone();
        let owner = key.clone();
        if self.tool_io.submit(move || {
            let mut captured = None;
            let value = (|| -> anyhow::Result<serde_json::Value> {
                anyhow::ensure!(!cancel.cancelled(), "Comparison cancelled before capture");
                let executable = source.executable()?;
                let run = Run {
                    profile: source.store.state_root().to_path_buf(),
                    namespace: owner.namespace.clone(),
                    tool,
                    project: source.project,
                    executable: executable.path().to_path_buf(),
                    args,
                    closed: source.closed,
                    timeout: Duration::from_secs(60),
                };
                let mut value = tools::execute_comparison(run, stdin, &cancel)?;
                anyhow::ensure!(
                    value["code"] == 0 && value["truncated"] == false,
                    "Incomplete comparison provider output: {}",
                    value["stderr"]
                );
                let stdout = value["stdout"].take();
                let mut body: serde_json::Value =
                    serde_json::from_str(stdout.as_str().context("Missing comparison output")?)?;
                drop(stdout);
                captured = capture_pair(&mut body, &pair_pointer, handle, &cancel)?;
                let stdout = serde_json::to_string(&body)?;
                anyhow::ensure!(
                    stdout.len() <= 8 * 1024 * 1024,
                    "Comparison metadata exceeds control budget"
                );
                value["stdout"] = stdout.into();
                Ok(value)
            })()
            .map_err(|error| format!("{error:#}"));
            if value.is_err() {
                captured = None;
            }
            let _ = finish.send(ResultEvent::Comparison(
                owner,
                generation,
                handle,
                ServiceResult { token, value },
                captured,
            ));
        }) {
            *self.tool_writes.entry(key.clone()).or_default() += 1;
            *self
                .requests
                .service_pending
                .entry(key.namespace)
                .or_default() += 1;
        } else {
            self.comparison_requests.remove(&key);
            self.tool_reply(
                key,
                generation,
                token,
                Err("Native comparison queue is busy".into()),
            );
        }
    }
}

/// Transfer full bodies out of `body`, attach a reference, and retain only canonical selection metadata.
fn capture_pair(
    body: &mut serde_json::Value,
    pointer: &str,
    handle: u64,
    cancel: &Cancellation,
) -> anyhow::Result<Option<Arc<Captured>>> {
    let Some(pair) = body.pointer_mut(pointer).filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    if !pair["new"]["binary"].is_null() || !pair["old"]["binary"].is_null() {
        return Ok(None);
    }
    let text = |pair: &mut serde_json::Value, side: &str| -> anyhow::Result<String> {
        let value = pair[side]["text"].take();
        let serde_json::Value::String(text) = value else {
            anyhow::bail!("Missing complete source text")
        };
        pair[side]["text"] = "".into();
        Ok(text)
    };
    let data = comparison_service::capture([text(pair, "new")?, text(pair, "old")?], cancel)
        .map_err(anyhow::Error::msg)?;
    pair["comparison"] = handle.into();
    pair["rows"] = serde_json::json!([]);
    pair["changes"] = serde_json::json!([]);
    pair["change_runs"]=serde_json::to_value(data.prepared.alignment.spans().iter().filter_map(|span|span.change.map(|first|
        serde_json::json!({"first":first,"old_start":span.old.start,"old_end":span.old.end,"new_start":span.new.start,"new_end":span.new.end,"kind":span.kind}))).collect::<Vec<_>>())?;
    Ok(Some(data))
}
