//! Each authorized language server gets a private, lazily started protocol worker.
//! Guest code can describe an LSP request, never start a process or write to an editor.
use super::*;
use crate::plugins::pipe::Worker;
use nanobug_plugin_sdk::language::adapter::DiagnosticResponse;
use nanobug_plugin_wire::{Reply, Request as WireRequest};

pub(super) struct Protocol {
    previous: Option<String>,
    module: Option<AdapterModule>,
    worker: Option<Worker>,
    pub(super) cancelled: Option<Box<dyn Fn() -> bool + Send>>,
    next: u64,
}

impl Protocol {
    pub(super) fn new(server: &Server) -> Self {
        Self {
            previous: server.previous_adapter(),
            module: None,
            worker: None,
            cancelled: None,
            next: 0,
        }
    }
    pub(super) fn bind(&mut self, module: AdapterModule) {
        self.module = Some(module);
    }
    pub(super) fn adapt(&mut self, input: AdapterInput) -> Result<Value> {
        self.call(serde_json::to_value(input)?)
    }
    pub(super) fn call(&mut self, value: Value) -> Result<Value> {
        let cancelled = self
            .cancelled
            .as_deref()
            .map(|check| check as &dyn Fn() -> bool);
        if self.worker.is_none() {
            ensure!(
                self.module.is_some() || self.previous.is_some(),
                "Missing language adapter"
            );
            let cache = self.module.as_ref().and_then(|m| m.cache.as_deref());
            self.worker = Some(Worker::start_observed(
                "language-adapter",
                cache,
                None,
                cancelled,
            )?);
        }
        let worker = self.worker.as_ref().unwrap();
        self.next += 1;
        let id = self.next;
        worker.post(WireRequest::Adapt {
            id,
            wasm: self.module.as_ref().map(|m| m.wasm.clone()),
            previous: self.previous.clone(),
            value,
        })?;
        let timeout = if cfg!(debug_assertions) && id == 1 {
            // The development compiler may spend several seconds on the first cold module.
            Duration::from_secs(30)
        } else {
            Duration::from_secs(4)
        };
        match worker.wait_observed(timeout, cancelled)? {
            Reply::Parsed {
                id: response,
                value,
            } if response == id => Ok(value),
            Reply::Error { message, .. } => anyhow::bail!("{message}"),
            _ => anyhow::bail!("Unexpected language adapter response"),
        }
    }
}

pub(super) struct Check {
    state: Value,
    step: u8,
}

impl DiagnosticRequest {
    fn current(&self, version: i32) -> bool {
        self.version == version && Instant::now() < self.deadline
    }
}

impl Client {
    /// Bound all follow-up operations to the original URI, revision and deadline.
    pub(super) fn diagnostic_response(
        &mut self,
        request: DiagnosticRequest,
        check: Check,
        result: &mut Value,
        event: &impl Fn(Event),
    ) -> Result<()> {
        let Some(open) = self
            .documents
            .get_mut(&request.uri)
            .filter(|open| request.current(open.version))
        else {
            return Ok(());
        };
        let client = self.server.client();
        if check.step == 0 {
            let items = if client
                .hooks
                .contains(&nanobug_plugin_sdk::language::adapter::Hook::Result)
            {
                self.protocol.adapt(AdapterInput::Result {
                    result: result.clone(),
                })?
            } else {
                result["items"].take()
            };
            let Value::Array(mut items) = items else {
                return Ok(());
            };
            if !request.current(open.version) {
                return Ok(());
            }
            items.truncate(512);
            open.report_diagnostics(items, event);
        }
        if !client
            .hooks
            .contains(&nanobug_plugin_sdk::language::adapter::Hook::Diagnostic)
        {
            return Ok(());
        }
        let Some(reports) = &mut open.reports else {
            return Ok(());
        };
        let first = check.step == 0;
        if first && reports.disk.as_deref() == Some(&open.snapshot.text) {
            return Ok(());
        }
        let field = client.declaration_field.clone().filter(|_| first);
        let value = self.protocol.adapt(AdapterInput::Diagnostic {
            uri: request.uri.clone(),
            state: check.state,
            cache: reports.cache.clone(),
            grammar: field.as_ref().map(|_| self.server.spec().language.clone()),
            name_field: field,
            text: first.then(|| open.snapshot.text.clone()),
            saved: first
                .then(|| reports.disk.as_deref().map(str::to_owned))
                .flatten(),
            result: (!first).then(|| result.take()),
            text_nodes: None,
            saved_nodes: None,
        })?;
        let Some(output) = serde_json::from_value::<Option<DiagnosticResponse>>(value)? else {
            return Ok(());
        };
        if !request.current(open.version) {
            return Ok(());
        }
        if let Some(method) = &output.method {
            Check::validate_method(check.step, method, &client.methods)?;
        }
        if apply_diagnostic(reports, output.cache, output.item)? {
            reports.publish(&open.snapshot, event);
        }
        if let Some(method) = output.method {
            self.diagnostic_serial += 1;
            let id = format!("diagnostics-{}", self.diagnostic_serial);
            self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":output.params}))?;
            self.diagnostic_requests.insert(
                id,
                (
                    request,
                    Check {
                        step: check.step + 1,
                        state: output.state,
                    },
                ),
            );
        }
        Ok(())
    }
}

/// Return whether the displayed supplemental diagnostic needs publishing.
fn apply_diagnostic(
    reports: &mut reports::Reports,
    cache: Option<Value>,
    item: Option<Value>,
) -> Result<bool> {
    ensure!(
        item.as_ref().is_none_or(|v| v.is_null() || v.is_object()),
        "Invalid diagnostic item"
    );
    if let Some(cache) = cache {
        reports.cache = cache;
    }
    let Some(item) = item else { return Ok(false) };
    reports.extra = (!item.is_null()).then_some(item);
    Ok(true)
}

impl Check {
    fn validate_method(step: u8, method: &str, allowed: &BTreeSet<String>) -> Result<()> {
        ensure!(step < 4, "Too many diagnostic continuations");
        ensure!(
            allowed.contains(method),
            "Undeclared language adapter method"
        );
        Ok(())
    }

    pub(super) fn initial() -> Self {
        Self {
            state: Value::Null,
            step: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn continuations_require_permission_remaining_steps_and_a_live_version() {
        let allowed = BTreeSet::from(["sample/check".into()]);
        assert!(Check::validate_method(3, "sample/check", &allowed).is_ok());
        assert!(Check::validate_method(4, "sample/check", &allowed).is_err());
        assert!(Check::validate_method(0, "unknown", &allowed).is_err());
        let mut request = DiagnosticRequest {
            uri: "file:///fixture".into(),
            version: 3,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        assert!(request.current(3));
        assert!(!request.current(4));
        request.deadline = Instant::now();
        assert!(!request.current(3));
    }

    #[test]
    fn omitted_diagnostic_keeps_the_supplement() {
        let mut reports = reports::Reports::default();
        reports.extra = Some(json!({"message":"previous"}));
        assert!(!apply_diagnostic(&mut reports, Some(json!(false)), None).unwrap());
        assert_eq!(reports.extra.unwrap()["message"], "previous");
        assert_eq!(reports.cache, false);
    }

    #[test]
    fn null_diagnostic_clears_only_the_supplement() {
        let mut reports = reports::Reports::default();
        reports.extra = Some(json!({"message":"previous"}));
        reports.cache = json!(true);
        assert!(apply_diagnostic(&mut reports, None, Some(Value::Null)).unwrap());
        assert!(reports.extra.is_none());
        assert_eq!(reports.cache, true);
        assert!(apply_diagnostic(&mut reports, Some(Value::Null), Some(json!(1))).is_err());
        assert_eq!(reports.cache, true);
        assert!(!apply_diagnostic(&mut reports, Some(Value::Null), None).unwrap());
        assert_eq!(reports.cache, Value::Null);
    }
    #[test]
    fn entry_ranges_use_utf16_and_defer_alternative_entries_to_cargo() {
        let mut protocol = Protocol::new(&Server::RustAnalyzer);
        let saved = "/*🌱*/ fn main() {}";
        let mut range = |text: &str| {
            protocol.call(json!({"hook":"diagnostic","grammar":"rust","name_field":"name","saved":saved,"text":text,"uri":"file:///sample.rs"})).unwrap()["state"]["range"].take()
        };
        for replacement in ["mai", "man", "min", "ain", "启动"] {
            let text = saved.replace("main", replacement);
            let result = range(&text);
            let start = offset_at(&text, &result["start"]).unwrap();
            let end = offset_at(&text, &result["end"]).unwrap();
            assert_eq!(&text[start..end], replacement);
        }
        for alternative in [
            "fn r#main() {}",
            "#![no_main]\nfn mai() {}",
            "#![cfg_attr(windows, no_main)]\nfn mai() {}",
            "use app::start as main;",
            "include!(\"entry.rs\");",
            "make_entry!();",
        ] {
            assert!(range(alternative).is_null(), "{alternative}");
        }
    }
}
