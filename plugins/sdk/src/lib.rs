//! Types shared by the editor, isolated worker and WASM SDK.

pub mod canvas;
/// Shared native two-way comparison and three-way merge composition.
pub mod comparison;
#[doc(hidden)]
pub mod document_wire;
/// Data supplied by document language providers.
pub mod language;
/// Native composed windows negotiated by the native_panel experimental contract.
pub mod panel;
pub mod preview;
pub use preview::FilePreview;
pub mod sql;
pub mod syntax;
pub mod ui_state;
pub mod ui;
pub mod files;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    path::PathBuf,
};

/// Public API label. The wire protocol and experimental contracts version independently.
pub const API: &str = "1.0";
/// Private host-to-worker handshake revision.
pub const WIRE: u32 = 3;
/// Maximum pipe envelope, including escaped bounded native tool results and panel documents.
pub const MAX_MESSAGE: usize = 32 * 1024 * 1024;
/// Ordinary plugin calls retain their original input and output allowances.
pub const MAX_ORDINARY_MESSAGE: usize = 1024 * 1024;
/// Full native documents are sent once; subsequent UI events use exact content references.
pub const MAX_NATIVE_PANEL_OUTPUT: usize = 16 * 1024 * 1024;

/// Implement the Nanobug 1.0 WASM ABI for a function taking Input and returning Output.
/// Export once from a cdylib built for wasm32-unknown-unknown.
#[macro_export]
macro_rules! export_plugin {
    ($handler:path) => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nb_alloc(length: u32) -> u32 {
            $crate::guest::allocate(length)
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nb_run(pointer: u32, length: u32) -> u64 {
            // The runtime passes a live input allocation from nb_alloc.
            unsafe { $crate::guest::run(pointer, length, $handler) }
        }

        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nb_free(pointer: u32, length: u32) {
            // The runtime frees each input or returned output allocation exactly once.
            unsafe { $crate::guest::release(pointer, length) }
        }
    };
}

/// Implementation details of the exported ABI.
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod guest {
    use super::{Input, MAX_MESSAGE, Output};

    pub fn allocate(length: u32) -> u32 {
        if length as usize > MAX_MESSAGE {
            return 0;
        }
        Box::into_raw(vec![0u8; length as usize].into_boxed_slice()) as *mut u8 as u32
    }

    /// # Safety
    /// The pointer and length must identify a live allocation from allocate.
    pub unsafe fn run(pointer: u32, length: u32, handler: fn(Input) -> Output) -> u64 {
        if pointer == 0 || length as usize > MAX_MESSAGE {
            return 0;
        }
        let bytes = unsafe { std::slice::from_raw_parts(pointer as *const u8, length as usize) };
        let bytes = serde_json::from_slice::<Input>(bytes).ok().and_then(|input| {
            let native = input.has_native_panel_budget();
            let state = input.ui_state_enabled;
            let syntax = input.syntax_highlighting;
            let grant = input.ui.clone();
            let mut output = handler(input);
            crate::ui::validate_output(grant.as_ref(), &output).ok()?;
            let bytes = serde_json::to_vec(&output).ok()?;
            if !output.validate_publication_wire_budget(grant.is_some(), state, bytes.len()).ok()? && !output.validate_syntax_wire_budget(syntax, bytes.len()).ok()? {
                output.validate_encoded_state_wire_budget(native, state, bytes.len()).ok()?;
            }
            Some(bytes)
        }).unwrap_or_else(|| br#"{"message":"Plugin could not encode its response"}"#.to_vec());
        let length = bytes.len() as u64;
        let pointer = Box::into_raw(bytes.into_boxed_slice()) as *mut u8 as u64;
        (pointer << 32) | length
    }

    /// # Safety
    /// The allocation must still be live and come from allocate or run.
    pub unsafe fn release(pointer: u32, length: u32) {
        if pointer != 0 {
            let slice = std::ptr::slice_from_raw_parts_mut(pointer as *mut u8, length as usize);
            drop(unsafe { Box::from_raw(slice) });
        }
    }
}

/// Access granted by the installation record, scoped to the installed plugin.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ReadProject,
    ReadDocument,
    EditDocument,
    ChangeFiles,
    RunTool,
    Network,
    Credentials,
    Collaborate,
    ReadRulePaths,
}

impl Permission {
    /// User-facing operation covered by this grant.
    pub fn description(self) -> &'static str {
        match self {
            Self::ReadProject => "Read files in opened projects",
            Self::ReadRulePaths => "Let activation rules read the external files listed below",
            Self::ReadDocument => "Read open documents, including unsaved edits",
            Self::EditDocument => "Propose changes to documents",
            Self::ChangeFiles => "Propose file creation, deletion, or moves",
            Self::RunTool => "Run native tools with the editor's OS permissions",
            Self::Network => "Make network requests",
            Self::Credentials => "Access the plugin's saved login information",
            Self::Collaborate => "Call public services offered by other plugins",
        }
    }
}

/// Location of a live module, assigned by the host and never accepted from guest output.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Instance {
    /// Unique opening of a project within this editor process.
    pub project: u64,
    /// Manifest module ID within one plugin.
    pub module: String,
}

/// An authoritative document snapshot. Offsets are UTF-8 byte boundaries.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DocumentSnapshot {
    pub path: Option<PathBuf>,
    pub opening: u64,
    pub revision: u64,
    pub text: String,
}

/// A change proposed against the supplied document version.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// An edit group for one open workspace document, bound to its exact opening and revision.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DocumentEdits {
    pub opening: u64,
    pub revision: u64,
    pub edits: Vec<Edit>,
}

/// An unopened UTF-8 project file observed by `ReadProjectText`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProjectText {
    pub path: String,
    pub version: String,
    /// LF newlines and UTF-8 byte positions, matching open document snapshots.
    pub text: String,
}

/// Proposed changes to a version of an unopened project file. Open buffers use `DocumentEdits`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProjectFileEdits {
    pub path: String,
    pub version: String,
    pub edits: Vec<Edit>,
}

/// A proposed project file change. The host previews the whole plan before executing.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileOperation {
    /// Fixed-byte file operation: None expected hash means create-only; None contents means delete.
    /// The host previews the exact path, rejects dirty buffers and records recoverable original bytes.
    SetContents {path:String,expected_sha256:Option<String>,contents:Option<Vec<u8>>,executable:bool},
    Create { path: String, text: String },
    Remove { path: String },
    Move { from: String, to: String },
}

/// Changes to a saved secret slot. The event itself never carries the secret.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CredentialChange {
    pub slot: String,
    pub revision: u64,
}

/// One event from the editor to a module.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PluginEvent {
    Open,
    /// Delivered only to a negotiated UI publisher; painting and acceptance are separate events.
    UiPublication { notice: ui::Notice },
    /// Separate disk channel, delivered only after the file_changes contract is negotiated.
    FilesChanged { batch: files::Batch },
    DocumentChanged,
    DraftChanged,
    Command {
        id: String,
        argument: Value,
    },
    Format {
        selection: Option<[usize; 2]>,
        /// Destination when formatting during a save to a different path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<PathBuf>,
    },
    Complete {
        offset: usize,
    },
    /// Find definitions of the symbol at the active document's UTF-8 byte offset.
    Definition {
        offset: usize,
    },
    /// Request details for the symbol at the active document's UTF-8 byte offset.
    Hover {
        offset: usize,
    },
    Diagnose,
    /// Describe a read-only preview for the supplied file snapshot, which may be inactive.
    Preview,
    Ui {
        action: String,
        argument: Value,
    },
    SettingsChanged,
    CredentialChanged {
        change: CredentialChange,
    },
    Layout,
    /// The host needs a complete Canvas with a new baseline before accepting more deltas.
    CanvasResync,
    ServiceResult {
        result: ServiceResult,
    },
    ServiceCall {
        name: String,
        argument: Value,
    },
}

/// Guest input. The document is included only when the corresponding grant allows it.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Input {
    /// Trusted publication handles and conditions; absent for unchanged legacy guests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<ui::Grant>,
    /// Present only for explicitly opted-in modules with existing ReadProject permission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_changes_contract: Option<String>,
    /// Host-authorized syntax-only worker call; permits bounded large snapshots/highlight replies.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub syntax_highlighting: bool,
    /// Host-confirmed durable UI-state contract, independent from native rendering.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ui_state_enabled: bool,
    /// Project/module checkpoint supplied only when opening a new instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_state: Option<ui_state::Snapshot>,
    pub event: PluginEvent,
    pub document: Option<DocumentSnapshot>,
    /// Explicit filetype for the active buffer when this module supports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_filetype: Option<String>,
    /// Canonical dialect ID selected for SQL input, including `generic` for unconfigured SQL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_sql_dialect: Option<String>,
    pub settings: BTreeMap<String, Value>,
    pub draft: String,
    #[serde(default)]
    pub viewport: Option<canvas::Viewport>,
    /// Returned only after this module opts in by submitting a sequenced complete Canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_sync: Option<canvas::Sync>,
    /// Host-confirmed native panel contract; only the current version permits larger data budgets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_panel_contract: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_documents: Vec<DocumentSnapshot>,
}

impl Input {
    /// Read the host's explicit opt-in; contracts preceding passive notices retain ordinary budgets.
    pub fn has_native_panel_budget(&self) -> bool {
        self.native_panel_contract.as_deref().is_some_and(panel::supports_large_documents)
    }
}

/// Bounded response decoded from the guest. The host checks grants and versions before use.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Output {
    /// Explicit user navigation, independent of a coalesced UI publication or its Busy retries.
    /// The host checks project read permission; background/control callbacks cannot issue it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_file: Option<String>,
    /// Exclusive replacement for legacy surface/canvas output after ui-update-1 negotiation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui: Option<ui::Publication>,
    /// Request one bounded UI-resource cleanup turn; absent/false leaves no idle callback.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ui_maintenance: bool,
    /// Replace this instance's subscriptions; absent preserves them, an empty list releases them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_subscriptions: Option<Vec<files::Watch>>,
    /// Atomic key updates to this module's local UI checkpoint; null deletes, absent keys stay.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ui_state: BTreeMap<String, Value>,
    pub message: String,
    /// Compare-and-set the module's durable draft after a confirmed operation succeeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_edit: Option<DraftEdit>,
    /// Explain why this module cannot use the settings in Open or SettingsChanged.
    /// The host retains the saved values and lets the user retry or correct them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_error: Option<String>,
    /// Report a formatting failure so the host can discard the edits and continue a pending save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_error: Option<String>,
    /// Set only after a ReadCredential service reply to report rejected authentication.
    /// The host displays a fixed message and keeps the currently saved credential.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub credential_rejected: bool,
    pub edits: Vec<Edit>,
    pub document_edits: Vec<DocumentEdits>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub project_file_edits: Vec<ProjectFileEdits>,
    pub file_operations: Vec<FileOperation>,
    pub completions: Vec<String>,
    /// Labeled replacements for completions that consume an existing prefix.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub completion_items: Vec<language::Completion>,
    /// Host-populated definition locations, with LSP line and UTF-16 column coordinates.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub definitions: Vec<language::Definition>,
    /// Host-populated signature and documentation as bounded Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
    /// Presentation data for the document revision supplied with this call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_features: Option<language::DocumentFeatures>,
    /// Native preview policy for a `Preview` request; the host owns file access and input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_preview: Option<FilePreview>,
    pub surface: Option<GridSurface>,
    /// An incremental replacement for the current Canvas. Send either this or `surface`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canvas_delta: Option<canvas::Delta>,
    pub services: Vec<ServiceRequest>,
    /// Finish the current invocation with the reply to its single awaited service.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub await_service: bool,
    pub service_value: Option<Value>,
}

impl Output {
    /// Negotiated typed UI data owns a separate bounded envelope. Ordinary operations and services
    /// remain within 512 KiB; UI state retains its independently negotiated validation.
    pub fn validate_publication_wire_budget(&mut self, enabled: bool, state: bool, encoded_bytes: usize) -> Result<bool, String> {
        if self.ui.is_none() { return Ok(false); }
        if !enabled || encoded_bytes > MAX_NATIVE_PANEL_OUTPUT { return Err("UI publication exceeds its negotiated budget".into()); }
        if !self.ui_state.is_empty() {
            if !state { return Err("Plugin UI state was not negotiated".into()); }
            ui_state::validate_patch(&self.ui_state)?;
        }
        let publication = self.ui.take();
        let checkpoint = std::mem::take(&mut self.ui_state);
        let result = serde_json::to_writer(BudgetWriter { remaining:MAX_ORDINARY_MESSAGE / 2 }, &self);
        self.ui = publication;
        self.ui_state = checkpoint;
        result.map_err(|_| "Non-UI fields exceed the ordinary budget".to_owned())?;
        Ok(true)
    }
    /// Large syntax sources/results receive their own bounded allowance; unrelated fields retain
    /// the ordinary budget. Returning false delegates to the normal UI/ordinary validator.
    pub fn validate_syntax_wire_budget(&mut self, enabled: bool, encoded_bytes: usize) -> Result<bool, String> {
        let requests = self.services.len() == 1 && matches!(&self.services[0].operation,
            Service::HighlightSyntax { request } if request.valid());
        if !requests && !(enabled && self.document_features.is_some()) { return Ok(false); }
        if encoded_bytes > MAX_NATIVE_PANEL_OUTPUT || !self.ui_state.is_empty() { return Err("Syntax response exceeds its budget".into()); }
        if enabled && self.document_features.as_ref().is_some_and(|f| f.highlights.len() > syntax::MAX_HIGHLIGHTS) {
            return Err("Syntax span count exceeds its budget".into());
        }
        let features = if enabled { self.document_features.take() } else { None };
        let services = if requests { std::mem::take(&mut self.services) } else { Vec::new() };
        let result = serde_json::to_writer(BudgetWriter { remaining: MAX_ORDINARY_MESSAGE / 2 }, &self);
        if enabled { self.document_features = features; }
        if requests { self.services = services; }
        result.map_err(|_| "Non-syntax fields exceed the ordinary budget".to_owned())?;
        Ok(true)
    }
    /// Validate `encoded_bytes` against the host-granted `native` allowance while keeping all
    /// fields outside a valid native panel within the ordinary 512 KiB response budget.
    /// The panel is temporarily moved out and always restored, avoiding a full-document clone.
    pub fn validate_wire_budget(&mut self, native: bool, encoded_bytes: usize) -> Result<(), String> {
        self.validate_state_wire_budget(native, false, encoded_bytes)
    }

    /// Check separately negotiated persistent data without enlarging ordinary side-effect fields.
    pub fn validate_state_wire_budget(&mut self, native: bool, state: bool, encoded_bytes: usize) -> Result<(), String> {
        if !self.ui_state.is_empty() {
            if !state { return Err("Plugin UI state was not negotiated".into()); }
            ui_state::validate_patch(&self.ui_state)?;
        }
        self.validate_wire_fields_budget(native, state, encoded_bytes)
    }

    /// Only `guest::run` calls this after serializing this exact Output with serde_json::to_vec.
    /// The canonical checkpoint is a literal subset of those bytes, so its size is bounded by
    /// the enclosing message. Raw guest JSON is not equivalent: decoding numbers can expand it.
    #[cfg(any(target_arch = "wasm32", test))]
    fn validate_encoded_state_wire_budget(&mut self, native: bool, state: bool, encoded_bytes: usize) -> Result<(), String> {
        if !self.ui_state.is_empty() {
            if !state { return Err("Plugin UI state was not negotiated".into()); }
            ui_state::validate_keys(&self.ui_state)?;
            if encoded_bytes > ui_state::MAX_BYTES {
                return Err("Plugin UI state response exceeds its limit".into());
            }
        }
        self.validate_wire_fields_budget(native, state, encoded_bytes)
    }

    /// Check total and ordinary fields after callers have validated the checkpoint's own budget.
    fn validate_wire_fields_budget(&mut self, native: bool, state: bool, encoded_bytes: usize) -> Result<(), String> {
        let ordinary = MAX_ORDINARY_MESSAGE / 2;
        let panel = self.surface.as_ref().and_then(|surface| surface.panel.as_ref());
        if let Some(panel) = panel {
            panel.validate()?;
        }
        if encoded_bytes <= ordinary {
            return Ok(());
        }
        if (!native || panel.is_none()) && (!state || self.ui_state.is_empty()) {
            return Err("ordinary WASM response exceeds its limit".into());
        }
        if encoded_bytes > MAX_NATIVE_PANEL_OUTPUT {
            return Err("native WASM response exceeds its limit".into());
        }
        let panel = if native { self.surface.as_mut().and_then(|surface| surface.panel.take()) } else { None };
        let checkpoint = std::mem::take(&mut self.ui_state);
        let result = serde_json::to_writer(BudgetWriter { remaining: ordinary }, &self);
        if native && let Some(surface) = self.surface.as_mut() { surface.panel = panel; }
        self.ui_state = checkpoint;
        result.map_err(|_| "ordinary WASM response exceeds its limit".into())
    }
}

/// Count serialized ordinary fields and stop at their budget without allocating their JSON.
struct BudgetWriter {
    /// Remaining bytes in the ordinary response allowance.
    remaining: usize,
}

impl Write for BudgetWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.remaining -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A draft replacement cannot erase text entered while a native operation was running.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DraftEdit {
    /// Exact draft text used by the completed operation.
    pub expected: String,
    /// Replacement, commonly empty after a successful local commit.
    pub text: String,
}

/// Ask the host for a permission-checked asynchronous operation.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServiceRequest {
    pub token: u32,
    pub operation: Service,
}

/// Native chooser/project actions are answered only to the originating live module generation.
#[derive(Clone,Debug,Deserialize,Serialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum WorkspaceRequest { ChooseDirectory { initial:Option<String> }, OpenProject { path:String } }

/// The host binds a credential to the caller's installation and profile.
#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "service", rename_all = "snake_case", deny_unknown_fields)]
pub enum Service {
    /// Capture complete native-tool source text in the host and return an opaque comparison grant.
    /// `pair_pointer` addresses an object with `new.text`/`old.text`; other metadata is returned unchanged.
    CaptureComparison { tool: String, args: Vec<String>, stdin: String, pair_pointer: String },
    /// Request native workspace UI. The host owns navigation, chooser lifetime and result routing.
    Workspace { request: WorkspaceRequest },
    /// Authorize a live project document. Requires ReadProject, ReadDocument and EditDocument.
    /// Returned opaque handle is scoped to this module instance and runtime generation.
    BindProjectDocument { path:String },
    /// Read-only decorations for an exact open document; requires ReadDocument permission.
    SetDocumentAnnotations { annotations:panel::DocumentAnnotations },
    /// Highlight caller-owned source using installed or built-in syntax providers, without LSP.
    HighlightSyntax { request: syntax::SyntaxRequest },
    ReadCredential {
        key: String,
    },
    SaveCredential {
        key: String,
        secret: String,
    },
    DeleteCredential {
        key: String,
    },
    ParseDocument {
        language: String,
    },
    /// Run a Tree-sitter query against the supplied version of the active document.
    QuerySyntax {
        language: String,
        query: String,
    },
    ReadProjectText {
        path: String,
    },
    /// Read these basenames from the active file's directory up to the opened project root.
    ReadProjectAncestors {
        names: Vec<String>,
    },
    /// Format the active Rust snapshot with the project's native rustfmt, returning a UTF-8 string.
    /// Available during an awaited Format invocation with native execution granted for this project.
    Rustfmt,
    /// Format the active snapshot using a host-supported tool and return UTF-8 text.
    /// Accepted only during an awaited Format invocation.
    FormatLanguage {
        tool: String,
    },
    MeasureText {
        lines: Vec<canvas::MeasureText>,
    },
    StageSettings {
        scope: SettingsScope,
        values: BTreeMap<String, Value>,
    },
    RunTool {
        tool: String,
        args: Vec<String>,
    },
    /// Run one declared tool with a UTF-8 request on stdin (maximum 256 KiB).
    /// The reply includes exit code, stdout, stderr and an explicit truncation flag.
    RunToolInput {
        tool: String,
        args: Vec<String>,
        stdin: String,
    },
    /// Save dirty documents belonging to this repository in the owning project, then run once.
    /// Requires ChangeFiles and normal native-tool authorization; any save conflict cancels it.
    RunRepositoryTool {
        root: String,
        tool: String,
        args: Vec<String>,
        stdin: String,
        /// JSON Pointer to an existing string replaced by the host's globally unique invocation ID.
        operation_id_field: String,
    },
    /// Start a declared rebuildable tool after an explicit user action.
    StartBackgroundTool {
        tool: String,
    },
    /// Read the current phase and acknowledged result of this module's background tool.
    BackgroundToolStatus {
        tool: String,
    },
    CallPlugin {
        name: String,
        id: String,
        method: String,
        argument: Value,
    },
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::CaptureComparison { .. } => "CaptureComparison",
            Self::Workspace { .. } => "Workspace",
            Self::BindProjectDocument { .. } => "BindProjectDocument",
            Self::SetDocumentAnnotations { .. } => "SetDocumentAnnotations",
            Self::HighlightSyntax { .. } => "HighlightSyntax",
            Self::ReadCredential { .. } => "ReadCredential",
            Self::SaveCredential { .. } => "SaveCredential",
            Self::DeleteCredential { .. } => "DeleteCredential",
            Self::ParseDocument { .. } => "ParseDocument",
            Self::QuerySyntax { .. } => "QuerySyntax",
            Self::ReadProjectText { .. } => "ReadProjectText",
            Self::ReadProjectAncestors { .. } => "ReadProjectAncestors",
            Self::Rustfmt => "Rustfmt",
            Self::FormatLanguage { .. } => "FormatLanguage",
            Self::MeasureText { .. } => "MeasureText",
            Self::StageSettings { .. } => "StageSettings",
            Self::RunTool { .. } => "RunTool",
            Self::RunToolInput { .. } => "RunToolInput",
            Self::RunRepositoryTool { .. } => "RunRepositoryTool",
            Self::StartBackgroundTool { .. } => "StartBackgroundTool",
            Self::BackgroundToolStatus { .. } => "BackgroundToolStatus",
            Self::CallPlugin { .. } => "CallPlugin",
        })
    }
}

/// A complete versioned input for a rebuildable native service over JSON Lines.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSnapshot {
    pub protocol: u8,
    pub revision: u64,
    pub documents: Vec<DocumentSnapshot>,
    /// Number of editor snapshots omitted by the transport limits.
    pub omitted_documents: usize,
    /// Release rebuildable caches before acknowledging this snapshot.
    #[serde(default)]
    pub discard_rebuildable_cache: bool,
}

/// A native service acknowledges the exact snapshot it processed.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSnapshotReply {
    pub revision: u64,
    /// Optional rebuildable data for the owning plugin.
    #[serde(default)]
    pub result: Value,
}

/// Which settings draft a custom settings surface is editing.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsScope {
    AllProjects,
    CurrentProject,
    CurrentProjectLocal,
}

/// Result of a service request. Its data is redacted from Debug output.
#[derive(Clone, Deserialize, Serialize)]
pub struct ServiceResult {
    pub token: u32,
    pub value: Result<Value, String>,
}

impl std::fmt::Debug for ServiceResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceResult")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

/// A diagnostic in the supplied document snapshot's UTF-8 coordinate space.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Diagnostic {
    /// First byte in the reported span.
    pub start: usize,
    /// Exclusive end byte, equal to `start` for a diagnostic at an insertion point.
    pub end: usize,
    /// Explanation shown to the user.
    pub message: String,
    /// Older language plugins omit this field when forwarding parser errors.
    #[serde(default)]
    pub severity: DiagnosticSeverity,
}

/// Severity reported by a language plugin or its language server.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    /// A language or tool error at the reported range.
    #[default]
    Error,
    /// A potential problem worth reviewing.
    Warning,
    /// An informational observation.
    Information,
    /// A lower-priority editing suggestion.
    Hint,
}

/// High-level character grid view. Input text remains host-owned between frames.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct GridSurface {
    pub title: String,
    pub lines: Vec<String>,
    pub input: Option<String>,
    pub canvas: Option<canvas::Canvas>,
    /// Opt-in native window composition, mutually exclusive with legacy surface content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<panel::Panel>,
}

/// Host requests accepted by the private worker protocol.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    Inspect {
        id: u64,
        modules: Vec<PathBuf>,
    },
    Open {
        id: u64,
        instance: Instance,
        wasm: PathBuf,
        input: Box<Input>,
        interactive: bool,
    },
    Call {
        id: u64,
        instance: Instance,
        input: Box<Input>,
        interactive: bool,
    },
    RefreshDocument {
        id: u64,
        instance: Instance,
        input: Box<Input>,
        interactive: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: Option<document_wire::DocumentDelta>,
    },
    Close {
        id: u64,
        project: u64,
    },
    TrimCache,
    Evaluate {
        id: u64,
        source: String,
        /// Module ID selected from a shared rule file's default export.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        module: Option<String>,
        context: Value,
        remaining_ms: u64,
    },
    CancelRule {
        id: u64,
    },
    CheckRule {
        id: u64,
        source: String,
    },
    Parse {
        id: u64,
        language: String,
        document: Box<DocumentSnapshot>,
    },
    /// Query a grammar in the same worker and tree cache as Parse.
    QuerySyntax {
        id: u64,
        language: String,
        query: String,
        document: Box<DocumentSnapshot>,
    },
    /// Project named Tree-sitter ranges for native syntax selection.
    SyntaxNodes {
        id: u64,
        language: String,
        document: Box<DocumentSnapshot>,
    },
    /// Host-private immutable spool, read only by the isolated syntax worker. Never a guest service.
    SyntaxViewport {
        id: u64,
        language: String,
        path: PathBuf,
        opening: u64,
        revision: u64,
        ranges: Vec<language::ByteRange>,
    },
    Data {
        id: u64,
        query: u32,
        result: Result<Value, String>,
    },
}

/// The host associates a response with the child pipe and its outstanding request.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Hello {
        wire: u32,
    },
    Inspected {
        id: u64,
    },
    Result {
        id: u64,
        output: Box<Output>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timing: Option<WorkerTiming>,
    },
    DocumentResync {
        id: u64,
    },
    Closed {
        id: u64,
        project: u64,
    },
    Rule {
        id: u64,
        matches: bool,
        /// An activated rule requested native language-server startup for its project.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        start_language_server: bool,
        /// Workspace-relative scan exclusions proposed by the matching language rule.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exclude_dirs: Vec<String>,
    },
    RuleChecked {
        id: u64,
    },
    Parsed {
        id: u64,
        value: Value,
    },
    Query {
        id: u64,
        query: u32,
        kind: Query,
        args: Value,
    },
    Error {
        id: u64,
        kind: ErrorKind,
        message: String,
    },
}

/// Sidecar timing separates execution from the host and worker queues.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct WorkerTiming {
    pub queue_us: u64,
    pub compute_us: u64,
    pub compile_us: u64,
    pub initialize_us: u64,
}

/// Rule data queries. These have no network or execution operation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Query {
    Exists,
    ReadFile,
    ReadBytes,
    ScanText,
    Document,
    /// Active document path, tracked independently from its text revision.
    DocumentPath,
    /// Active document extension, tracked independently from its name and text.
    DocumentExtension,
    List,
}

/// Distinguishes failures that affect scheduling and recovery.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Invalid,
    Busy,
    Cancelled,
    Computation,
    Deadline,
    Failed,
}

/// Send a bounded JSON line without interleaving it with other messages.
pub fn send(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "plugin message too large",
        ));
    }
    out.write_all(&bytes)?;
    out.write_all(b"\n")?;
    out.flush()
}

/// Read a single bounded JSON line. A partial message at EOF is invalid.
pub fn receive<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
    receive_counted(input).map(|message| message.map(|(value, _)| value))
}

/// Read the message and its wire size without serializing decoded data again.
pub fn receive_counted<T: DeserializeOwned>(
    input: &mut impl BufRead,
) -> io::Result<Option<(T, usize)>> {
    let mut data = Vec::new();
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return if data.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let delimiter = buf.iter().position(|byte| *byte == b'\n');
        let count = delimiter.unwrap_or(buf.len());
        if data.len() + count > MAX_MESSAGE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "plugin message too large",
            ));
        }
        data.extend_from_slice(&buf[..count]);
        input.consume(count + usize::from(delimiter.is_some()));
        if delimiter.is_some() {
            return Ok(Some((serde_json::from_slice(&data)?, data.len() + 1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ui_state_budget_requires_negotiation_and_keeps_side_effect_limits() {
        let mut output = Output::default();
        output.ui_state.insert("data".into(), json!("x".repeat(600 * 1024)));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_wire_budget(false, encoded).is_err());
        output.validate_state_wire_budget(false, true, encoded).unwrap();
        output.service_value = Some(json!("x".repeat(600 * 1024)));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_state_wire_budget(false, true, encoded).is_err());
        assert!(output.ui_state.contains_key("data"));
        output.ui_state.insert("../escape".into(), json!(true));
        assert!(ui_state::validate_patch(&output.ui_state).is_err());
    }

    /// Canonical encoding may skip recounting values, but cannot skip grants or key limits.
    #[test]
    fn encoded_ui_state_keeps_negotiation_keys_and_side_effect_limits() {
        let mut output = Output::default();
        output.ui_state.insert("data".into(), json!("x".repeat(600 * 1024)));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_encoded_state_wire_budget(false, false, encoded).is_err());
        output.validate_encoded_state_wire_budget(false, true, encoded).unwrap();
        output.service_value = Some(json!("x".repeat(600 * 1024)));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_encoded_state_wire_budget(false, true, encoded).is_err());
        assert_eq!(output.ui_state["data"].as_str().unwrap().len(), 600 * 1024);
        assert_eq!(output.service_value.as_ref().unwrap().as_str().unwrap().len(), 600 * 1024);
        output.service_value = None;
        output.ui_state.insert("../escape".into(), json!(true));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_encoded_state_wire_budget(false, true, encoded).is_err());
        output.ui_state = (0..=ui_state::MAX_KEYS).map(|index| (index.to_string(), json!(true))).collect();
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_encoded_state_wire_budget(false, true, encoded).is_err());
    }

    /// The known canonical total bounds its checkpoint without enlarging either allowance.
    #[test]
    fn encoded_ui_state_matches_exact_total_byte_boundary() {
        assert_eq!(MAX_NATIVE_PANEL_OUTPUT, ui_state::MAX_BYTES);
        let mut output = Output::default();
        output.ui_state.insert("data".into(), json!(""));
        let overhead = serde_json::to_vec(&output).unwrap().len();
        output.ui_state.insert("data".into(), json!("x".repeat(ui_state::MAX_BYTES - overhead)));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert_eq!(encoded, ui_state::MAX_BYTES);
        output.validate_encoded_state_wire_budget(false, true, encoded).unwrap();
        output.validate_state_wire_budget(false, true, encoded).unwrap();
        let Value::String(data) = output.ui_state.get_mut("data").unwrap() else { panic!() };
        data.push('x');
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert_eq!(encoded, ui_state::MAX_BYTES + 1);
        assert!(output.validate_encoded_state_wire_budget(false, true, encoded).is_err());
        assert!(output.validate_state_wire_budget(false, true, encoded).is_err());
    }

    /// Untrusted raw JSON length is not proof of the canonical persisted checkpoint size.
    #[test]
    fn host_ui_state_still_counts_canonical_values() {
        let raw = "1e4";
        let value: Value = serde_json::from_str(raw).unwrap();
        assert!(serde_json::to_vec(&value).unwrap().len() > raw.len());
        let mut output = Output::default();
        output.ui_state.insert("data".into(), json!("x".repeat(ui_state::MAX_BYTES)));
        assert!(output.validate_state_wire_budget(false, true, 1).is_err());
        assert_eq!(output.ui_state["data"].as_str().unwrap().len(), ui_state::MAX_BYTES);
    }

    /// Older hosts omit this field, and older native contracts do not acquire new allowances.
    #[test]
    fn native_budget_requires_the_current_host_contract() {
        let mut input: Input = serde_json::from_value(json!({
            "event":{"event":"open"}, "document":null, "settings":{}, "draft":""
        })).unwrap();
        assert!(input.native_panel_contract.is_none());
        assert!(!input.has_native_panel_budget());
        input.native_panel_contract = Some(panel::FOOTER_CONTRACT.into());
        assert!(!input.has_native_panel_budget());
        input.native_panel_contract = Some(panel::CONTRACT.into());
        assert!(input.has_native_panel_budget());
        input.native_panel_contract = Some(panel::NOTICE_CONTRACT.into());
        assert!(input.has_native_panel_budget(), "notice-era panels keep their large-document budget");
    }

    /// Budget checks restore the complete panel even when ordinary fields are rejected.
    #[test]
    fn native_budget_preserves_panel_and_bounds_ordinary_output() {
        let mut output: Output = serde_json::from_value(json!({"surface":{"panel":{
            "id":"large", "layout":{"type":"pane","id":"text"},
            "panes":[{"id":"text","title":"Text","content":{"type":"label","text":"x".repeat(600 * 1024)}}]
        }}})).unwrap();
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_wire_budget(false, encoded).is_err());
        output.validate_wire_budget(true, encoded).unwrap();
        output.service_value = Some(json!("x".repeat(600 * 1024)));
        let encoded = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_wire_budget(true, encoded).is_err());
        let panel::Content::Label { text } = &output.surface.unwrap().panel.unwrap().panes[0].content else { panic!() };
        assert_eq!(text.len(), 600 * 1024);
    }

    /// Old WASM language modules forward parser errors without a severity field.
    #[test]
    fn diagnostic_severity_survives_new_and_legacy_plugin_output() {
        let legacy = json!({"start": 1, "end": 2, "message": "expected name"});
        let mut diagnostic: Diagnostic = serde_json::from_value(legacy).unwrap();
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
        diagnostic.severity = DiagnosticSeverity::Warning;
        let encoded = serde_json::to_value(diagnostic).unwrap();
        assert_eq!(encoded["severity"], "warning");
        let decoded: Diagnostic = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.severity, DiagnosticSeverity::Warning);
    }
}
