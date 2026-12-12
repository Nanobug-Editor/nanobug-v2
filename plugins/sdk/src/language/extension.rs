//! Bounded stable identifiers for provider-defined semantic roles. Indices are local
//! to a process. Only validated names, never numeric indices, cross a wire.
use super::SyntaxKind;
use std::sync::RwLock;

/// Custom colors have a fixed upper bound even when receiving an untrusted document.
pub const LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Extension(u8);

struct Names {
    wire: &'static str,
    group: &'static str,
    capture: &'static str,
    theme: &'static str,
}

static NAMES: RwLock<Vec<Names>> = RwLock::new(Vec::new());

impl Extension {
    pub(super) fn index(self) -> usize {
        self.0 as usize
    }
    pub(super) fn wire(self) -> &'static str {
        NAMES.read().unwrap()[self.index()].wire
    }
    pub(super) fn group(self) -> &'static str {
        NAMES.read().unwrap()[self.index()].group
    }
    pub(super) fn capture(self) -> &'static str {
        NAMES.read().unwrap()[self.index()].capture
    }
    pub(super) fn theme(self) -> &'static str {
        NAMES.read().unwrap()[self.index()].theme
    }

    fn components(name: &str) -> Option<(String, String)> {
        if name.len() > 48
            || !name.contains('.')
            || name.starts_with("symbol.")
            || !name.split('.').all(|s| {
                s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                    && s.bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            })
        {
            return None;
        }
        let wire = name.replace('.', "_");
        let group: String = name
            .split('.')
            .map(|s| {
                let mut part = s.to_owned();
                part[..1].make_ascii_uppercase();
                part
            })
            .collect();
        if SyntaxKind::ALL.iter().any(|kind| {
            kind.group() == group || kind.capture_group()[1..] == *name || kind.wire() == wire
        }) {
            return None;
        }
        Some((wire, group))
    }

    pub(super) fn resolve(name: &str) -> Option<Self> {
        let find = |names: &[Names]| {
            names
                .iter()
                .position(|n| &n.capture[1..] == name)
                .map(|i| Self(i as u8))
        };
        if let Some(existing) = find(&NAMES.read().unwrap()) {
            return Some(existing);
        }
        let (wire, group) = Self::components(name)?;
        let mut names = NAMES.write().unwrap();
        if let Some(existing) = find(&names) {
            return Some(existing);
        }
        if names.len() >= LIMIT {
            return None;
        }
        // Stable references are needed by the existing theme and Ex group interfaces.
        // At most LIMIT records of bounded length can be interned for this process.
        let id = Self(names.len() as u8);
        names.push(Names {
            capture: format!("@{name}").leak(),
            theme: format!("syntax_{wire}").leak(),
            wire: wire.leak(),
            group: group.leak(),
        });
        Some(id)
    }
}

impl SyntaxKind {
    /// Validate a declaration without consuming a role slot during package inspection.
    pub fn valid_extension(name: &str) -> bool {
        Extension::components(name).is_some()
    }

    /// A dotted, lower-case, provider-qualified role, e.g. template.directive.
    pub fn extension(capture: &str) -> Option<Self> {
        Extension::resolve(capture).map(Self::Extension)
    }

    pub fn at(index: usize) -> Option<Self> {
        if index < Self::ALL.len() {
            return Some(Self::ALL[index]);
        }
        let slot = index - Self::ALL.len();
        (slot < NAMES.read().unwrap().len()).then_some(Self::Extension(Extension(slot as u8)))
    }

    pub fn registered() -> Vec<Self> {
        let count = NAMES.read().unwrap().len();
        Self::ALL
            .iter()
            .copied()
            .chain((0..count).map(|i| Self::Extension(Extension(i as u8))))
            .collect()
    }
}

#[test]
fn extension_wire_identity_survives_process_local_ordering() {
    let kind = SyntaxKind::extension("example.directive").unwrap();
    assert_eq!(kind.group(), "ExampleDirective");
    assert_eq!(kind.theme_key(), "syntax_example_directive");
    assert_eq!(kind.capture_group(), "@example.directive");
    assert_eq!(SyntaxKind::at(kind.index()), Some(kind));
    assert_eq!(
        serde_json::to_string(&kind).unwrap(),
        r#""example_directive""#
    );
    assert_eq!(
        serde_json::from_str::<SyntaxKind>(r#""example_directive""#).unwrap(),
        kind
    );
    assert!(SyntaxKind::extension("symbol.function").is_none());
    assert!(SyntaxKind::extension("bad..id").is_none());
    assert!(SyntaxKind::extension("string.escape").is_none());
}

#[test]
fn inspecting_untrusted_declarations_does_not_consume_process_role_slots() {
    for index in 0..LIMIT * 2 {
        assert!(SyntaxKind::valid_extension(&format!("probe.slot{index}")));
    }
    assert!(
        SyntaxKind::registered()
            .iter()
            .all(|k| !k.capture_group().starts_with("@probe.slot"))
    );
    assert!(SyntaxKind::extension("still.available").is_some());
}
