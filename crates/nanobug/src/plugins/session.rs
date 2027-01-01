//! Editor-facing plugin session. Child processes and filesystem work stay off the UI thread.

mod engine;
mod panel_input;
pub use panel_input::checkbox_cursor_callback;
mod command_events;
mod commands;
mod delivery;
pub use command_events::{CommandNotice, CommandObserver, SaveHook, SaveRequest};
pub use commands::{CommandInvocation, CommandRequest, InstanceCommands, RegisteredCommand};
pub use engine::{FileSubscriptions, LanguageFileSubscriptions};
mod profile;
mod rules;
mod trace;
mod trust;
pub use super::pipe::PROCESS_MEMORY_LABEL;
pub use super::tools::lsp::ScanOverride;
pub use super::tools::{
    ToolOperation, ToolOperationState,
    background::{BackgroundToolPhase, BackgroundToolStatus},
};
pub use engine::config::{
    Config, ConfigEdit, ConfigScope, ConfigView, Formatting, PluginValues, Rule, SaveHookId,
    ShortcutMigration,
};
pub use engine::developer::DeveloperSettings;
pub use engine::profiles::ActiveProfile;
pub use trace::Trace;
pub use trust::{ProjectTrust, TrustChoice};

use super::{
    package::{Identity, Installed, Manifest, Module, Release},
    tools::lsp::Server,
};
use nanobug_plugin_sdk::{
    DocumentSnapshot, GridSurface, Instance, Output, Permission, PluginEvent,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

pub use profile::Options;

/// A live project with its most recent open document snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: u64,
    pub root: PathBuf,
    pub document: Option<Arc<DocumentSnapshot>>,
    pub open_documents: Vec<Arc<DocumentSnapshot>>,
}

/// An instance address assigned by the host, never supplied by plugin output.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub namespace: String,
    pub instance: Instance,
}

/// The editor's current knowledge of an installed module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Disabled,
    Checking,
    Unmatched,
    Starting,
    Ready,
    Recovering,
    Failed(String),
}

impl State {
    /// Short status for the module list and plugin details.
    pub fn label(&self) -> &str {
        match self {
            Self::Disabled => crate::i18n::text("plugin_manager.state_disabled"),
            Self::Checking => crate::i18n::text("plugin_manager.state_checking"),
            Self::Unmatched => crate::i18n::text("plugin_manager.state_unmatched"),
            Self::Starting => crate::i18n::text("plugin_manager.state_starting"),
            Self::Ready => crate::i18n::text("plugin_manager.state_ready"),
            Self::Recovering => crate::i18n::text("plugin_manager.state_recovering"),
            Self::Failed(reason) => reason,
        }
    }
}

/// Permission review is bound to the prepared bytes by its session token.
#[derive(Clone, Debug)]
pub struct InstallReview {
    pub readmes: super::package::Readmes,
    pub token: u64,
    pub manifest: Manifest,
    pub additional: BTreeSet<Permission>,
    pub additional_rule_paths: Vec<PathBuf>,
}

/// One catalog entry, loaded only at startup and on opening Marketplace.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogEntry {
    pub identity: Identity,
    pub version: semver::Version,
    #[serde(default)]
    pub description: String,
    /// Optional display-only metadata; canonical identity still selects and verifies the ZIP.
    #[serde(default)]
    pub translations: BTreeMap<String, super::package::Translation>,
    pub zip: PathBuf,
}

impl CatalogEntry {
    /// Match installed-package fallbacks for marketplace names and descriptions.
    pub fn display(&self, language: &str) -> (&str, &str) {
        let name = [language, "en"]
            .into_iter()
            .filter_map(|language| self.translations.get(language))
            .map(|text| text.name.as_str())
            .find(|text| !text.trim().is_empty())
            .unwrap_or(&self.identity.name);
        let description = [language, "en"]
            .into_iter()
            .filter_map(|language| self.translations.get(language))
            .map(|text| text.description.as_str())
            .find(|text| !text.trim().is_empty())
            .unwrap_or(&self.description);
        (name, description)
    }
}

/// One complete surface and the last host-confirmed input for its owner.
#[derive(Clone, Debug)]
pub struct Surface {
    /// New publishers carry their already accepted immutable frame to the actual paint callback.
    pub publication: Option<Arc<nanobug_ui_model::PublishedFrame>>,
    pub generation: u64,
    pub revision: u64,
    pub frame: Arc<GridSurface>,
    pub drawing: Option<Arc<super::drawing::PreparedCanvas>>,
    pub draft: String,
}

/// Short-lived host evidence for an actual input on the selected checkbox. This
/// never crosses the guest protocol or keeps an undisplayed publication alive.
pub struct DisplayedCheckbox {
    publication: Arc<nanobug_ui_model::PublishedFrame>,
    frame: Arc<GridSurface>,
}
impl Surface {
    pub fn displayed_checkbox(&self) -> Option<DisplayedCheckbox> {
        let publication = self
            .publication
            .as_ref()
            .filter(|lease| lease.is_presented())?;
        Some(DisplayedCheckbox {
            publication: publication.clone(),
            frame: self.frame.clone(),
        })
    }
}

/// Inexpensive counters collected while a plugin runtime is active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuntimeStatus {
    pub generation: u64,
    pub ready_modules: usize,
    pub pending: usize,
    pub completed: u64,
    /// Host services dispatched from plugin outputs; UI receipts do not increment this counter.
    pub service_requests: u64,
    pub errors: u64,
    pub last_ms: u64,
    pub private_bytes: Option<u64>,
    /// Prepared drawing allocations owned by the current host surfaces.
    pub canvas_bytes: usize,
    /// Exclusive serialized request capacity and queued reply size on the wire.
    pub request_bytes: usize,
    pub reply_wire_bytes: usize,
    pub peak_request_bytes: usize,
    pub peak_reply_wire_bytes: usize,
    pub last_write_wait_us: usize,
    pub last_worker_timing: Option<nanobug_plugin_wire::WorkerTiming>,
    pub last_canvas_prepare_us: Option<u64>,
}

/// Estimated model/geometry memory attributed to an open project and module.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HostScopeStatus {
    pub model_bytes: usize,
    pub drawing_bytes: usize,
    pub layout_queue_bytes: usize,
    pub shared_document_bytes: usize,
}

/// Work for the native text layout system, restricted to a live experimental module.
#[derive(Clone, Debug)]
pub struct TextMeasurement {
    pub lines: Vec<nanobug_plugin_sdk::canvas::MeasureText>,
    /// Package-font results by line index. System-font lines are measured in the native window.
    pub prepared: Arc<[Option<serde_json::Value>]>,
    pub(super) owner: Key,
    pub(super) generation: u64,
    pub(super) token: u32,
}

/// Complete host snapshot pair granted to exactly one live plugin instance.
#[derive(Clone)]
pub struct ComparisonBinding {
    pub owner: Key,
    pub generation: u64,
    pub data: Arc<crate::comparison_service::Captured>,
}

/// A one-shot native save barrier; the editor never executes or retargets the tool itself.
#[derive(Clone, Debug)]
pub struct DocumentBinding {
    pub owner: Key,
    pub generation: u64,
    pub path: PathBuf,
}

/// A one-shot native save barrier; the editor never executes or retargets the tool itself.
#[derive(Clone, Debug)]
pub struct RepositoryTool {
    pub project: u64,
    pub root: PathBuf,
    pub(super) owner: Key,
    pub(super) generation: u64,
    pub(super) token: u32,
    pub(super) tool: String,
    pub(super) args: Vec<String>,
    pub(super) stdin: String,
    pub(super) save_failure: String,
}

impl RepositoryTool {
    /// Native save authorization expires along with the original owner and its grants.
    pub fn is_current(&self, view: &View) -> bool {
        view.modules.get(&self.owner) == Some(&State::Ready)
            && view
                .runtime_status
                .get(&self.owner.namespace)
                .is_some_and(|status| status.generation == self.generation)
            && view.installed.iter().any(|record| {
                record.enabled
                    && record.release.manifest.identity().namespace() == self.owner.namespace
                    && record.grants.contains(&Permission::ChangeFiles)
                    && record.grants.contains(&Permission::RunTool)
            })
    }
}

/// One host-owned chooser or project-opening request; acknowledgments consume the captured owner.
#[derive(Clone, Debug)]
pub struct WorkspaceRequest {
    pub project: u64,
    pub request: nanobug_plugin_sdk::WorkspaceRequest,
    pub(super) owner: Key,
    pub(super) generation: u64,
    pub(super) token: u32,
}

impl WorkspaceRequest {
    /// Revocation, replacement or unloading also retires the authority to leave this project.
    pub fn is_current(&self, view: &View) -> bool {
        let opening = matches!(
            self.request,
            nanobug_plugin_sdk::WorkspaceRequest::OpenProject { .. }
        );
        self.owner.instance.project == self.project
            && view.modules.get(&self.owner) == Some(&State::Ready)
            && view
                .runtime_status
                .get(&self.owner.namespace)
                .is_some_and(|runtime| runtime.generation == self.generation)
            && view.installed.iter().any(|record| {
                record.enabled
                    && record.release.manifest.identity().namespace() == self.owner.namespace
                    && record.grants.contains(&Permission::ReadProject)
                    && (!opening || record.grants.contains(&Permission::ChangeFiles))
            })
    }
}

/// A language provider's validated result bound to one opening and revision.
#[derive(Clone)]
pub struct DocumentPresentation {
    /// Document opening and text revision.
    pub version: (u64, u64),
    /// Worker generation which produced this result.
    pub generation: u64,
    /// The validated foreground spans, fold ranges and outline entries.
    pub features: nanobug_plugin_sdk::language::DocumentFeatures,
}

/// A native file preview authorized by a live provider for one exact file snapshot.
#[derive(Clone, Debug)]
pub struct FilePreviewPresentation {
    /// Document opening and revision, including read-only placeholder documents.
    pub version: (u64, u64),
    /// Exact local path supplied to the provider; no guest-supplied paths are accepted.
    pub path: PathBuf,
    /// Worker generation that produced the validated policy.
    pub generation: u64,
    /// Approved guest surface contract for this exact document.
    pub preview: nanobug_plugin_sdk::FilePreview,
}

/// Resolve the bundled grammar that can color this file before a plugin or language server replies.
pub fn builtin_syntax_grammar(
    path: Option<&std::path::Path>,
    filetype: Option<&str>,
) -> Option<&'static str> {
    let extension = filetype.or_else(|| path?.extension()?.to_str())?;
    crate::syntax::registry::early(extension)
}

/// Additional highlighting tied to the exact file and revision that was analyzed.
#[derive(Clone)]
pub struct DocumentSyntax {
    /// Bundled grammar for lexical captures; plugin-provided spans carry no grammar.
    pub grammar: Option<&'static str>,
    pub version: (u64, u64),
    pub path: PathBuf,
    pub highlights: Vec<nanobug_plugin_sdk::language::Highlight>,
}

/// Distinguish temporary preview queue pressure from a failed provider invocation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PreviewSyntaxError {
    /// A bounded host or worker queue is full; retry the same snapshot after backoff.
    Busy,
    /// The provider or syntax worker failed; callers may cap retries for this snapshot.
    Failed(String),
}

impl std::fmt::Display for PreviewSyntaxError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => formatter.write_str("Preview syntax worker is busy"),
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for PreviewSyntaxError {}

/// Live diagnostics for a named or unsaved buffer at a specific revision.
#[derive(Clone)]
pub struct DocumentDiagnostics {
    /// Source opening and text revision supplied to the provider.
    pub version: (u64, u64),
    /// File identity, because a rename may leave the editor revision unchanged.
    pub path: Option<PathBuf>,
    /// Validated UTF-8 byte ranges, including point diagnostics.
    pub diagnostics: Vec<nanobug_plugin_sdk::Diagnostic>,
}

/// The native language server's lifecycle, independent of its plugin module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageServerPhase {
    /// The server is being launched or its LSP handshake is pending.
    Starting,
    /// The server reports that it is loading or indexing the project.
    Indexing,
    /// Server initialization and any reported initial indexing are complete.
    Ready,
    /// The native server could not start or its transport failed.
    Failed,
}

/// A language server associated with the current document or its open project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageServerStatus {
    /// Opening identity and path of the selected file. A project startup has no document.
    pub document: Option<(u64, PathBuf)>,
    /// Display name of the server that owns the status.
    pub name: String,
    /// Latest lifecycle phase reported by that server session.
    pub phase: LanguageServerPhase,
}

/// An editor request that changes a native language server's lifetime in one Session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LanguageServerOperation {
    /// Permit ordinary attachment and start the service when it is authorized and eligible.
    Enable,
    /// Stop the service and suppress automatic attachment for this Session.
    Disable,
    /// Stop the current instance until a new explicit request to start it.
    Stop,
    /// Wait for the current instance to stop, then attach a replacement.
    Restart,
}

/// Server selection captured from the editor before dispatching an asynchronous operation.
#[derive(Clone, Debug)]
pub struct LanguageServerTarget {
    /// Owning Session identity.
    pub project: u64,
    /// Originating document opening and physical path, if there is a file.
    pub document: Option<(u64, PathBuf)>,
    /// Exact plugin ID, plugin/module ID, or unique server name when explicitly supplied.
    pub name: Option<String>,
}

/// A declared native server and its stable host address from one installed manifest.
struct LanguageServerConfig<'a> {
    key: Key,
    plugin: &'a str,
    module: &'a Module,
    server: Server,
}

impl LanguageServerConfig<'_> {
    /// Resolve the short and qualified plugin names prior to trying a server executable name.
    fn matches_config(&self, selector: &str) -> bool {
        selector == self.plugin
            || selector.split_once('/').is_some_and(|(plugin, module)| {
                (plugin == self.plugin || plugin == self.key.namespace) && module == self.module.id
            })
    }
}

/// Read the current declaration or the archived boolean selector.
fn declared_server(module: &Module) -> Option<Server> {
    module
        .language_server
        .clone()
        .or_else(|| module.legacy_server.then(Server::original))
}

/// Enumerate the native language server declarations available in `project`.
fn language_server_configs<'a>(
    records: impl IntoIterator<Item = &'a Installed>,
    project: u64,
) -> Vec<LanguageServerConfig<'a>> {
    records
        .into_iter()
        .filter(|record| record.enabled)
        .flat_map(|record| {
            let manifest = &record.release.manifest;
            let namespace = manifest.identity().namespace();
            manifest.modules.iter().filter_map(move |module| {
                Some(LanguageServerConfig {
                    key: Key {
                        namespace: namespace.clone(),
                        instance: Instance {
                            project,
                            module: module.id.clone(),
                        },
                    },
                    plugin: &manifest.id,
                    module,
                    server: declared_server(module)?,
                })
            })
        })
        .collect()
}

/// An authorized user operation kept outside coalesced scene declarations until acknowledged.
#[derive(Clone)]
pub struct OpenFileIntent {
    pub key: Key,
    pub generation: u64,
    /// Only this publication may be dismissed when navigation finishes.
    pub surface_revision: Option<u64>,
    /// Host invocation identity; never a guest-selected acknowledgement token.
    pub token: u64,
    pub path: PathBuf,
}

/// Read-only state published as a whole. The native renderer never waits for a reply.
#[derive(Clone, Default)]
pub struct View {
    pub command_instances: Arc<BTreeMap<Key, Arc<InstanceCommands>>>,
    /// Authenticated command requests are removed only by a one-shot response or revocation.
    pub command_requests: BTreeMap<u64, Arc<CommandRequest>>,
    /// Live name decorations, scoped to their provider and project. No paths are opened here.
    pub file_statuses: BTreeMap<
        Key,
        Arc<std::collections::HashMap<PathBuf, nanobug_plugin_sdk::panel::FileStatus>>,
    >,
    /// Immutable large comparison data never serialized through the plugin runtime.
    pub comparison_bindings: BTreeMap<u64, ComparisonBinding>,
    /// Generation-bound file grants; guest text can never replace a bound shared document.
    pub document_bindings: BTreeMap<u64, DocumentBinding>,
    /// Bounded ordered user operations, consumed separately from replaceable view state.
    pub open_files: Vec<OpenFileIntent>,
    pub language_file_subscriptions: BTreeMap<Key, LanguageFileSubscriptions>,
    /// Explicit disk interests of live opted-in instances, fenced by runtime and replacement.
    pub file_subscriptions: BTreeMap<Key, FileSubscriptions>,
    /// The installed registry has been read, including an authoritative empty installation.
    pub installations_loaded: bool,
    pub development: bool,
    pub developer_settings: BTreeMap<String, DeveloperSettings>,
    pub core_only: bool,
    pub startup_pending: bool,
    pub installed: Arc<Vec<Installed>>,
    pub catalog: Arc<Vec<CatalogEntry>>,
    pub retained: Arc<BTreeMap<String, Release>>,
    pub credential_owners: BTreeSet<String>,
    /// Authentication rejected the most recently read saved slot for this live module.
    pub credential_errors: BTreeMap<Key, BTreeSet<String>>,
    pub project_execution: BTreeMap<u64, bool>,
    /// Shared project decisions and inherited directory scope for the native trust window.
    pub project_trust: BTreeMap<u64, ProjectTrust>,
    /// First execution needs one shared user decision; retained until chosen or project closed.
    pub trust_requests: BTreeSet<u64>,
    pub background_tools: BTreeMap<Key, BTreeMap<String, BackgroundToolStatus>>,
    /// The latest explicitly opened operation history, keyed by plugin identity.
    pub tool_operations: Option<(String, Vec<ToolOperation>)>,
    pub file_operations: Option<(String, Vec<super::file_operations::FileOperationReceipt>)>,
    /// Host-only destination for the editor's file-operation receipts.
    pub operation_root: Option<PathBuf>,
    /// Directory of the last archive chosen in this plugin profile's local ZIP picker.
    pub local_zip_directory: Option<PathBuf>,
    pub modules: BTreeMap<Key, State>,
    /// Status from a fresh activation check when an earlier valid match is still in use.
    pub rule_warnings: BTreeMap<Key, String>,
    /// Reasons a live module rejected its saved settings.
    pub settings_errors: BTreeMap<Key, String>,
    pub surfaces: BTreeMap<Key, Surface>,
    /// The latest valid presentation of the current document from each provider.
    pub document_presentations: BTreeMap<Key, Arc<DocumentPresentation>>,
    /// Read-only row labels owned by one live plugin generation and an exact open document.
    pub document_annotations:
        BTreeMap<(Key, u64), (u64, Arc<nanobug_plugin_sdk::panel::DocumentAnnotations>)>,
    /// Read-only surface capabilities, scoped to a live module and project generation.
    pub preview_providers: BTreeMap<Key, Arc<super::preview::SurfaceProvider>>,
    /// Preview policies for all open files, indexed by provider and document opening.
    pub file_previews: BTreeMap<(Key, u64), Arc<FilePreviewPresentation>>,
    /// Lexical results for visible documents, indexed by project scope and opening.
    pub builtin_syntax: BTreeMap<(u64, u64), Arc<DocumentSyntax>>,
    /// Revision-matched semantic roles and modifiers from authorized language servers.
    pub semantic_syntax: BTreeMap<Key, Arc<DocumentSyntax>>,
    /// Native server diagnostics indexed by module and document opening.
    pub document_diagnostics: BTreeMap<(Key, u64), Arc<DocumentDiagnostics>>,
    /// Guest Diagnose replies for documents awaiting, or without, a native result.
    pub guest_diagnostics: BTreeMap<(Key, u64), Arc<DocumentDiagnostics>>,
    /// Language server for each selected document, or a server started for the project.
    pub language_servers: BTreeMap<u64, LanguageServerStatus>,
    /// Servers still starting or indexing for the first time in this process generation.
    /// Later background indexing updates the live phase without reopening the loading hint.
    pub language_server_loading: BTreeMap<Key, LanguageServerStatus>,
    /// Effective profile of each active profiled document, indexed by project opening.
    pub active_profiles: BTreeMap<u64, ActiveProfile>,
    /// Registered profile contributions keyed by package ID.
    pub profile_definitions: BTreeMap<String, Arc<nanobug_plugin_sdk::profiles::Profiles>>,
    /// Latest language-server startup or transport failure for each interested module.
    pub analyzer_errors: BTreeMap<Key, String>,
    pub workers: BTreeMap<String, u32>,
    pub runtime_status: BTreeMap<String, RuntimeStatus>,
    pub host_resources: BTreeMap<Key, HostScopeStatus>,
    /// Allocations referenced by several scopes are counted here once.
    pub shared_plugin_resources: usize,
    pub sampling: BTreeSet<String>,
    pub text_measurements: BTreeMap<u64, TextMeasurement>,
    pub repository_tools: BTreeMap<u64, RepositoryTool>,
    pub workspace_requests: BTreeMap<u64, WorkspaceRequest>,
    pub logs: BTreeMap<String, Vec<String>>,
    pub review: Option<InstallReview>,
    pub message: String,
    pub installing: bool,
    /// Identifies the cancellable inspection, build, or staged change shown in the manager.
    pub installation_id: u64,
    pub waiting_for_operations: bool,
    pub draft_pending: bool,
    pub configurations: Arc<BTreeMap<ConfigScope, ConfigView>>,
}

impl View {
    /// Match a path even after deletion, without canonicalization or disk access during paint.
    pub fn file_status(
        &self,
        project: u64,
        path: &std::path::Path,
    ) -> Option<nanobug_plugin_sdk::panel::FileStatus> {
        self.file_statuses
            .iter()
            .filter(|(key, _)| key.instance.project == project)
            .find_map(|(_, values)| values.get(path).copied())
    }

    /// List unambiguous native language-server selectors in `project` for command completion.
    pub fn language_server_targets(&self, project: u64) -> impl Iterator<Item = String> {
        let configs = language_server_configs(self.installed.iter(), project);
        let mut names: BTreeMap<String, usize> = BTreeMap::new();
        for config in configs {
            for name in BTreeSet::from([
                config.plugin.to_owned(),
                format!("{}/{}", config.plugin, config.module.id),
                config.server.name().to_owned(),
            ]) {
                *names.entry(name).or_default() += 1;
            }
        }
        names
            .into_iter()
            .filter_map(|(name, count)| (count == 1).then_some(name))
    }
}

/// An accepted native panel publication produced by this specific invocation.
#[derive(Clone, Debug)]
pub struct PanelPublication {
    pub generation: u64,
    pub revision: u64,
    pub id: String,
}

/// Result and exact input version of an explicit editor request.
#[derive(Debug)]
pub struct CallResult {
    pub generation: u64,
    pub version: Option<(u64, u64)>,
    pub output: Output,
    pub panel: Option<PanelPublication>,
}

/// One archive's outcome in a directly requested installation batch, in input order.
#[derive(Debug)]
pub struct ZipInstallResult {
    /// The caller's archive path; direct installs do not change the file picker's location.
    pub path: PathBuf,
    /// The committed record, or an error that leaves that archive's previous release intact.
    pub result: Result<Installed, String>,
}

/// Bound one direct request before its archive paths enter the supervisor queue.
const MAX_INSTALL_ZIPS: usize = 256;

/// Immutable host source with bounded viewport ranges; no full text is copied through plugin IPC.
#[derive(Clone)]
pub struct SnapshotSyntax {
    pub source: Arc<crate::document::DocumentContent>,
    pub path: Option<PathBuf>,
    pub opening: u64,
    pub filetype: Option<String>,
    pub ranges: Vec<std::ops::Range<usize>>,
}

/// The user can remove retained settings, credentials, or both after uninstall.
#[derive(Clone, Eq, PartialEq)]
pub struct CleanupTarget {
    pub namespace: String,
    pub digest: String,
    pub local: bool,
    pub credentials: bool,
}

/// A protected value belongs only to the release that showed this slot for review.
#[derive(Clone, Eq, PartialEq)]
pub struct CredentialTarget {
    pub namespace: String,
    pub digest: String,
    pub slot: String,
}

impl CredentialTarget {
    pub fn allows(&self, record: &Installed) -> bool {
        record.release.digest == self.digest
            && record.release.manifest.identity().namespace() == self.namespace
            && record.allows_credential(&self.slot)
    }
}

/// The release and draft whose values were displayed while editing a setting.
#[derive(Clone, PartialEq, Eq)]
pub struct ConfigTarget {
    pub namespace: String,
    pub digest: String,
    pub scope: ConfigScope,
    pub revision: u64,
}

/// Shared contract for local and interactive package changes. Each entry owns
/// its permission. The UI still reviews a staged release before approving it.
pub fn package_command(id: &str, title: &str) -> crate::commands::Definition {
    use crate::commands::{Definition, History, OriginKind, Risk, TargetKind};

    Definition::new(title, TargetKind::Global)
        .permission(id)
        .sources([OriginKind::User])
        .risk(Risk::Medium)
        .history(History::Irreversible)
}

/// An operation targeted at the release displayed when the user made the request.
pub enum PackageOperation {
    CancelPending(u64),
    RetrySettings {
        key: Key,
        generation: u64,
    },
    RetryTool {
        key: Key,
        digest: String,
        tool: String,
    },
    ResumePlugins,
    Reinstall {
        namespace: String,
        digest: String,
    },
    ReloadDevelopment {
        namespace: String,
        digest: String,
    },
    CleanLocalData(CleanupTarget),
    SampleRuntime {
        namespace: String,
        generation: u64,
        enabled: bool,
    },
    ReviewOperations {
        namespace: String,
        digest: String,
        retained: bool,
    },
    ResolveConfig(ConfigTarget, bool),
    BuildDevelopment(ConfigTarget, DeveloperSettings),
    DeveloperSettings {
        target: ConfigTarget,
        original: DeveloperSettings,
        settings: DeveloperSettings,
    },
    DeleteCredential(CredentialTarget),
    EditConfig(ConfigTarget, Box<ConfigEdit>),
    ApplyConfig(ConfigTarget),
    SetEnabled {
        namespace: String,
        digest: String,
        enabled: bool,
    },
    Retry {
        namespace: String,
        digest: String,
    },
    Remove {
        namespace: String,
        digest: String,
    },
    InspectZip(PathBuf),
    InspectDevelopment(PathBuf),
    InspectCatalog(CatalogEntry),
    Approve(u64),
    Cancel(u64),
}

/// A manager operation can complete in the same publication as unrelated session activity.
/// Keep the original message with its own result until the UI consumes the receipt.
pub struct PackageReceipt {
    pub result: crate::commands::CommandResult<()>,
    pub message: Option<String>,
}

impl From<crate::commands::CommandResult<()>> for PackageReceipt {
    fn from(result: crate::commands::CommandResult<()>) -> Self {
        Self {
            result,
            message: None,
        }
    }
}

pub(crate) type PackageReply = async_channel::Sender<PackageReceipt>;

pub struct PackageRequest {
    pub operation: PackageOperation,
    pub cancellation: crate::commands::Cancellation,
    pub reply: PackageReply,
}

/// A publication can update the host's document, but cannot create a user gesture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PanelOrigin {
    UserInput,
    Publication,
}

/// User and editor events queued on the supervisor.
pub enum Action {
    CommandCompleted(Box<CommandNotice>),
    BeforeSave(Box<SaveRequest>),
    /// A registry action bound to the exact installation, project and running module.
    InvokeCommand(Box<CommandInvocation>),
    CommandResult(u64, crate::commands::CommandResult<serde_json::Value>),
    /// Highlight a host-owned large snapshot; receiver lifetime cancels obsolete viewport jobs.
    HighlightSnapshot {
        request: SnapshotSyntax,
        reply: async_channel::Sender<nanobug_plugin_sdk::syntax::SyntaxResponse>,
    },
    OpenFileHandled {
        key: Key,
        generation: u64,
        token: u64,
    },
    LanguageFilesChanged {
        key: Key,
        server: u64,
        revision: u64,
        changes: Vec<crate::filesystem::changes::ScopeChange>,
    },
    /// Confirmed disk invalidations; a late batch cannot cross instance/subscription lifetimes.
    FilesChanged {
        key: Key,
        generation: u64,
        revision: u64,
        root: PathBuf,
        batch: nanobug_plugin_sdk::files::Batch,
    },
    /// Highlight caller-owned text with installed or built-in providers, even without a project.
    HighlightSyntax {
        context: crate::view::ViewContext,
        project: Option<u64>,
        request: nanobug_plugin_sdk::syntax::SyntaxRequest,
        reply: async_channel::Sender<nanobug_plugin_sdk::syntax::SyntaxResponse>,
    },
    /// Highlight one transient pane snapshot without activating project language modules.
    HighlightPreview {
        project: u64,
        document: DocumentSnapshot,
        reply: async_channel::Sender<Result<Option<DocumentSyntax>, PreviewSyntaxError>>,
    },
    /// Capture installed manifests and committed configuration even before the first native frame update.
    SettingsCatalog {
        project: Option<u64>,
        reply: async_channel::Sender<Result<SettingsCatalog, String>>,
    },
    /// Commit one settings page with acknowledgement from the owning supervisor.
    WriteSettings(
        SettingsWrite,
        async_channel::Sender<Result<SettingsWrite, String>>,
    ),
    /// Apply a native language-server operation within an existing plugin Session.
    ControlLanguageServer {
        operation: LanguageServerOperation,
        target: LanguageServerTarget,
        /// Number of selected services once the engine accepts or completes the transition.
        reply: async_channel::Sender<Result<usize, String>>,
    },
    /// Read the named node ranges of an editor-owned document through the shared syntax worker.
    SyntaxNodes {
        language: String,
        document: DocumentSnapshot,
        reply: async_channel::Sender<Result<Vec<Range<usize>>, String>>,
    },
    ManagePackage(Box<PackageRequest>),
    InspectZip(PathBuf),
    /// Install explicitly approved local archives without opening the picker or review UI.
    InstallZips {
        /// Archives to process sequentially, continuing after individual failures.
        paths: Vec<PathBuf>,
        /// One ordered receipt for every requested archive after the batch finishes.
        reply: async_channel::Sender<Vec<ZipInstallResult>>,
    },
    /// Remember the directory of the archive selected in the local picker and inspect it.
    InspectChosenZip(PathBuf),
    InspectDevelopment(PathBuf),
    SetDeveloperSettings(String, DeveloperSettings),
    BuildDevelopment(String),
    InspectCatalog(CatalogEntry),
    Approve(u64),
    CancelInstall,
    OpenMarketplace,
    BeginFileWrite {
        owner: Key,
        digest: String,
        generation: u64,
        ended: async_channel::Receiver<()>,
        reply: async_channel::Sender<Result<(), String>>,
    },
    Retry(String),
    RetrySettings(Key),
    SampleRuntime(String, bool),
    TextMeasured(u64, serde_json::Value),
    RepositorySaved(u64, Result<(), String>),
    WorkspaceResult(u64, Result<serde_json::Value, String>),
    SetProjectExecution(u64, bool),
    /// Request the initial trust decision for an open project without repeating a saved refusal.
    RequestProjectTrust(u64),
    /// Persist an explicit user `choice` for `project`; acknowledge durable success or failure.
    SetProjectTrust {
        project: u64,
        choice: TrustChoice,
        reply: async_channel::Sender<Result<(), String>>,
    },
    /// A user decision bound to the exact root and authority displayed by the trust window.
    ConfirmProjectTrust {
        project: u64,
        expected: Box<ProjectTrust>,
        choice: TrustChoice,
        reply: async_channel::Sender<Result<ProjectTrust, String>>,
    },
    /// Save or clear the preferred language profile for one project root.
    SetProjectProfile {
        owner: String,
        /// Open project scope to resolve to a profile-local preference file.
        project: u64,
        /// Manifest ID, or no value for automatic selection.
        profile: Option<String>,
        /// Reports whether the preference reached disk.
        reply: async_channel::Sender<Result<(), String>>,
    },
    RetryBackgroundTool(Key, String),
    ReviewToolOperations(String),
    SetEnabled(String, bool),
    Uninstall(String),
    CleanLocalData {
        namespace: String,
        local: bool,
        credentials: bool,
    },
    SetDraft(Key, String),
    /// Wait for confirmed native work and dispatched commands in the closing scope.
    DrainForClose {
        project: Option<u64>,
        reply: async_channel::Sender<Result<(), String>>,
    },
    FlushDrafts {
        project: u64,
        reply: async_channel::Sender<Result<(), String>>,
    },
    FlushForExit(async_channel::Sender<Result<(), String>>),
    ResumePlugins,
    ExportDrafts {
        path: PathBuf,
        project: Option<u64>,
        reply: async_channel::Sender<Result<(), String>>,
    },
    DiscardDrafts(Option<u64>, async_channel::Sender<Result<(), String>>),
    Resize(Key, nanobug_plugin_sdk::canvas::Viewport),
    SurfaceAction {
        key: Key,
        generation: u64,
        revision: u64,
        action: String,
        argument: serde_json::Value,
    },
    /// A declared native-pane callback bound to its current surface and content revisions.
    PanelAction {
        origin: PanelOrigin,
        key: Key,
        generation: u64,
        surface_revision: u64,
        panel_id: String,
        panel_revision: u64,
        /// Exact host-displayed legacy menu, allowing unchanged targets across paint revisions.
        menu: Option<nanobug_plugin_sdk::panel::Menu>,
        /// Only the native input owner may witness a focused checkbox event.
        checkbox: Option<DisplayedCheckbox>,
        pane: String,
        action: String,
        argument: serde_json::Value,
    },
    /// A registered callback from a particular displayed Canvas and viewport.
    CanvasAction {
        key: Key,
        generation: u64,
        revision: u64,
        viewport: u64,
        kind: nanobug_plugin_sdk::canvas::EventKind,
        action: String,
        argument: serde_json::Value,
    },
    StageConfig(ConfigScope, Config),
    EditConfig(ConfigScope, ConfigEdit),
    ApplyConfig(ConfigScope),
    ResolveConfig(ConfigScope, u64, bool),
    SetCredential {
        target: CredentialTarget,
        value: zeroize::Zeroizing<String>,
        reply: async_channel::Sender<Result<(), String>>,
    },
    DeleteCredential {
        namespace: String,
        slot: Option<String>,
    },
    /// Host-owned snapshot for a save or manual format, independent of later focus.
    FormatDocument {
        key: Key,
        event: PluginEvent,
        snapshot: Arc<DocumentSnapshot>,
        reply: async_channel::Sender<Result<CallResult, String>>,
        timeout: Duration,
    },
    Invoke {
        key: Key,
        event: PluginEvent,
        reply: Option<async_channel::Sender<Result<CallResult, String>>>,
        timeout: Duration,
    },
}

/// Committed data from the supervisor used to populate the native settings tree.
pub struct SettingsCatalog {
    pub installed: Arc<Vec<Installed>>,
    pub scopes: BTreeMap<ConfigScope, Config>,
    /// Project-specific manual scan lists; a malformed plugin file leaves other pages usable.
    pub scans: BTreeMap<String, Result<ScanOverride, String>>,
    /// Verified package rule templates, indexed by namespace and module ID.
    pub rule_sources: BTreeMap<String, BTreeMap<String, Result<String, String>>>,
}

/// A module rule replacement with the previous value required for conflict detection.
pub struct RulePatch {
    /// Declared module whose activation rule is being edited.
    pub module: String,
    /// Value observed when the page was opened; absence means inheritance.
    pub before: Option<Rule>,
    /// Replacement override; absence restores inheritance.
    pub after: Option<Rule>,
}

/// A single manifest field, including its older names for lossless rollback.
pub struct SettingPatch {
    pub id: String,
    pub before: BTreeMap<String, serde_json::Value>,
    pub after: BTreeMap<String, serde_json::Value>,
    /// Restore storage captured before this edit, including an older release's incompatible type.
    pub restore_snapshot: bool,
}

/// Typed and scope-bound mutations supported by the settings dialog.
pub enum SettingsWrite {
    /// Replace selected activation rules within one shared project or global scope.
    Rules {
        namespace: String,
        digest: String,
        scope: ConfigScope,
        owner_was_absent: bool,
        fields: Vec<RulePatch>,
    },
    Enabled {
        namespace: String,
        digest: String,
        before: bool,
        after: bool,
    },
    Manifest {
        namespace: String,
        digest: String,
        scope: ConfigScope,
        owner_was_absent: bool,
        fields: Vec<SettingPatch>,
    },
    Scan {
        namespace: String,
        digest: String,
        project: u64,
        before: ScanOverride,
        after: ScanOverride,
    },
}

/// Explicit file types indexed by project ID and document opening.
pub type DocumentFiletypes = BTreeMap<(u64, u64), String>;

/// Last successful write per project and document opening, independent of the text revision.
pub type DocumentSaves = BTreeMap<(u64, u64), u64>;

type Projects = (
    Option<u64>,
    Vec<Project>,
    BTreeMap<u64, String>,
    DocumentFiletypes,
    Vec<Arc<DocumentSnapshot>>,
    DocumentSaves,
);
type SharedProjects = Arc<Mutex<Arc<Projects>>>;
type SharedView = Arc<Mutex<Arc<View>>>;
type SharedDrafts = Arc<Mutex<BTreeMap<Key, String>>>;

/// A list selection and its immediate keyboard action are submitted in order.
/// A worker reply must not be applied in between the two input callbacks.
struct Delivery {
    selection: Option<Box<Action>>,
    action: Action,
    /// An unopened runtime has no generation yet. Its initial layout remains distinct
    /// from snapshots delivered after startup or after a worker replacement.
    layout_generation: Option<u64>,
}

impl From<Action> for Delivery {
    fn from(action: Action) -> Self {
        Self {
            selection: None,
            action,
            layout_generation: None,
        }
    }
}

/// Handles share the supervisor's FIFO. Dropping the last handle disconnects its workers.
#[derive(Clone)]
pub struct Session {
    /// Resolve the same profile if a file is opened before the first supervisor publication.
    preview_options: Options,
    actions: Arc<delivery::Sender>,
    projects: SharedProjects,
    view: SharedView,
    drafts: SharedDrafts,
    wake: std::thread::Thread,
}

impl Session {
    /// Shared large-source syntax lane. Callers validate version/ranges before presenting the reply.
    pub fn highlight_snapshot(
        &self,
        request: SnapshotSyntax,
        reply: async_channel::Sender<nanobug_plugin_sdk::syntax::SyntaxResponse>,
    ) -> anyhow::Result<()> {
        use nanobug_plugin_sdk::syntax::{SyntaxResponse, SyntaxStatus};
        let doc = DocumentSnapshot {
            path: None,
            opening: request.opening,
            revision: request.source.revision,
            text: String::new(),
        };
        let busy = SyntaxResponse::empty(&doc, SyntaxStatus::Busy);
        let on_busy = reply.clone();
        match self
            .actions
            .try_send(Action::HighlightSnapshot { request, reply }.into())
        {
            Ok(()) => self.wake.unpark(),
            Err(mpsc::TrySendError::Full(_)) => {
                let _ = on_busy.try_send(busy);
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                anyhow::bail!("Plugin manager is unavailable")
            }
        }
        Ok(())
    }
    /// Highlight caller-owned source without attaching files or starting language servers.
    /// `project` only selects settings; `None` uses global settings. Dropping `reply`'s receiver
    /// cancels queued work. Results carry the supplied version and must be checked by the caller.
    pub fn highlight_syntax(
        &self,
        project: Option<u64>,
        request: nanobug_plugin_sdk::syntax::SyntaxRequest,
        reply: async_channel::Sender<nanobug_plugin_sdk::syntax::SyntaxResponse>,
    ) -> anyhow::Result<()> {
        self.highlight_syntax_in(crate::view::ViewContext::Preview, project, request, reply)
    }

    /// Select providers for the host-owned view without exposing a context override to guests.
    pub fn highlight_syntax_in(
        &self,
        context: crate::view::ViewContext,
        project: Option<u64>,
        request: nanobug_plugin_sdk::syntax::SyntaxRequest,
        reply: async_channel::Sender<nanobug_plugin_sdk::syntax::SyntaxResponse>,
    ) -> anyhow::Result<()> {
        use nanobug_plugin_sdk::syntax::{SyntaxResponse, SyntaxStatus};
        let busy = SyntaxResponse::empty(&request.document, SyntaxStatus::Busy);
        let on_busy = reply.clone();
        match self.actions.try_send(
            Action::HighlightSyntax {
                context,
                project,
                request,
                reply,
            }
            .into(),
        ) {
            Ok(()) => self.wake.unpark(),
            Err(mpsc::TrySendError::Full(_)) => {
                let _ = on_busy.try_send(busy);
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                anyhow::bail!("Plugin manager is unavailable")
            }
        }
        Ok(())
    }
    /// Install the explicitly requested `paths`, returning ordered per-archive receipts.
    /// Calling this approves each specified ZIP's declared permissions and external rule paths;
    /// project execution permission remains separate. Failures do not stop later archives.
    /// Empty or oversized batches and a full/disconnected action queue fail before submission.
    pub fn install_zips(
        &self,
        paths: Vec<PathBuf>,
    ) -> anyhow::Result<async_channel::Receiver<Vec<ZipInstallResult>>> {
        anyhow::ensure!(
            !paths.is_empty() && paths.len() <= MAX_INSTALL_ZIPS,
            "Specify between 1 and {MAX_INSTALL_ZIPS} plugin ZIP files"
        );
        let (reply, results) = async_channel::bounded(1);
        self.send(Action::InstallZips { paths, reply })?;
        Ok(results)
    }

    /// Check whether `path` has an installed, enabled and authorized native preview provider.
    /// Module readiness and project activation are intentionally not prerequisites for opening.
    pub fn can_preview_file(&self, path: &std::path::Path) -> anyhow::Result<bool> {
        crate::plugins::preview::can_preview_with_view(&self.preview_options, &self.view(), path)
    }

    /// Ask installed document providers for lexical colors without attaching a language server.
    /// The caller owns snapshot identity and discards replies after its pane or provider changes.
    pub fn highlight_preview(
        &self,
        project: u64,
        document: DocumentSnapshot,
        reply: async_channel::Sender<Result<Option<DocumentSyntax>, PreviewSyntaxError>>,
    ) -> anyhow::Result<()> {
        let on_busy = reply.clone();
        let action = Action::HighlightPreview {
            project,
            document,
            reply,
        };
        match self.actions.try_send(action.into()) {
            Ok(()) => self.wake.unpark(),
            Err(mpsc::TrySendError::Full(_)) => {
                // Queue pressure at either dispatch layer must not spend a provider-failure retry.
                let _ = on_busy.try_send(Err(PreviewSyntaxError::Busy));
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                anyhow::bail!("Plugin manager is unavailable");
            }
        }
        Ok(())
    }
    /// Dispatch the native server `operation` and return its asynchronous acknowledgement.
    pub fn control_language_server(
        &self,
        operation: LanguageServerOperation,
        target: LanguageServerTarget,
    ) -> anyhow::Result<async_channel::Receiver<Result<usize, String>>> {
        let (reply, result) = async_channel::bounded(1);
        self.send(Action::ControlLanguageServer {
            operation,
            target,
            reply,
        })?;
        Ok(result)
    }

    /// Ask the shared Tree-sitter worker for the named ranges in `document`'s `language`.
    pub fn syntax_nodes(
        &self,
        language: impl Into<String>,
        document: DocumentSnapshot,
    ) -> anyhow::Result<async_channel::Receiver<Result<Vec<Range<usize>>, String>>> {
        let (reply, result) = async_channel::bounded(1);
        self.send(Action::SyntaxNodes {
            language: language.into(),
            document,
            reply,
        })?;
        Ok(result)
    }

    /// Start the supervisor for a native or headless caller; its startup thread owns all I/O.
    pub fn start(options: Options) -> (Self, async_channel::Receiver<()>) {
        let preview_options = options.clone();
        let (actions, requests) = delivery::channel();
        let (notify, updates) = async_channel::bounded(1);
        let projects = SharedProjects::default();
        let view = SharedView::default();
        let drafts = SharedDrafts::default();
        let worker_projects = Arc::clone(&projects);
        let worker_view = Arc::clone(&view);
        let worker_drafts = Arc::clone(&drafts);
        let supervisor = std::thread::spawn(move || {
            let enabled = options.enabled;
            match options.store() {
                Ok(store) => engine::run(
                    store,
                    enabled,
                    requests,
                    worker_projects,
                    worker_view,
                    notify,
                    worker_drafts,
                ),
                Err(error) => {
                    *worker_view.lock().unwrap() = Arc::new(View {
                        message: format!("{error:#}"),
                        ..View::default()
                    });
                    let _ = notify.try_send(());
                }
            }
        });
        (
            Self {
                preview_options,
                actions,
                projects,
                view,
                drafts,
                wake: supervisor.thread().clone(),
            },
            updates,
        )
    }

    /// Replace the latest project state. Transient typing updates never build up in a queue.
    pub fn projects(&self, active: Option<u64>, projects: Vec<Project>) {
        self.projects_with_profiles(active, projects, BTreeMap::new());
    }

    /// Publish project snapshots and the active buffer's profile override for each project.
    pub fn projects_with_profiles(
        &self,
        active: Option<u64>,
        projects: Vec<Project>,
        profiles: BTreeMap<u64, String>,
    ) {
        self.projects_with_languages(active, projects, profiles, DocumentFiletypes::new());
    }

    /// Publish `projects` with language `profiles` and per-opening explicit `filetypes`.
    pub fn projects_with_languages(
        &self,
        active: Option<u64>,
        projects: Vec<Project>,
        profiles: BTreeMap<u64, String>,
        filetypes: DocumentFiletypes,
    ) {
        self.projects_with_visible_syntax(active, projects, profiles, filetypes, Vec::new());
    }

    /// Publish the open projects and the active tabpage's additional lexical-only snapshots.
    pub fn projects_with_visible_syntax(
        &self,
        active: Option<u64>,
        projects: Vec<Project>,
        profiles: BTreeMap<u64, String>,
        filetypes: DocumentFiletypes,
        visible_syntax: Vec<Arc<DocumentSnapshot>>,
    ) {
        self.sync_documents(
            active,
            projects,
            profiles,
            filetypes,
            visible_syntax,
            DocumentSaves::new(),
        );
    }

    /// Coalesce editor overlays and their last successful saves in the same publication.
    pub fn sync_documents(
        &self,
        active: Option<u64>,
        projects: Vec<Project>,
        profiles: BTreeMap<u64, String>,
        filetypes: DocumentFiletypes,
        visible_syntax: Vec<Arc<DocumentSnapshot>>,
        saves: DocumentSaves,
    ) {
        *self.projects.lock().unwrap() =
            Arc::new((active, projects, profiles, filetypes, visible_syntax, saves));
        self.wake.unpark();
    }

    /// Read the latest static and runtime state without a worker round trip.
    pub fn view(&self) -> Arc<View> {
        Arc::clone(&self.view.lock().unwrap())
    }

    /// Coalesce host-confirmed input separately from optional worker calls.
    pub fn draft(&self, key: Key, value: String) {
        self.drafts.lock().unwrap().insert(key, value);
        self.wake.unpark();
    }

    /// Return an asynchronous acknowledgement before the caller closes this scope.
    pub fn drain_for_close(
        &self,
        project: Option<u64>,
    ) -> anyhow::Result<async_channel::Receiver<Result<(), String>>> {
        let (reply, result) = async_channel::bounded(1);
        self.send(Action::DrainForClose { project, reply })?;
        Ok(result)
    }

    /// Queue a user action. The caller can retain input if the queue is busy.
    pub fn send(&self, action: Action) -> anyhow::Result<()> {
        let mut delivery = Delivery::from(action);
        if let Action::Resize(key, _) = &delivery.action {
            delivery.layout_generation = self
                .view()
                .runtime_status
                .get(&key.namespace)
                .map(|status| status.generation);
        }
        self.enqueue(delivery)
    }

    /// Queue the last keyboard selection immediately before a gesture on the same row.
    /// Both actions still pass the supervisor's normal live-instance and revision checks.
    pub fn send_after_selection(
        &self,
        selection: Box<Action>,
        action: Action,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            selection.same_panel_row(&action),
            "Different native panel targets"
        );
        self.enqueue(Delivery {
            selection: Some(selection),
            ..action.into()
        })
    }

    fn enqueue(&self, delivery: Delivery) -> anyhow::Result<()> {
        self.actions
            .try_send(delivery)
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => anyhow::anyhow!("Plugin manager is busy"),
                mpsc::TrySendError::Disconnected(_) => {
                    anyhow::anyhow!("Plugin manager is unavailable")
                }
            })?;
        self.wake.unpark();
        Ok(())
    }
}
