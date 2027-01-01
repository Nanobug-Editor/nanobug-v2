//! Immutable tool input identities and owner-local replay. No provider-specific file semantics.
use super::*;

const MAX_METADATA: usize = 512 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Identity {
    pub owner: Key,
    pub generation: u64,
    pub tool: String,
    pub configured_path: Option<String>,
    pub args: Vec<String>,
    pub pair_pointer: String,
    pub extensions: String,
    pub stdin: String,
    pub revalidate: bool,
}

#[derive(Clone)]
pub(super) struct Provider {
    pub id: Identity,
    pub source: tools::Source,
    pub preload: Vec<String>,
}

impl Provider {
    pub(super) fn read(
        &self,
        id: &Identity,
        handle: u64,
        cancel: &Cancellation,
        candidate: Option<&Cached>,
    ) -> anyhow::Result<(Value, Option<Arc<Captured>>)> {
        anyhow::ensure!(!cancel.cancelled(), "Comparison cancelled before capture");
        let source = &self.source;
        let executable = source.executable()?;
        let run = Run {
            profile: source.store.state_root().to_path_buf(),
            namespace: id.owner.namespace.clone(),
            tool: id.tool.clone(),
            project: source.project.clone(),
            executable: executable.path().to_path_buf(),
            args: id.args.clone(),
            closed: Arc::clone(&source.closed),
            timeout: Duration::from_secs(60),
        };
        let context = tools::ComparisonContext {
            extensions: &id.extensions,
            version: candidate.and_then(|entry| entry.version.as_deref()),
            speculative: handle == 0,
        };
        let mut value = tools::execute_comparison(run, id.stdin.clone(), cancel, context)?;
        anyhow::ensure!(
            value["code"] == 0 && value["truncated"] == false,
            "Incomplete comparison provider output: {}",
            value["stderr"]
        );
        anyhow::ensure!(!cancel.cancelled(), "Comparison cancelled");
        let stdout = value["stdout"].take();
        let mut body = decode(
            stdout.as_str().context("Missing comparison output")?,
            &id.pair_pointer,
        )?;
        drop(stdout);
        if id.revalidate && body.get("comparison_unchanged").is_some() {
            return candidate
                .filter(|entry| entry.validated_by(&body))
                .context("Invalid comparison validation response")?
                .replay(&id.pair_pointer, handle);
        }
        let layout = crate::plugins::profiles::previous(&source.record.release.manifest)
            .and_then(|entry| entry.capture.as_ref());
        let captured = match layout {
            Some(layout) => layout.capture(&mut body, &id.pair_pointer, |input| {
                prepare(input, handle, cancel)
            })?,
            None => capture_pair(&mut body, &id.pair_pointer, handle, cancel)?,
        };
        let stdout = serde_json::to_string(&body)?;
        anyhow::ensure!(
            stdout.len() <= 8 * 1024 * 1024,
            "Comparison metadata exceeds control budget"
        );
        value["stdout"] = stdout.into();
        Ok((value, captured))
    }
}

/// Fast text frames carry the same JSON metadata and feed the normal validation path.
fn decode(stdout: &str, pointer: &str) -> anyhow::Result<Value> {
    let Some((metadata, left, right)) = nanobug_plugin_sdk::comparison::split_frame(stdout)? else {
        return Ok(serde_json::from_str(stdout)?);
    };
    anyhow::ensure!(
        metadata.len() <= 8 * 1024 * 1024
            && left.len() <= comparison_service::MAX_SOURCE_BYTES
            && right.len() <= comparison_service::MAX_SOURCE_BYTES,
        "Comparison frame exceeds budget"
    );
    let mut body: Value = serde_json::from_str(metadata)?;
    anyhow::ensure!(
        body.get("comparison_unchanged").is_none(),
        "Conflicting comparison frame"
    );
    let pair = body
        .pointer_mut(pointer)
        .filter(|value| value.is_null())
        .context("Expected an empty comparison slot in framed metadata")?;
    *pair = json!({"left":left, "right":right});
    Ok(body)
}

/// Keep a small control reply and the original immutable allocation, never the tool's raw output.
pub(super) struct Cached {
    stdout: String,
    data: Arc<Captured>,
    version: Option<String>,
}

impl Cached {
    fn new(id: &Identity, stdout: String, data: Arc<Captured>) -> Option<(Arc<Self>, usize)> {
        if stdout.len() > MAX_METADATA {
            return None;
        }
        let version = if id.revalidate {
            let control: Value = serde_json::from_str(&stdout).ok()?;
            let tag = control.get("comparison_version")?.as_str()?;
            if !(1..=128).contains(&tag.len()) || !tag.bytes().all(|b| b.is_ascii_graphic()) {
                return None;
            }
            Some(tag.to_owned())
        } else {
            None
        };
        let weight = stdout.capacity()
            + data.retained_bytes()
            + id.stdin.len()
            + id.extensions.len()
            + id.args.iter().map(String::len).sum::<usize>();
        Some((
            Arc::new(Self {
                stdout,
                data,
                version,
            }),
            weight,
        ))
    }

    /// Bound the synchronous work on the supervisor, including an alias's first run expansion.
    pub(super) fn small_replay(&self) -> bool {
        self.stdout.len() <= 16 * 1024 && self.data.prepared.alignment.spans().len() <= 128
    }

    fn validated_by(&self, control: &Value) -> bool {
        self.version
            .as_deref()
            .is_some_and(|v| control["comparison_unchanged"].as_str() == Some(v))
    }

    pub(super) fn replay(
        &self,
        pointer: &str,
        handle: u64,
    ) -> anyhow::Result<(Value, Option<Arc<Captured>>)> {
        let mut body: Value = serde_json::from_str(&self.stdout)?;
        let pair = body
            .pointer_mut(pointer)
            .context("Missing comparison metadata")?;
        if pair.is_null() {
            *pair = serde_json::to_value(capture_result(&self.data, handle))?;
        } else {
            *pair
                .get_mut("handle")
                .context("Missing comparison reference")? = handle.into();
        }
        let stdout = serde_json::to_string(&body)?;
        anyhow::ensure!(
            stdout.len() <= 8 * 1024 * 1024,
            "Comparison metadata exceeds control budget"
        );
        Ok((
            json!({"code":0, "state":"exited", "stdout":stdout, "stderr":"", "truncated":false}),
            Some(Arc::clone(&self.data)),
        ))
    }
}

#[derive(Clone)]
pub(super) struct Cache(pub PreviewCache<Identity, Cached>);

impl Default for Cache {
    fn default() -> Self {
        Self(PreviewCache::new(16, 192 * 1024 * 1024))
    }
}

impl Cache {
    pub(super) fn store(&self, id: &Identity, value: &Value, data: &Arc<Captured>) {
        if let Some(stdout) = value["stdout"].as_str().filter(|s| s.len() <= MAX_METADATA)
            && let Some((item, bytes)) = Cached::new(id, stdout.to_owned(), Arc::clone(data))
        {
            self.0.insert(id.clone(), item, bytes);
        }
    }

    pub(super) fn seed(&self, provider: Provider, metadata: Value, data: &Arc<Captured>) -> bool {
        if !metadata
            .pointer(&provider.id.pair_pointer)
            .is_some_and(Value::is_null)
        {
            return false;
        }
        let Some((item, bytes)) = Cached::new(&provider.id, metadata.to_string(), Arc::clone(data))
        else {
            return false;
        };
        self.0.focus(None);
        self.0.insert(provider.id.clone(), item, bytes);
        self.predict(provider);
        true
    }

    pub(super) fn predict(&self, mut provider: Provider) {
        let keys = std::mem::take(&mut provider.preload)
            .into_iter()
            .filter(|stdin| *stdin != provider.id.stdin)
            .map(|stdin| Identity {
                stdin,
                ..provider.id.clone()
            })
            .collect();
        self.0.preload(keys, move |id, cancel| {
            let (mut value, data) = provider.read(id, 0, cancel, None).ok()?;
            let Value::String(stdout) = value["stdout"].take() else {
                return None;
            };
            Cached::new(id, stdout, data?)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> Identity {
        Identity {
            owner: Key {
                namespace: "fixture".into(),
                instance: nanobug_plugin_sdk::Instance {
                    project: 1,
                    module: "diff".into(),
                },
            },
            generation: 4,
            tool: "read".into(),
            configured_path: None,
            args: vec![],
            pair_pointer: "/sources".into(),
            extensions: "[]".into(),
            stdin: "file".into(),
            revalidate: true,
        }
    }

    #[test]
    fn framed_capture_requires_a_unique_empty_slot_and_complete_utf8() {
        let pair = CaptureInput {
            left: "left\n中文".into(),
            right: "".into(),
        };
        let frame = |header: Value| {
            let mut bytes = Vec::new();
            pair.write_frame(&mut bytes, &header).unwrap();
            String::from_utf8(bytes).unwrap()
        };
        let body = frame(json!({"payload":{"pair":null},"opaque":123}));
        assert_eq!(
            decode(&body, "/payload/pair").unwrap(),
            json!({"payload":{"pair":{"left":"left\n中文","right":""}},"opaque":123})
        );
        assert!(decode(&body, "/opaque").is_err());
        assert!(decode(&body, "/missing").is_err());
        assert!(
            decode(
                &frame(json!({"pair":null,"comparison_unchanged":"v1"})),
                "/pair"
            )
            .is_err()
        );
    }

    #[test]
    fn rapid_preview_burst_dispatches_only_the_last_delayed_read() {
        let mut previews = Previews::default();
        let key = identity().owner;
        let start = Instant::now();
        assert!(!previews.debounce(&key, 4, start));
        let mut other = key.clone();
        other.instance.project += 1;
        assert!(!previews.debounce(&other, 4, start));
        for handle in 1..=100 {
            let now = start + Duration::from_millis(handle * 10);
            assert!(previews.debounce(&key, 4, now));
            let cancel = previews.begin(key.clone(), 4, handle, None);
            previews.delayed.push(DelayedPreview {
                due: now + QUIET,
                cancel,
                owner: key.clone(),
                generation: 4,
                handle,
                token: handle as u32,
                job: Box::new(|| {}),
            });
            let retired = previews.ready(now);
            assert_eq!(retired.len(), usize::from(handle > 1));
            assert!(retired.iter().all(|item| item.cancel.cancelled()));
        }
        let last = start + Duration::from_secs(1);
        assert!(
            previews
                .ready(last + QUIET - Duration::from_millis(1))
                .is_empty()
        );
        let ready = previews.ready(last + QUIET);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].handle, 100);
        assert!(!ready[0].cancel.cancelled());
        assert!(!previews.debounce(&key, 4, last + QUIET));
        assert!(!previews.debounce(&key, 5, last + QUIET));
    }

    #[test]
    fn a_replaced_or_revoked_demand_cannot_publish_or_cancel_its_successor() {
        let mut previews = Previews::default();
        let key = identity().owner;
        let first = previews.begin(key.clone(), 4, 10, None);
        let current = previews.begin(key.clone(), 4, 11, None);
        assert!(first.cancelled());
        let response = ServiceResult {
            token: 12,
            value: Ok(json!({})),
        };
        assert!(!previews.finish(&key, 4, 10, &response, None));
        assert!(!previews.finish(&key, 5, 11, &response, None));
        assert!(!current.cancelled());
        assert!(previews.finish(&key, 4, 11, &response, None));
        assert!(!previews.finish(&key, 4, 11, &response, None));

        let revoked = previews.begin(key.clone(), 4, 12, None);
        previews.retain(|owner, generation| owner != &key || generation != 4);
        assert!(revoked.cancelled());
        assert!(!previews.finish(&key, 4, 12, &response, None));
        assert!(previews.pending.is_empty());
    }

    #[test]
    fn live_previews_require_explicit_validation_and_a_fresh_handle() {
        let id = identity();
        let pair =
            comparison_service::capture(["aaaa".into(), "bbbb".into()], &Cancellation::default())
                .unwrap();
        let metadata =
            |version: &str| json!({"sources":null,"comparison_version":version}).to_string();
        for bad in ["", "newline\n", &"a".repeat(129)] {
            assert!(Cached::new(&id, metadata(bad), pair.clone()).is_none());
        }
        assert!(Cached::new(&id, "{}".into(), pair.clone()).is_none());
        let (cached, _) = Cached::new(&id, metadata("v2"), pair.clone()).unwrap();
        assert_eq!(cached.version.as_deref(), Some("v2"));
        assert!(!cached.validated_by(&json!({"comparison_unchanged":"v1"})));
        assert!(!cached.validated_by(&json!({})));
        assert!(cached.validated_by(&json!({"comparison_unchanged":"v2"})));
        let (result, replayed) = cached.replay(&id.pair_pointer, 42).unwrap();
        assert!(Arc::ptr_eq(&replayed.unwrap(), &pair));
        let body: Value = serde_json::from_str(result["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(body["sources"]["handle"], 42);
        assert_eq!(body["sources"]["runs"][0]["new_end"], 1);
    }

    #[test]
    fn immutable_replay_isolated_by_owner_version_and_provider() {
        let mut id = identity();
        id.revalidate = false;
        let data = comparison_service::capture(["x".into(), "y".into()], &Cancellation::default())
            .unwrap();
        let cache = Cache::default();
        cache.store(
            &id,
            &json!({"stdout":json!({"sources":{"handle":1,"runs":[]}}).to_string()}),
            &data,
        );
        let hit = cache.0.get(&id).unwrap();
        let (value, _) = hit.replay("/sources", 2).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(value["stdout"].as_str().unwrap()).unwrap()["sources"]["handle"],
            2
        );
        for other in [
            Identity {
                generation: 5,
                ..id.clone()
            },
            Identity {
                stdin: "other".into(),
                ..id.clone()
            },
            Identity {
                revalidate: true,
                ..id.clone()
            },
            Identity {
                extensions: "[\"png\"]".into(),
                ..id.clone()
            },
            Identity {
                configured_path: Some("changed".into()),
                ..id.clone()
            },
        ] {
            assert!(cache.0.get(&other).is_none());
        }
        id.owner.instance.project += 1;
        assert!(cache.0.get(&id).is_none());
    }
}
