//! The commands directory belongs to the isolated application profile, not the project tree.
use super::*;
use std::time::Duration;

use super::super::palette::{capture, visible_palette};

mod dependencies;
mod editing;
mod projects;
mod reload;

pub(super) const GRAPH: &str = r#"
[[commands]]
id='user.old'
name='Identical caption'
inputs=[{name='lock',kind='bool',required=true}]
steps=[{command='buffer.pin',name='change',args={pinned={from='input.lock'}}}]
output={state={from='steps.change'}}

[[commands]]
id='user.new'
name='Compatible replacement'
inputs=[{name='lock',kind='bool',required=true}]
steps=[{command='buffer.pin',name='change',args={pinned={from='input.lock'}}}]
output={state={from='steps.change'}}

[[commands]]
id='user.caller'
name='Parent'
steps=[{command='user.old',name='child',args={lock={value=true}}}]
output={pinned={from='steps.child.state'}}

[[commands]]
id='user.wrong'
name='Identical caption'
inputs=[{name='lock',kind='string',required=true}]
steps=[{command='buffer.pin'}]

[[commands]]
id='user.cycle'
name='Cycle if substituted'
inputs=[{name='lock',kind='bool',required=true}]
steps=[{command='user.old',name='change',args={lock={from='input.lock'}}}]
output={state={from='steps.change.state'}}
"#;
pub(super) const DIRECT: &str = "[[bindings]]\nkeys='F8'\ncommand='user.old'\nargs={lock=true}\n";

pub(super) fn project_key(root: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let root = nanobug::filesystem::normalized_path(root);
    let hash = Sha256::digest(root.as_os_str().as_encoded_bytes());
    format!("{hash:x}.toml")
}
