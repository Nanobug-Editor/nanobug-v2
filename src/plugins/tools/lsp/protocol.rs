//! Each authorized language server gets a private, lazily started protocol worker.
//! Guest code can describe an LSP request, never start a process or write to an editor.
use super::*;
use crate::plugins::pipe::Worker;
use nanobug_plugin_wire::{Reply, Request as WireRequest};

pub(super) struct Protocol {
    previous: Option<String>,
    module: Option<PathBuf>,
    worker: Option<Worker>,
    next: u64,
}

impl Protocol {
    pub(super) fn new(server: &Server) -> Self {
        Self {
            previous: server.previous_adapter(),
            module: None,
            worker: None,
            next: 0,
        }
    }
    pub(super) fn bind(&mut self, module: PathBuf) {
        self.module = Some(module);
    }
    pub(super) fn adapt(&mut self, input: AdapterInput) -> Result<Value> {
        self.call(serde_json::to_value(input)?)
    }
    pub(super) fn call(&mut self, value: Value) -> Result<Value> {
        if self.worker.is_none() {
            ensure!(
                self.module.is_some() || self.previous.is_some(),
                "Missing language adapter"
            );
            self.worker = Some(Worker::start("language-adapter", None)?);
        }
        let worker = self.worker.as_ref().unwrap();
        self.next += 1;
        let id = self.next;
        worker.post(WireRequest::Adapt {
            id,
            wasm: self.module.clone(),
            previous: self.previous.clone(),
            value,
        })?;
        match worker.wait(if cfg!(debug_assertions) && id == 1 {
            // The development compiler may spend several seconds on the first cold module.
            Duration::from_secs(30)
        } else {
            Duration::from_secs(4)
        })? {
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
            .filter(|open| open.version == request.version && Instant::now() < request.deadline)
        else {
            return Ok(());
        };
        let client = self.server.client();
        if check.step == 0 {
            let items = if client.hooks.contains(&nanobug_plugin_sdk::language::adapter::Hook::Result) {
                self.protocol
                    .adapt(AdapterInput::Result { result:result.clone() })?
            } else {
                result["items"].take()
            };
            let Value::Array(mut items) = items else {
                return Ok(());
            };
            items.truncate(512);
            open.report_diagnostics(items, event);
        }
        if !client.hooks.contains(&nanobug_plugin_sdk::language::adapter::Hook::Diagnostic) {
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
        let mut output = self.protocol.adapt(AdapterInput::Diagnostic {
            uri:request.uri.clone(), state:check.state, cache:reports.cache.clone(),
            grammar: field.as_ref().map(|_|self.server.spec().language.clone()),
            name_field:field, text:first.then(||open.snapshot.text.clone()),
            saved:first.then(||reports.disk.as_deref().map(str::to_owned)).flatten(),
            result:(!first).then(||result.take()), text_nodes:None, saved_nodes:None,
        })?;
        if let Some(cache) = output.get("cache") {
            reports.cache = cache.clone();
        }
        if let Some(item) = output.get_mut("item") {
            reports.extra = item.is_object().then(|| item.take());
            reports.publish(&open.snapshot, event);
        }
        if let Some(method) = output["method"].as_str() {
            ensure!(
                check.step < 4 && client.methods.contains(method),
                "Undeclared language adapter method"
            );
            if Instant::now() >= request.deadline {
                return Ok(());
            }
            self.diagnostic_serial += 1;
            let id = format!("diagnostics-{}", self.diagnostic_serial);
            self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":output["params"]}))?;
            self.diagnostic_requests.insert(
                id,
                (
                    request,
                    Check {
                        step: check.step + 1,
                        state: output["state"].take(),
                    },
                ),
            );
        }
        Ok(())
    }
}

impl Check {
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
