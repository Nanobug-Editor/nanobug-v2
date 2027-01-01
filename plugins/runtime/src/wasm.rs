//! Core WASM ABI and independent interactive and business execution lanes.

pub(super) mod adapt;
mod formatters;
pub(super) mod preview;
use crate::Output;
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::{
    DocumentSnapshot, Input, Instance, MAX_DOCUMENT_BYTES, MAX_MESSAGE, MAX_NATIVE_PANEL_OUTPUT,
    MAX_ORDINARY_MESSAGE, PluginEvent,
};
use nanobug_plugin_wire::{Compatibility, ErrorKind, Reply, Request, WorkerTiming, receive};
use std::{
    collections::{BTreeMap, VecDeque},
    io::BufRead,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    time::Instant,
};
use wasmtime::{
    Config, Engine, ExternType, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc,
};

/// Per-instance guest memory limit. Worker and host-owned resources have separate budgets.
const MEMORY: usize = 64 * 1024 * 1024;
/// Versioned UI resources allow a 64 MiB retained scene. The negotiated guest also needs its
/// business data, input JSON and one prepared publication; reserve a bounded four-times envelope.
/// Ordinary plugins keep the existing ceiling. This is a maximum, not an eager allocation.
const UI_MEMORY: usize = 256 * 1024 * 1024;
/// Work ceilings apply to start functions, allocator calls and the guest event handler together.
const UI_FUEL: u64 = 6_000_000;
const BUSINESS_FUEL: u64 = 60_000_000;
/// Parsing full native tool results is bounded separately from the unchanged interactive budget.
const MAX_DATA_FUEL: u64 = 1_200_000_000;
/// A cold checkpoint restores all accumulated pages once, while data replies append one page.
/// Keep this bounded lane separate from ordinary navigation and asynchronous tool continuations.
const MAX_RESTORE_FUEL: u64 = 2_400_000_000;
const MAX_DOCUMENT_BASES: usize = 8;

/// Scale current-contract asynchronous data by wire size; other data and UI keep their prior caps.
fn input_fuel(input: &Input, bytes: usize, ordinary: u64) -> u64 {
    // Full-document formatters can tokenize and verify the entire snapshot more than once.
    // Base their budget on source bytes alone, with the existing hard data ceiling.
    if ordinary == BUSINESS_FUEL
        && matches!(input.event, PluginEvent::Format { .. })
        && let Some(doc) = &input.document
    {
        return (doc.text.len() as u64)
            .saturating_mul(8192)
            .clamp(BUSINESS_FUEL, MAX_DATA_FUEL);
    }
    if input.syntax_highlighting {
        return BUSINESS_FUEL
            .max((bytes as u64).saturating_mul(128))
            .min(MAX_DATA_FUEL);
    }
    let restore = input.ui_state_enabled
        && input.ui_state.is_some()
        && matches!(input.event, PluginEvent::Open);
    if matches!(input.event, PluginEvent::ServiceResult { .. }) || restore {
        if input.has_native_panel_budget() || restore {
            // Data replies expand compact metadata into validated resources, rows and a checkpoint.
            // Persisted checkpoints may contain compact business metadata, not expanded rows.
            // Restoring ancestors and publishing resources needs the same per-byte work as data.
            // Only cold Open can restore a complete accumulated history; per-page and key caps stay fixed.
            let per_byte = if !input.ui_state_enabled { 128 } else { 768 };
            let ceiling = if restore {
                MAX_RESTORE_FUEL
            } else {
                MAX_DATA_FUEL
            };
            BUSINESS_FUEL
                .max((bytes as u64).saturating_mul(per_byte))
                .min(ceiling)
        } else {
            BUSINESS_FUEL
        }
    } else {
        ordinary
    }
}

/// Use the editor's private cache configuration. Missing or invalid cache config permits recompilation.
pub(super) fn engine(cache: Option<&Path>) -> Result<Engine> {
    let mut config = Config::new();
    config.consume_fuel(true);
    if let Some(path) = cache {
        config.cache(wasmtime::Cache::from_file(Some(path)).ok());
    }
    Ok(Engine::new(&config)?)
}

/// Validate actual exports and imports before instantiation. This ABI passes capabilities as messages.
fn compile(engine: &Engine, path: &Path) -> Result<Module> {
    let module = Module::from_file(engine, path)
        .map_err(anyhow::Error::from)
        .with_context(|| {
            format!(
                "invalid WASM: {}",
                nanobug_plugin_sdk::files::display_path(path)
            )
        })?;
    validate(module)
}

fn validate(module: Module) -> Result<Module> {
    ensure!(module.imports().next().is_none(), "unavailable WASM import");
    let Some(ExternType::Memory(memory)) = module.get_export("memory") else {
        anyhow::bail!("WASM must export memory");
    };
    ensure!(
        !memory.is_64() && !memory.is_shared() && memory.minimum() <= (MEMORY / 65536) as u64,
        "unsupported WASM memory"
    );
    for (name, params, results) in [
        ("nb_alloc", &["i32"][..], &["i32"][..]),
        ("nb_run", &["i32", "i32"][..], &["i64"][..]),
        ("nb_free", &["i32", "i32"][..], &[][..]),
    ] {
        let Some(ExternType::Func(signature)) = module.get_export(name) else {
            anyhow::bail!("WASM must export {name}");
        };
        ensure!(
            signature
                .params()
                .map(|ty| ty.to_string())
                .eq(params.iter().copied())
                && signature
                    .results()
                    .map(|ty| ty.to_string())
                    .eq(results.iter().copied()),
            "wrong WASM ABI for {name}"
        );
    }
    Ok(module)
}

/// All live guest state for one project module in one execution lane.
struct Guest {
    compatibility: Compatibility,
    instance: wasmtime::Instance,
    store: Store<StoreLimits>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    run: TypedFunc<(i32, i32), i64>,
    free: TypedFunc<(i32, i32), ()>,
}

fn guest_input(input: &Input, policy: &Compatibility) -> Result<Vec<u8>> {
    let Some((alias, profile)) = policy
        .profile_alias
        .as_deref()
        .zip(input.document_profile.as_deref())
    else {
        return Ok(serde_json::to_vec(input)?);
    };
    let mut data = serde_json::to_value(input)?;
    ensure!(
        !alias.starts_with("archive_") && !alias.is_empty() && data.get(alias).is_none(),
        "invalid compatibility alias"
    );
    data[alias] = profile.into();
    Ok(serde_json::to_vec(&data)?)
}

impl Guest {
    /// Instantiate verified code with private bounded memory and no native capabilities.
    fn new(engine: &Engine, module: &Module, fuel: u64, memory_limit: usize) -> Result<Self> {
        let limits = StoreLimitsBuilder::new()
            .instances(1)
            .memories(1)
            .tables(4)
            .memory_size(memory_limit)
            .table_elements(64 * 1024)
            .build();
        let mut store = Store::new(engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(fuel)?;
        let instance = wasmtime::Instance::new(&mut store, module, &[])?;
        Ok(Self {
            compatibility: Compatibility::default(),
            instance,
            memory: instance
                .get_memory(&mut store, "memory")
                .context("guest memory")?,
            alloc: instance.get_typed_func(&mut store, "nb_alloc")?,
            run: instance.get_typed_func(&mut store, "nb_run")?,
            free: instance.get_typed_func(&mut store, "nb_free")?,
            store,
        })
    }

    fn invoke(&mut self, bytes: &[u8], fuel: u64) -> Result<Vec<u8>> {
        self.store.set_fuel(fuel)?;
        let len = bytes.len() as i32;
        let ptr = self.alloc.call(&mut self.store, len)?;
        let start = usize::try_from(ptr).context("invalid WASM allocation")?;
        self.memory.write(&mut self.store, start, bytes)?;
        let value = self
            .run
            .call(&mut self.store, (ptr, len))
            .map_err(anyhow::Error::from)
            .with_context(|| {
                format!(
                    "guest execution failed at {} bytes of linear memory",
                    self.memory.data_size(&self.store)
                )
            })? as u64;
        let address = (value >> 32) as usize;
        let count = (value as u32) as usize;
        ensure!(
            count <= MAX_NATIVE_PANEL_OUTPUT && address <= i32::MAX as usize,
            "invalid WASM response"
        );
        // Decode inside the hard envelope before checking which bounded field owns the bytes.
        // Syntax requests can carry caller-owned source even from an ordinary plugin.
        let end = address + count;
        ensure!(
            end <= start || address >= start + bytes.len(),
            "WASM response overlaps its input"
        );
        let mut output = vec![0; count];
        self.memory.read(&self.store, address, &mut output)?;
        self.free.call(&mut self.store, (ptr, len))?;
        self.free
            .call(&mut self.store, (address as i32, count as i32))?;
        Ok(output)
    }

    /// Copy a complete request and response through the guest's checked memory.
    fn call(&mut self, input: &Input, fuel: u64) -> Result<nanobug_plugin_sdk::Output> {
        ensure!(
            self.compatibility.commands
                || !matches!(
                    input.event,
                    PluginEvent::CommandCompleted { .. } | PluginEvent::BeforeSave { .. }
                ),
            "Command callbacks require the negotiated contract"
        );
        let bytes = guest_input(input, &self.compatibility)?;
        let native = input.has_native_panel_budget();
        let file_changes =
            input.file_changes_contract.as_deref() == Some(nanobug_plugin_sdk::files::CONTRACT);
        ensure!(
            !matches!(input.event, PluginEvent::UiPublication { .. })
                || input
                    .ui
                    .as_ref()
                    .is_some_and(|grant| grant.contract == nanobug_plugin_sdk::ui::CONTRACT),
            "UI receipts require the negotiated contract"
        );
        ensure!(
            !matches!(input.event, PluginEvent::FilesChanged { .. }) || file_changes,
            "File events require the negotiated contract"
        );
        let restore = input.ui_state_enabled && matches!(input.event, PluginEvent::Open);
        if let Some(state) = &input.ui_state {
            ensure!(restore, "UI state is only supplied during initialization");
            nanobug_plugin_sdk::ui_state::validate_patch(&state.values)
                .map_err(anyhow::Error::msg)?;
        }
        ensure!(
            bytes.len()
                <= if restore
                    || input.syntax_highlighting
                    || native && matches!(input.event, PluginEvent::ServiceResult { .. })
                {
                    MAX_MESSAGE
                } else {
                    MAX_ORDINARY_MESSAGE
                },
            "WASM input exceeds message limit"
        );
        let output = self.invoke(&bytes, input_fuel(input, bytes.len(), fuel))?;
        let count = output.len();
        let mut decoded: nanobug_plugin_sdk::Output = match serde_json::from_slice(&output) {
            Ok(output) => output,
            Err(error) => {
                let Some(tool) = self.compatibility.formatter.as_deref() else {
                    return Err(error).context("invalid WASM response JSON");
                };
                let mut old: serde_json::Value = serde_json::from_slice(&output)?;
                if let Some(services) = old["services"].as_array_mut() {
                    for request in services {
                        if request
                            .get("operation")
                            .and_then(|o| o.get("service"))
                            .and_then(serde_json::Value::as_str)
                            == Some(tool)
                        {
                            request["operation"] =
                                serde_json::json!({"service":"format_language","tool":tool});
                        }
                    }
                }
                serde_json::from_value(old).context("invalid archived WASM response JSON")?
            }
        };
        for request in &decoded.services {
            if let nanobug_plugin_sdk::Service::Command { request } = &request.operation {
                ensure!(
                    self.compatibility.commands,
                    "Commands require the negotiated contract"
                );
                ensure!(
                    serde_json::to_vec(request)?.len()
                        <= nanobug_plugin_sdk::commands::MAX_REQUEST_BYTES,
                    "Command request exceeds its budget"
                );
            }
        }
        if let Some(archive) = self.compatibility.query.as_deref() {
            const PREVIOUS: &[(&str, &str, &str)] =
                include!(concat!(env!("OUT_DIR"), "/queries.rs"));
            for service in &mut decoded.services {
                if let nanobug_plugin_sdk::Service::QuerySyntax { language, query } =
                    &mut service.operation
                    && language == archive
                    && let Some(original) =
                        query.strip_prefix(nanobug_plugin_sdk::language::HIGHLIGHT_QUERY_PREFIX)
                    && let Some((_, _, replacement)) = PREVIOUS.iter().find(|(name, old, _)| {
                        *name == archive && original.trim_end().lines().eq(old.trim_end().lines())
                    })
                {
                    *query = format!(
                        "{}{}",
                        nanobug_plugin_sdk::language::HIGHLIGHT_QUERY_PREFIX,
                        replacement
                    );
                }
            }
        }
        nanobug_plugin_sdk::ui::validate_output(input.ui.as_ref(), &decoded)
            .map_err(anyhow::Error::msg)?;
        if let Some(watches) = &decoded.file_subscriptions {
            ensure!(
                file_changes,
                "File subscriptions require the negotiated contract"
            );
            nanobug_plugin_sdk::files::validate(watches).map_err(anyhow::Error::msg)?;
        }
        if !decoded
            .validate_publication_wire_budget(input.ui.is_some(), input.ui_state_enabled, count)
            .map_err(anyhow::Error::msg)?
            && !decoded
                .validate_syntax_wire_budget(input.syntax_highlighting, count)
                .map_err(anyhow::Error::msg)?
        {
            decoded
                .validate_state_wire_budget(native, input.ui_state_enabled, count)
                .map_err(anyhow::Error::msg)?;
        }
        Ok(decoded)
    }
}

/// A close request completes after both lanes have dropped all of its project stores.
enum Job {
    Request(Request, Instant),
    TrimCache,
    Close {
        id: u64,
        project: u64,
        lanes: Arc<AtomicU8>,
    },
}

/// Recent bases are shared within a lane and dropped with their project or under memory pressure.
fn remember_document(
    documents: &mut VecDeque<(u64, DocumentSnapshot)>,
    project: u64,
    document: DocumentSnapshot,
) {
    if document.text.len() > MAX_DOCUMENT_BYTES {
        return;
    }
    documents.retain(|(owner, old)| {
        (*owner, old.opening, old.revision) != (project, document.opening, document.revision)
    });
    if documents.len() == MAX_DOCUMENT_BASES {
        documents.pop_front();
    }
    documents.push_back((project, document));
}

/// Serve one lane in request order. Compiled modules can be reused within this process.
fn lane(engine: Engine, requests: mpsc::Receiver<Job>, output: Output, fuel: u64) -> Result<()> {
    let mut modules = BTreeMap::<PathBuf, Module>::new();
    let mut guests = BTreeMap::<Instance, Guest>::new();
    let mut documents = VecDeque::<(u64, DocumentSnapshot)>::new();
    while let Ok(job) = requests.recv() {
        let mut timing = WorkerTiming {
            queue_us: match &job {
                Job::Request(_, queued) => elapsed_us(*queued),
                _ => 0,
            },
            ..WorkerTiming::default()
        };
        let (id, result) = match job {
            Job::TrimCache => {
                modules.clear();
                documents.clear();
                continue;
            }
            Job::Request(Request::Inspect { id, modules }, _) => {
                let result = modules
                    .iter()
                    .try_for_each(|path| compile(&engine, path).map(drop))
                    .map(|()| Reply::Inspected { id });
                (id, result)
            }
            Job::Request(
                Request::Open {
                    id,
                    compatibility,
                    instance,
                    wasm,
                    input,
                    interactive,
                },
                _,
            ) => {
                let result = (|| -> Result<_> {
                    ensure!(!guests.contains_key(&instance), "module already opened");
                    if !modules.contains_key(&wasm) {
                        let start = Instant::now();
                        modules.insert(wasm.clone(), compile(&engine, &wasm)?);
                        timing.compile_us = elapsed_us(start);
                    }
                    let start = Instant::now();
                    let memory_limit = if input
                        .ui
                        .as_ref()
                        .is_some_and(|grant| grant.contract == nanobug_plugin_sdk::ui::CONTRACT)
                    {
                        UI_MEMORY
                    } else {
                        MEMORY
                    };
                    let mut guest = Guest::new(&engine, &modules[&wasm], fuel, memory_limit)?;
                    guest.compatibility = compatibility.unwrap_or_default();
                    timing.initialize_us = elapsed_us(start);
                    let start = Instant::now();
                    let result = guest.call(&input, fuel)?;
                    timing.compute_us = elapsed_us(start);
                    if interactive && let Some(document) = input.document {
                        remember_document(&mut documents, instance.project, document);
                    }
                    guests.insert(instance, guest);
                    Ok(Reply::Result {
                        id,
                        output: Box::new(result),
                        timing: Some(timing),
                    })
                })();
                (id, result)
            }
            Job::Request(
                Request::Call {
                    id,
                    instance,
                    input,
                    ..
                },
                _,
            ) => {
                // Data continuations may parse a complete tool result. Keep the owning guest
                // and queue, but allow the bounded business budget instead of the input budget.
                let fuel = if matches!(input.event, PluginEvent::ServiceResult { .. }) {
                    BUSINESS_FUEL
                } else {
                    fuel
                };
                let start = Instant::now();
                let result = guests
                    .get_mut(&instance)
                    .context("module is closed")
                    .and_then(|guest| formatters::call(&engine, guest, &input, fuel))
                    .map(|result| {
                        timing.compute_us = elapsed_us(start);
                        Reply::Result {
                            id,
                            output: Box::new(result),
                            timing: Some(timing),
                        }
                    });
                (id, result)
            }
            Job::Request(
                Request::RefreshDocument {
                    id,
                    instance,
                    mut input,
                    delta,
                    ..
                },
                _,
            ) => {
                let result = (|| -> Result<_> {
                    ensure!(
                        matches!(input.event, PluginEvent::DocumentChanged),
                        "invalid document refresh"
                    );
                    let guest = guests.get_mut(&instance).context("module is closed")?;
                    if let Some(delta) = delta {
                        ensure!(input.document.is_none(), "duplicate document refresh input");
                        let base = documents.iter().find(|(project, base)| {
                            (*project, base.opening, base.revision)
                                == (instance.project, delta.opening, delta.base_revision)
                        });
                        let Some(document) = base.and_then(|(_, base)| delta.apply(base)) else {
                            return Ok(Reply::DocumentResync { id });
                        };
                        input.document = Some(document);
                    }
                    let start = Instant::now();
                    let result = guest.call(&input, fuel)?;
                    timing.compute_us = elapsed_us(start);
                    if let Some(document) = input.document {
                        remember_document(&mut documents, instance.project, document);
                    }
                    Ok(Reply::Result {
                        id,
                        output: Box::new(result),
                        timing: Some(timing),
                    })
                })();
                (id, result)
            }
            Job::Close { id, project, lanes } => {
                guests.retain(|instance, _| instance.project != project);
                documents.retain(|(owner, _)| *owner != project);
                if lanes.fetch_sub(1, Ordering::AcqRel) == 1 {
                    output.send(Reply::Closed { id, project })?;
                }
                continue;
            }
            _ => anyhow::bail!("wrong request for WASM worker"),
        };
        match result {
            Ok(reply) => output.send(reply)?,
            Err(error) => output.error(id, ErrorKind::Failed, execution_error(&error))?,
        }
    }
    Ok(())
}

/// Put the actual cause before a potentially long WASM stack so the bounded reply preserves it.
fn execution_error(error: &anyhow::Error) -> String {
    format!("{}\n{error:#}", error.root_cause())
}

/// Route UI and business traffic to separate bounded execution threads.
pub(super) fn serve(mut input: impl BufRead, output: Output, engine: Engine) -> Result<()> {
    let (ui, ui_rx) = mpsc::sync_channel(16);
    let (business, business_rx) = mpsc::sync_channel(16);
    for (receiver, fuel) in [(ui_rx, UI_FUEL), (business_rx, BUSINESS_FUEL)] {
        let engine = engine.clone();
        let output = output.clone();
        std::thread::spawn(move || {
            let _ = lane(engine, receiver, output, fuel);
        });
    }
    while let Some(request) = receive(&mut input)? {
        let (id, target) = match request {
            Request::Open {
                id, interactive, ..
            }
            | Request::Call {
                id, interactive, ..
            }
            | Request::RefreshDocument {
                id, interactive, ..
            } => (id, if interactive { &ui } else { &business }),
            Request::Inspect { id, .. } => (id, &business),
            Request::TrimCache => {
                for queue in [&ui, &business] {
                    let _ = queue.try_send(Job::TrimCache);
                }
                continue;
            }
            Request::Close { id, project } => {
                let lanes = Arc::new(AtomicU8::new(2));
                for queue in [&ui, &business] {
                    queue.send(Job::Close {
                        id,
                        project,
                        lanes: Arc::clone(&lanes),
                    })?;
                }
                continue;
            }
            _ => anyhow::bail!("wrong request for WASM worker"),
        };
        if target
            .try_send(Job::Request(request, Instant::now()))
            .is_err()
        {
            output.error(id, ErrorKind::Busy, "Plugin worker is busy")?;
        }
    }
    Ok(())
}

fn elapsed_us(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn guest_only_sees_the_current_profile_alias() {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "event":{"event":"open"}, "document":null, "settings":{}, "draft":"",
            "archive_offline":"untrusted", "document_profile":"first"
        }))
        .unwrap();
        let mut policy = Compatibility {
            commands: true,
            profile_alias: Some("old_profile".into()),
            query: Some("private".into()),
            formatter: Some("private".into()),
            offline: Some("private".into()),
        };
        for profile in ["first", "second"] {
            input.document_profile = Some(profile.into());
            let mut expected = serde_json::to_value(&input).unwrap();
            assert!(expected.get("archive_offline").is_none());
            assert_eq!(
                guest_input(&input, &Compatibility::default()).unwrap(),
                serde_json::to_vec(&input).unwrap()
            );
            expected["old_profile"] = profile.into();
            assert_eq!(
                guest_input(&input, &policy).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );
        }
        for reserved in ["archive_query", "settings"] {
            policy.profile_alias = Some(reserved.into());
            assert!(guest_input(&input, &policy).is_err());
        }
        input.document_profile = None;
        assert_eq!(
            guest_input(&input, &policy).unwrap(),
            serde_json::to_vec(&input).unwrap()
        );
    }

    #[test]
    fn format_budget_scales_only_for_document_work() {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "event":{"event":"format", "selection":null, "path":null},
            "document":null, "settings":{}, "draft":""
        }))
        .unwrap();
        assert_eq!(
            input_fuel(&input, MAX_MESSAGE, BUSINESS_FUEL),
            BUSINESS_FUEL
        );
        input.document = Some(DocumentSnapshot {
            path: None,
            revision: 0,
            opening: 1,
            text: "x".repeat(MAX_DOCUMENT_BYTES),
        });
        let scaled = input_fuel(&input, MAX_MESSAGE, BUSINESS_FUEL);
        assert!(scaled > BUSINESS_FUEL && scaled <= MAX_DATA_FUEL);
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), UI_FUEL);
        input.event = PluginEvent::DocumentChanged;
        assert_eq!(
            input_fuel(&input, MAX_MESSAGE, BUSINESS_FUEL),
            BUSINESS_FUEL
        );
    }

    /// Only host-confirmed large-document contracts scale data fuel; UI events keep their lane cap.
    #[test]
    fn native_data_budget_does_not_expand_ordinary_or_ui_work() {
        let mut input: Input = serde_json::from_value(serde_json::json!({
            "event":{"event":"service_result","result":{"token":1,"value":{"Ok":null}}},
            "document":null, "settings":{}, "draft":""
        }))
        .unwrap();
        assert_eq!(input_fuel(&input, 8 * 1024 * 1024, UI_FUEL), BUSINESS_FUEL);
        input.native_panel_contract = Some(nanobug_plugin_sdk::panel::FOOTER_CONTRACT.into());
        assert_eq!(input_fuel(&input, 8 * 1024 * 1024, UI_FUEL), BUSINESS_FUEL);
        input.native_panel_contract = Some(nanobug_plugin_sdk::panel::CONTRACT.into());
        assert_eq!(
            input_fuel(&input, 8 * 1024 * 1024, UI_FUEL),
            8 * 1024 * 1024 * 128
        );
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), MAX_DATA_FUEL);
        input.native_panel_contract = Some(nanobug_plugin_sdk::panel::NOTICE_CONTRACT.into());
        assert_eq!(
            input_fuel(&input, 8 * 1024 * 1024, UI_FUEL),
            8 * 1024 * 1024 * 128
        );
        input.event = PluginEvent::Ui {
            action: "select".into(),
            argument: serde_json::Value::Null,
        };
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), UI_FUEL);
        input.ui_state_enabled = true;
        input.ui_state = Some(Default::default());
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), UI_FUEL);
        input.event = PluginEvent::Open;
        assert_eq!(
            input_fuel(&input, 2 * 1024 * 1024, UI_FUEL),
            2 * 1024 * 1024 * 768
        );
        assert_eq!(
            input_fuel(&input, 7 * 1024 * 1024, UI_FUEL),
            MAX_RESTORE_FUEL
        );
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), MAX_RESTORE_FUEL);
        input.event = PluginEvent::ServiceResult {
            result: nanobug_plugin_sdk::ServiceResult {
                token: 1,
                value: Ok(serde_json::Value::Null),
            },
        };
        assert_eq!(input_fuel(&input, 512 * 1024, UI_FUEL), 512 * 1024 * 768);
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), MAX_DATA_FUEL);
        input.event = PluginEvent::Open;
        input.ui_state_enabled = false;
        assert_eq!(input_fuel(&input, MAX_MESSAGE, UI_FUEL), UI_FUEL);
    }

    #[test]
    fn execution_failure_keeps_cause_before_the_bounded_stack() {
        let error = anyhow::anyhow!("all fuel consumed").context("stack frame\n".repeat(400));
        let message: String = execution_error(&error).chars().take(2048).collect();
        assert!(message.starts_with("all fuel consumed\n"));
    }
}
