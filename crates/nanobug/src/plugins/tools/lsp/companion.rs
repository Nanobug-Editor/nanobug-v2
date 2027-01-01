//! An optional second endpoint. The plugin transforms relay messages and filters commands.
use super::*;
use nanobug_plugin_sdk::profiles::Companion;
const MAX_BRIDGE_REQUESTS: usize = 24;

pub(super) struct Bridge {
    spec: Companion,
    endpoint: Endpoint,
    client: Client,
    pub(super) location: PathBuf,
    initialized: bool,
    deadline: Instant,
    next_id: u64,
    requests: BTreeMap<String, Forwarded>,
}
struct Forwarded {
    id: u64,
    deadline: Instant,
}

impl Bridge {
    pub(super) fn start(
        server: &Server,
        spec: &Companion,
        root: &Path,
        root_uri: &str,
        workspace: &Value,
        exclusions: Arc<ScanExclusions>,
    ) -> Result<Self> {
        use super::super::language::{executable, npm_entry};
        let local = root.join(&spec.entry);
        let entry = local
            .is_file()
            .then_some(local)
            .or_else(|| npm_entry(&spec.entry))
            .with_context(|| format!("Missing companion entry {}", spec.entry))?;
        let location = entry
            .ancestors()
            .nth(1 + usize::from(spec.package_levels.unwrap_or(0)))
            .context("Invalid companion entry")?
            .to_owned();
        let program = executable(&spec.executable).context("Missing companion executable")?;
        let mut command = super::super::command(&program, root);
        command.arg(entry).args(&spec.args);
        let endpoint = start_endpoint(command, server.name())?;
        let mut client = Client::new(
            server.clone(),
            endpoint.writer.clone(),
            workspace.clone(),
            Value::Null,
        );
        client.exclusions = exclusions;
        client.send(initialize(
            root_uri.to_owned(),
            workspace,
            &Value::Null,
            &Default::default(),
        ))?;
        Ok(Self {
            spec: spec.clone(),
            endpoint,
            client,
            location,
            initialized: false,
            deadline: Instant::now() + INITIALIZE_WAIT,
            next_id: 0,
            requests: BTreeMap::new(),
        })
    }

    /// The main worker waits for both servers to initialize before syncing overlays.
    pub(super) fn ready(&self) -> bool {
        self.initialized
    }

    /// Count editor requests forwarded to the secondary endpoint against the same queue cap.
    pub(super) fn pending(&self) -> usize {
        self.client.pending.len()
    }

    /// Synchronize only secondary buffers to the companion. The paired Primary service sees additional overlays too.
    pub(super) fn sync(&mut self, root: &Path, documents: &[Arc<DocumentSnapshot>]) -> Result<()> {
        self.client.sync(
            root,
            documents
                .iter()
                .filter(|doc| {
                    doc.path
                        .as_deref()
                        .and_then(|path| self.client.server.language_id(path))
                        == Some(self.spec.language.as_str())
                })
                .cloned()
                .collect(),
        )
    }

    /// Process secondary requests and return the primary worker to its edit loop after a bounded batch.
    pub(super) fn poll(&mut self, primary: &mut Client, event: &impl Fn(Event)) -> Result<()> {
        let now = Instant::now();
        self.client.expire(now, event)?;
        let expired: Vec<_> = self
            .requests
            .iter()
            .filter(|(_, request)| now >= request.deadline)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            let request = self.requests.remove(&id).expect("bridge request exists");
            primary.notify("$/cancelRequest", json!({"id": id}))?;
            self.send_result(primary, request.id, &Value::Null)?;
        }
        for _ in 0..24 {
            match self.endpoint.incoming.try_recv() {
                Ok(Ok(message))
                    if !self.initialized
                        && message["id"] == 0
                        && message.get("method").is_none() =>
                {
                    self.client
                        .initialized(&message)
                        .context("Companion server initialization")?;
                    self.initialized = true;
                }
                Ok(Ok(message)) if message["method"] == self.spec.request => {
                    self.forward_request(primary, &message["params"])?;
                }
                // Primary owns version-bound semantic diagnostics for secondary buffers.
                Ok(Ok(message)) if message["method"] == "textDocument/publishDiagnostics" => {}
                Ok(Ok(message)) => self.client.on_message(message, event)?,
                Ok(Err(error)) => return Err(error).context("Companion server stopped"),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    anyhow::bail!("Companion server output ended")
                }
            }
        }
        ensure!(
            self.initialized || now < self.deadline,
            "Companion server initialization timed out"
        );
        Ok(())
    }

    /// Route Primary's responses back to secondary or fall back to the template service for completion.
    pub(super) fn handle_primary(
        &mut self,
        primary: &mut Client,
        message: &Value,
        event: &impl Fn(Event),
    ) -> Result<bool> {
        if message.get("method").is_some() {
            return Ok(false);
        }
        if let Some(id) = message["id"].as_str()
            && let Some(request) = self.requests.remove(id)
        {
            let body = if Instant::now() < request.deadline {
                &message["result"]
            } else {
                &Value::Null
            };
            self.send_result(primary, request.id, body)?;
            return Ok(true);
        }
        let Some(id) = message["id"].as_u64() else {
            return Ok(false);
        };
        let result = &message["result"];
        let found = result
            .as_array()
            .or_else(|| result["items"].as_array())
            .is_some_and(|items| !items.is_empty());
        if !self.spec.completion_fallback || found || !self.client.completion {
            return Ok(false);
        }
        if primary.pending.get(&id).is_some_and(|query| {
            matches!(query.kind, Request::Completion)
                && primary.current(query).is_some()
                && self.client.current(query).is_some()
                && Instant::now() < query.deadline
        }) {
            let query = primary
                .pending
                .remove(&id)
                .expect("completion request exists");
            self.client.request(query, event)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn forward_request(&mut self, primary: &mut Client, params: &Value) -> Result<()> {
        let reply = primary.protocol.adapt(AdapterInput::Forward {
            params: params.clone(),
        })?;
        let Ok(Relay { id, params }) = serde_json::from_value::<Relay>(reply) else {
            return Ok(());
        };
        if self.requests.len() >= MAX_BRIDGE_REQUESTS || params.is_null() {
            return self.send_result(primary, id, &Value::Null);
        }
        self.next_id += 1;
        let request_id = format!("relay-{}", self.next_id);
        primary.send(json!({"jsonrpc":"2.0","id":request_id,"method":self.spec.primary_method,"params":params}))?;
        self.requests.insert(
            request_id,
            Forwarded {
                id,
                deadline: Instant::now() + INITIALIZE_WAIT,
            },
        );
        Ok(())
    }
    fn send_result(&self, primary: &mut Client, id: u64, result: &Value) -> Result<()> {
        let params = primary.protocol.adapt(AdapterInput::Answer {
            id,
            result: result.clone(),
        })?;
        self.client.notify(&self.spec.response, params)
    }
}
