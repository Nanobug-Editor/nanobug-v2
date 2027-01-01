//! Native output is converted to owner-scoped documents before any payload enters WASM.
use super::*;
use crate::{
    comparison_service::{self, Cancellation, Captured, PreviewCache},
    plugins::tools::{self, Run},
};
use nanobug_plugin_sdk::comparison::{PreviewRequest, PreviewSeed};
use serde_json::{Value, json};

mod previews;
use previews::{Identity, Provider};

/// Opt-in one-shot comparisons. Live providers must confirm each reuse.
#[derive(Default)]
pub(super) struct Previews {
    cache: previews::Cache,
    pending: BTreeMap<Key, Demand>,
    recent: BTreeMap<Key, (u64, Instant)>,
    delayed: Vec<DelayedPreview>,
}

const QUIET: Duration = Duration::from_millis(80);

struct DelayedPreview {
    due: Instant,
    cancel: Cancellation,
    job: Box<dyn FnOnce() + Send>,
    owner: Key,
    generation: u64,
    handle: u64,
    token: u32,
}

struct Demand {
    generation: u64,
    handle: u64,
    cancel: Cancellation,
    provider: Option<Provider>,
}

impl Previews {
    // The first selection starts immediately. Only a burst waits for the last selection.
    fn debounce(&mut self, key: &Key, generation: u64, now: Instant) -> bool {
        self.recent
            .insert(key.clone(), (generation, now))
            .is_some_and(|(previous, at)| previous == generation && now.duration_since(at) < QUIET)
    }

    fn ready(&mut self, now: Instant) -> Vec<DelayedPreview> {
        self.recent
            .retain(|_, (_, at)| now.duration_since(*at) < QUIET);
        self.delayed
            .extract_if(.., |item| item.cancel.cancelled() || now >= item.due)
            .collect()
    }

    fn begin(
        &mut self,
        key: Key,
        generation: u64,
        handle: u64,
        provider: Option<Provider>,
    ) -> Cancellation {
        let cancel = Cancellation::default();
        let demand = Demand {
            generation,
            handle,
            cancel: cancel.clone(),
            provider,
        };
        if let Some(previous) = self.pending.insert(key, demand) {
            previous.cancel.cancel();
        }
        cancel
    }

    /// A denied, deactivated or reloaded provider must lose both pending work and cache access.
    pub(super) fn retain(&mut self, valid: impl Fn(&Key, u64) -> bool) {
        self.pending.retain(|key, demand| {
            let keep = valid(key, demand.generation);
            if !keep {
                demand.cancel.cancel();
            }
            keep
        });
        self.cache.0.retain(|id| valid(&id.owner, id.generation));
    }

    /// Only the latest successfully completed capture may start new predictions.
    pub(super) fn finish(
        &mut self,
        key: &Key,
        generation: u64,
        handle: u64,
        result: &ServiceResult,
        data: Option<&Arc<Captured>>,
    ) -> bool {
        if !self
            .pending
            .get(key)
            .is_some_and(|d| d.handle == handle && d.generation == generation)
        {
            return false;
        }
        let demand = self.pending.remove(key).expect("matched demand");
        if demand.cancel.cancelled() {
            return false;
        }
        if let (Some(provider), Ok(value), Some(data)) = (demand.provider, &result.value, data) {
            self.cache.store(&provider.id, value, data);
            self.cache.predict(provider);
        }
        true
    }
}

impl Engine {
    pub(super) fn dispatch_previews(&mut self) {
        for item in self.comparison_previews.ready(Instant::now()) {
            let error = if item.cancel.cancelled() {
                nanobug_plugin_sdk::comparison::CAPTURE_SUPERSEDED
            } else if self.tool_io.submit(item.job) {
                continue;
            } else {
                "Native comparison queue is busy"
            };
            // Complete the original token and free its service slot even if no worker ran.
            self.event(ResultEvent::Comparison(
                item.owner,
                item.generation,
                item.handle,
                ServiceResult {
                    token: item.token,
                    value: Err(error.into()),
                },
                None,
            ));
        }
    }

    /// Authorize each demand before lookup, including cache hits and predictions.
    pub(super) fn run_comparison_tool(
        &mut self,
        key: Key,
        generation: u64,
        token: u32,
        user: bool,
        request: PreviewRequest,
        cacheable: bool,
    ) {
        let PreviewRequest {
            tool,
            args,
            stdin,
            pair_pointer,
            preload,
            seed,
            revalidate,
        } = request;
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
            anyhow::ensure!(
                preload.len() <= comparison_service::MAX_PRELOAD
                    && preload
                        .iter()
                        .chain([&stdin])
                        .all(|s| s.len() <= 256 * 1024),
                "Comparison input exceeds budget"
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
        let extensions = self
            .view
            .preview_providers
            .iter()
            .filter(|(k, _)| k.instance.project == key.instance.project)
            .flat_map(|(_, provider)| provider.snapshot_extensions())
            .collect::<BTreeSet<_>>();
        let id = Identity {
            owner: key.clone(),
            generation,
            tool,
            args,
            pair_pointer,
            stdin,
            revalidate,
            configured_path: source.configured_path.clone(),
            extensions: serde_json::to_string(&extensions).expect("preview extensions"),
        };
        let provider = Provider {
            id,
            source,
            preload,
        };
        let cache = self.comparison_previews.cache.clone();
        if let Some(PreviewSeed { handle, metadata }) = seed {
            let seeded = self
                .view
                .comparison_bindings
                .get(&handle)
                .filter(|binding| binding.owner == key && binding.generation == generation)
                .filter(|_| !self.comparison_previews.pending.contains_key(&key))
                .is_some_and(|binding| cache.seed(provider, metadata, &binding.data));
            self.tool_reply(key, generation, token, Ok(json!({"seeded":seeded})));
            std::thread::current().unpark();
            return;
        }

        let handle = self.next();
        let now = Instant::now();
        let delay = cacheable && self.comparison_previews.debounce(&key, generation, now);
        let cancel = self.comparison_previews.begin(
            key.clone(),
            generation,
            handle,
            cacheable.then(|| provider.clone()),
        );
        cache
            .0
            .focus((cacheable && !revalidate).then_some(&provider.id));
        // A small immutable hit has no I/O. Keep it out of the tool queue even when
        // cancelled or unrelated slow tools are still draining their child processes.
        if cacheable
            && !revalidate
            && let Some(hit) = cache.0.get(&provider.id).filter(|item| item.small_replay())
            && let Ok((value, data)) = hit.replay(&provider.id.pair_pointer, handle)
        {
            *self.tool_writes.entry(key.clone()).or_default() += 1;
            *self
                .requests
                .service_pending
                .entry(key.namespace.clone())
                .or_default() += 1;
            let _ = self.finish.send(ResultEvent::Comparison(
                key,
                generation,
                handle,
                ServiceResult {
                    token,
                    value: Ok(value),
                },
                data,
            ));
            // The supervisor drained its event queue before dispatching this call. A cache
            // hit has no worker to wake it up, so process the reply on the next turn now.
            std::thread::current().unpark();
            return;
        }
        let finish = self.finish.clone();
        let owner = key.clone();
        let queued_cancel = cancel.clone();
        let job = move || {
            let result = (|| -> anyhow::Result<_> {
                anyhow::ensure!(!cancel.cancelled(), "Comparison cancelled");
                let candidate = if revalidate {
                    // A live read rechecks its input even when a prediction has just finished.
                    cache.0.get(&provider.id)
                } else {
                    if cacheable && let Some(hit) = cache.0.wait_for(&provider.id, &cancel) {
                        return hit.replay(&provider.id.pair_pointer, handle);
                    }
                    None
                };
                provider.read(&provider.id, handle, &cancel, candidate.as_deref())
            })();
            let (value, data) = match result {
                Ok((value, data)) => (Ok(value), data),
                Err(error) => (Err(format!("{error:#}")), None),
            };
            let _ = finish.send(ResultEvent::Comparison(
                owner,
                generation,
                handle,
                ServiceResult { token, value },
                data,
            ));
        };
        let accepted = if delay {
            self.comparison_previews.delayed.push(DelayedPreview {
                due: now + QUIET,
                cancel: queued_cancel,
                job: Box::new(job),
                owner: key.clone(),
                generation,
                handle,
                token,
            });
            true
        } else {
            self.tool_io.submit(job)
        };
        if accepted {
            *self.tool_writes.entry(key.clone()).or_default() += 1;
            *self
                .requests
                .service_pending
                .entry(key.namespace)
                .or_default() += 1;
        } else {
            self.comparison_previews.pending.remove(&key);
            self.tool_reply(
                key,
                generation,
                token,
                Err("Native comparison queue is busy".into()),
            );
        }
    }
}

#[test]
fn tool_comparison_moves_large_files_out_of_metadata() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let bytes = include_bytes!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/assets/nanobug-logo.png"
    ));
    let mut body = serde_json::json!({"sources":{"left":"","right":"","files":[
        {"extension":"png","base64":STANDARD.encode(bytes)}, null
    ]}});
    let mut bad = body.clone();
    bad["sources"]["files"][0]["extension"] = "../png".into();
    assert!(capture_pair(&mut bad, "/sources", 2, &Cancellation::default()).is_err());
    let data = capture_pair(&mut body, "/sources", 3, &Cancellation::default())
        .unwrap()
        .unwrap();
    assert_eq!(data.files[0].as_ref().unwrap().1.as_slice(), bytes);
    assert!(data.files[1].is_none());
    assert_eq!(body["sources"]["handle"], 3);
    assert!(body.to_string().len() < 128);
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
    let mut value = pair.take();
    let files = value
        .as_object_mut()
        .and_then(|object| object.remove("files"))
        .map(serde_json::from_value::<[Option<nanobug_plugin_sdk::comparison::CaptureFile>; 2]>)
        .transpose()?
        .unwrap_or_default();
    let input: CaptureInput = serde_json::from_value(value)?;
    let mut sources = [None, None];
    for (side, file) in files.into_iter().enumerate() {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let Some(file) = file else { continue };
        anyhow::ensure!(!cancel.cancelled(), "Comparison cancelled");
        anyhow::ensure!(
            [&input.left, &input.right][side].is_empty()
                && !file.extension.is_empty()
                && file.extension.len() <= 128
                && !file.extension.contains(['/', '\\', '.', '\0']),
            "Invalid comparison file"
        );
        anyhow::ensure!(
            file.base64.len() <= comparison_service::MAX_SOURCE_BYTES.div_ceil(3) * 4,
            "Comparison file too large"
        );
        let bytes = STANDARD.decode(file.base64)?;
        anyhow::ensure!(
            bytes.len() <= comparison_service::MAX_SOURCE_BYTES,
            "Comparison file too large"
        );
        sources[side] = Some((file.extension, Arc::new(bytes)));
    }
    let data = comparison_service::capture_with_files([input.left, input.right], sources, cancel)
        .map_err(anyhow::Error::msg)?;
    let result = capture_result(&data, handle);
    *pair = serde_json::to_value(result)?;
    Ok(Some(data))
}

use nanobug_plugin_sdk::comparison::{CaptureInput, CaptureResult, ChangeRun};

fn prepare(
    input: CaptureInput,
    handle: u64,
    cancel: &Cancellation,
) -> anyhow::Result<(CaptureResult, Arc<Captured>)> {
    let data = comparison_service::capture([input.left, input.right], cancel)
        .map_err(anyhow::Error::msg)?;
    Ok((capture_result(&data, handle), data))
}

fn capture_result(data: &Captured, handle: u64) -> CaptureResult {
    let runs = data
        .prepared
        .alignment
        .spans()
        .iter()
        .filter_map(|span| {
            Some(ChangeRun {
                first: span.change?,
                old_start: span.old.start,
                old_end: span.old.end,
                new_start: span.new.start,
                new_end: span.new.end,
                kind: span.kind,
            })
        })
        .collect();
    CaptureResult { handle, runs }
}

#[test]
fn tool_comparison_keeps_opaque_metadata_and_releases_sources() {
    let mut body = serde_json::json!({"sources":{"left":"one","right":"two"},
        "rows":[17],"changes":"caller","other":{"new":{"text":"untouched"}}});
    let captured = capture_pair(&mut body, "/sources", 31, &Cancellation::default()).unwrap();
    assert!(captured.is_some());
    assert_eq!(body["sources"]["handle"], 31);
    assert_eq!(body["sources"]["runs"][0]["new_end"], 1);
    assert_eq!(body["rows"][0], 17);
    assert_eq!(body["changes"], "caller");
    assert_eq!(body["other"]["new"]["text"], "untouched");
    assert!(body["sources"].get("left").is_none());
}
