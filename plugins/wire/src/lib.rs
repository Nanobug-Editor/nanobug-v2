//! Private transport for the editor and its workers. Never linked by guest SDKs.
use nanobug_plugin_sdk::{
    DocumentSnapshot, Input, Instance, MAX_MESSAGE, Output, language,
};
mod document;
mod preview;
pub use document::DocumentDelta;
pub use preview::SurfaceInput;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};

/// Version 7 understands command completion events and before-save decisions.
pub const WIRE: u32 = 7;

/// Private worker policy. Only the optional profile alias belongs in guest JSON.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Compatibility {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub commands: bool,
    pub profile_alias: Option<String>,
    pub query: Option<String>,
    pub offline: Option<String>,
    pub formatter: Option<String>,
}

/// Host requests accepted by the private worker protocol.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    /// Pure protocol adaptation on a separate, bounded worker. The module is host-selected.
    Adapt {
        id: u64,
        wasm: Option<PathBuf>,
        previous: Option<String>,
        value: Value,
    },
    Inspect {
        id: u64,
        modules: Vec<PathBuf>,
    },
    Open {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compatibility: Option<Compatibility>,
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
        delta: Option<DocumentDelta>,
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
    /// Private transfer of verified parser bytes. The grammar never receives a package path.
    LoadGrammar {
        id: u64,
        language: String,
        symbol: String,
        bytes: Vec<u8>,
        highlights: String,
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
