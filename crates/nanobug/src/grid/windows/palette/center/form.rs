//! The field list doubles as keyboard navigation order. Values stay in the draft
//! until keymap.edit accepts the whole change. Never materialize a secret field.
use super::{Center, Draft, Entry, Palette};
use nanobug::{
    commands::{Parameter, Type},
    i18n::text,
    shortcuts::bindings::{Sequence, When as Condition},
};
use serde_json::Value;

pub(super) enum Field {
    Keys,
    When,
    Parameter(Parameter),
    Focus,
    Mode,
    Modal,
    Text,
    Profile,
    Timeout,
    Immediate,
    Primary,
    Enabled,
}

impl Field {
    pub(super) fn schema(parameters: Vec<Parameter>, entry: &Entry) -> Vec<Self> {
        use Field::*;
        let mut rows = vec![Keys, When];
        if !entry.replace_default {
            rows.extend(parameters.into_iter().map(Parameter));
        }
        rows.extend([Focus, Mode, Modal, Text]);
        if !entry.replace_default {
            rows.push(Profile);
        }
        rows.extend([Timeout, Immediate]);
        if !entry.unbind {
            rows.push(Primary);
        }
        rows.push(Enabled);
        rows
    }

    pub(super) fn label(&self, compact: bool) -> String {
        use Field::*;
        text(match self {
            Keys => "key_center.keys",
            When if compact => "key_center.when_short",
            When => "key_center.when",
            Parameter(p) if compact => return p.name.clone(),
            Parameter(p) => return format!("{} · {}", text("key_center.arg"), p.name),
            Focus => "key_center.focus",
            Mode => "key_center.mode",
            Modal => "key_center.modal",
            Text => "key_center.text",
            Profile => "key_center.profile",
            Timeout => "key_center.timeout",
            Immediate => "key_center.immediate",
            Primary => "key_center.as_primary",
            Enabled => "key_center.enabled",
        })
        .to_owned()
    }

    pub(super) fn value(&self, e: &Entry) -> String {
        use Field::*;
        let state = |b: bool| text(if b { "key_center.on" } else { "key_center.off" }).to_owned();
        match self {
            Keys => e.keys.clone(),
            When => e.when.clone().unwrap_or_default(),
            Parameter(p) if p.kind.is_sensitive() => text("key_center.secret").into(),
            Parameter(p) => match e.args.get(&p.name) {
                None => String::new(),
                Some(Value::String(s)) if matches!(p.kind, Type::String | Type::Choice(_)) => {
                    s.clone()
                }
                Some(v) => v.to_string(),
            },
            Focus => e.focus.clone().unwrap_or_default(),
            Mode => e.mode.clone().unwrap_or_default(),
            Modal => e.modal.clone().unwrap_or_default(),
            Text => e.text.map(state).unwrap_or_default(),
            Profile => e.profile.clone().unwrap_or_default(),
            Timeout => e.timeout_ms.map(|n| n.to_string()).unwrap_or_default(),
            Immediate => state(e.immediate),
            Primary => state(e.primary),
            Enabled => state(e.enabled.unwrap_or(true)),
        }
    }

    pub(super) fn display(&self, e: &Entry) -> String {
        if matches!(self, Self::Keys) {
            return crate::grid::keymap::display_keys(&e.keys);
        }
        if let Self::Parameter(p) = self
            && p.kind == Type::String
            && let Some(v) = e.args.get(&p.name)
        {
            return v.to_string();
        }
        self.value(e)
    }

    pub(super) fn placeholder(&self) -> String {
        use Field::*;
        match self {
            Keys => text("key_center.example").into(),
            When => r#"focus == "editor" && !text"#.into(),
            Parameter(p) => match &p.default {
                Some(v) => format!("{} · {v}", text("key_center.default")),
                None => text(if p.required {
                    "key_center.ask"
                } else {
                    "key_center.unset"
                })
                .into(),
            },
            Timeout => "1000 ms".into(),
            Modal => text("key_center.none").into(),
            _ => text("key_center.any").into(),
        }
    }

    /// Cycle discrete choices, or request a text control for free-form input.
    fn cycle(&self, e: &mut Entry) -> bool {
        use Field::*;
        match self {
            Parameter(p) if p.kind.is_sensitive() => {}
            Parameter(p) if p.kind == Type::Bool => {
                let value = e.args.get(&p.name);
                let default = p.default.as_ref().and_then(Value::as_bool).unwrap_or(false);
                let next = match value.and_then(Value::as_bool) {
                    None => Some(!default),
                    Some(b) if b != default => Some(default),
                    _ => None,
                };
                if let Some(b) = next {
                    e.args.insert(p.name.clone(), b.into());
                } else {
                    e.args.remove(&p.name);
                }
            }
            Parameter(p) if let Type::Choice(options) = &p.kind => {
                let i = e
                    .args
                    .get(&p.name)
                    .and_then(Value::as_str)
                    .and_then(|s| options.iter().position(|v| s == v))
                    .map_or(0, |i| i + 1);
                if let Some(option) = options.get(i) {
                    e.args.insert(p.name.clone(), option.clone().into());
                } else {
                    e.args.remove(&p.name);
                }
            }
            Text => {
                e.text = match e.text {
                    None => Some(true),
                    Some(true) => Some(false),
                    Some(false) => None,
                }
            }
            Primary => e.primary = !e.primary,
            Immediate => e.immediate = !e.immediate,
            Enabled => e.enabled = Some(e.enabled == Some(false)),
            _ => return false,
        }
        true
    }

    fn apply(&self, e: &mut Entry, value: &str) -> Result<(), &'static str> {
        use Field::*;
        let invalid = "key_center.invalid";
        let raw = value.trim();
        let optional = || (!raw.is_empty()).then(|| raw.to_owned());
        match self {
            Keys => {
                let keys = raw
                    .parse::<Sequence>()
                    .map_err(|_| "key_center.invalid_keys")?;
                e.keys = keys.to_string();
            }
            When => {
                if !raw.is_empty() {
                    raw.parse::<Condition>()
                        .map_err(|_| "key_center.invalid_when")?;
                }
                e.when = optional();
            }
            Parameter(p) if !p.kind.is_sensitive() => {
                if value.is_empty() && p.kind != Type::String {
                    e.args.remove(&p.name);
                } else {
                    let arg = if p.kind == Type::String {
                        Value::String(value.into())
                    } else {
                        serde_json::from_str(value).map_err(|_| "key_center.invalid_arg")?
                    };
                    if !p.kind.accepts(&arg) {
                        return Err("key_center.invalid_arg");
                    }
                    e.args.insert(p.name.clone(), arg);
                }
            }
            Focus => e.focus = optional(),
            Mode => e.mode = optional(),
            Modal => e.modal = optional(),
            Profile => e.profile = optional(),
            Timeout => {
                e.timeout_ms = if raw.is_empty() {
                    None
                } else {
                    Some(
                        raw.parse::<u32>()
                            .ok()
                            .filter(|n| *n > 0)
                            .ok_or("key_center.invalid_timeout")?,
                    )
                }
            }
            _ => return Err(invalid),
        }
        Ok(())
    }
}

impl Palette {
    pub(super) fn can_clear(&self) -> bool {
        self.draft().is_some_and(|d|matches!(&d.fields[self.selected],Field::Parameter(p) if !p.kind.is_sensitive() && (d.entry.args.contains_key(&p.name)||d.editing)))
    }

    pub(in crate::grid) fn clear_parameter(&mut self) {
        let _ = self.finish_field(true);
        if let Some(Center::Edit(draft)) = self.center.as_deref_mut()
            && let Field::Parameter(p) = &draft.fields[self.selected]
        {
            draft.entry.args.remove(&p.name);
        }
    }

    pub(in crate::grid) fn editing_keys(&self) -> bool {
        self.draft()
            .is_some_and(|d| d.editing && matches!(d.fields[self.selected], Field::Keys))
    }

    pub(in crate::grid) fn editing_field(&self) -> bool {
        self.transfer_page().is_some_and(|p| p.editing)
            || self.draft().is_some_and(|d| d.editing)
            || self.sequence_page().is_some_and(|p| p.editing())
    }

    pub(in crate::grid) fn finish_field(&mut self, cancel: bool) -> Result<(), &'static str> {
        if self.transfer_page().is_some() {
            return self.finish_transfer_input(cancel);
        }
        if self.sequence_page().is_some() {
            return self.finish_sequence_field(cancel);
        }
        let Some(Center::Edit(draft)) = self.center.as_deref_mut() else {
            return Ok(());
        };
        if draft.editing {
            if !cancel {
                draft.fields[self.selected].apply(&mut draft.entry, &self.query)?;
            }
            draft.editing = false;
            self.query.clear();
            self.field = Default::default();
            self.composition.clear();
        }
        Ok(())
    }

    pub(in crate::grid) fn activate_field(&mut self) -> Result<(), &'static str> {
        if self.editing_field() {
            return self.finish_field(false);
        }
        let Some(Center::Edit(draft)) = self.center.as_deref_mut() else {
            return Ok(());
        };
        let Draft {
            fields,
            entry,
            editing,
            ..
        } = draft.as_mut();
        let field = &fields[self.selected];
        if !field.cycle(entry) {
            self.query = field.value(entry);
            self.field = Default::default();
            self.field.select_prefix(&self.query, self.query.len());
            *editing = true;
        }
        self.reveal = true;
        Ok(())
    }

    pub(in crate::grid::windows::palette) fn row_count(&self) -> usize {
        self.draft().map_or(self.matches.len(), |d| d.fields.len())
    }
}
