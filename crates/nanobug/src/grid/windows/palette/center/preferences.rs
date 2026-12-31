use super::{Center, Kind, Location, Op, Palette, Review, Row};
use nanobug::i18n::text;
use serde_json::Value;

pub(in crate::grid) struct Preferences {
    pub project: Option<String>,
    pub profile: Option<String>,
    pub vim: Option<bool>,
    pub active_profile: String,
    pub active_vim: bool,
    pub enabled: bool,
    pub profiles: Vec<String>,
}

impl Preferences {
    pub(super) fn status(&self, scope: Location) -> String {
        let inherited = text("key_center.inherit");
        let profile = self.profile.as_deref().unwrap_or(inherited);
        let vim = self
            .vim
            .map(|v| text(if v { "key_center.on" } else { "key_center.off" }))
            .unwrap_or(inherited);
        let active = if self.profile.as_deref() != Some(&self.active_profile)
            || self.vim != Some(self.active_vim)
        {
            format!(
                "   ·   {} {} / Vim {}",
                text("key_center.active"),
                self.active_profile,
                text(if self.active_vim {
                    "key_center.on"
                } else {
                    "key_center.off"
                })
            )
        } else {
            String::new()
        };
        let suffix = if scope == Location::Project {
            self.project.as_deref().unwrap_or_default()
        } else {
            ""
        };
        let status = if self.enabled {
            ""
        } else {
            text("diagnosis.disabled")
        };
        format!(
            "{status}{} {profile}   ·   Vim {vim}{active}   {suffix}",
            text("key_center.plan")
        )
    }
}

#[derive(Clone, PartialEq)]
pub(in crate::grid) enum Choice {
    Profile(Option<String>),
    Vim(Option<bool>),
    Action(Op),
}

impl Choice {
    fn label(&self) -> String {
        match self {
            Self::Action(Op::Inspect) => text("palette.diagnose").into(),
            Self::Action(Op::Provider) => text("key_center.provider").into(),
            Self::Action(Op::More) => text("key_center.actions").into(),
            Self::Action(op) => Op::SHORTCUTS
                .iter()
                .find(|(o, _)| o == op)
                .map(|(_, key)| super::controls::plain(key))
                .unwrap_or_default(),
            Self::Profile(Some(id)) => id.clone(),
            Self::Vim(Some(true)) => text("key_center.on").into(),
            Self::Vim(Some(false)) => text("key_center.off").into(),
            Self::Profile(None) | Self::Vim(None) => text("key_center.inherit").into(),
        }
    }
}

impl Palette {
    pub(in crate::grid) fn center_scope(&self) -> Option<Location> {
        match self.center.as_deref()? {
            Center::List { scope, .. } => Some(*scope),
            Center::Sequences(page) => Some(page.scope),
            Center::Edit(d) => Some(d.scope),
            Center::Review(plan) => Some(plan.scope),
            Center::Choose { .. } | Center::Transfer(_) => self.previous.as_ref()?.center_scope(),
        }
    }

    pub(in crate::grid) fn set_scope(&mut self, next: Location) {
        if let Some(Center::List { scope, .. }) = self.center.as_deref_mut() {
            *scope = next;
        }
    }

    pub(in crate::grid) fn pick_preference(&mut self, op: Op) {
        let Some(Center::List { scope, prefs, .. }) = self.center.as_deref() else {
            return;
        };
        let local = *scope == Location::Project;
        let mut choices = Vec::new();
        let (title, current) = if op == Op::More {
            choices.extend(
                [
                    Op::Inspect,
                    Op::Profiles,
                    Op::Vim,
                    Op::Provider,
                    Op::Composites,
                    Op::Export,
                    Op::Import,
                    Op::ReviewImports,
                    Op::Restore,
                    Op::Add,
                    Op::Primary,
                    Op::Toggle,
                    Op::Unbind,
                    Op::Delete,
                    Op::Global,
                    Op::Project,
                    Op::Reset,
                ]
                .into_iter()
                .filter(|op| self.enabled(*op))
                .map(Choice::Action),
            );
            (text("key_center.actions"), Choice::Action(Op::More))
        } else if op == Op::Profiles {
            if local {
                choices.push(Choice::Profile(None));
            }
            choices.extend(
                prefs
                    .profiles
                    .iter()
                    .map(|profile| Choice::Profile(Some(profile.clone()))),
            );
            (
                text("key_center.plan"),
                Choice::Profile(prefs.profile.clone()),
            )
        } else {
            if local {
                choices.push(Choice::Vim(None));
            }
            choices.extend([Choice::Vim(Some(true)), Choice::Vim(Some(false))]);
            ("Vim", Choice::Vim(prefs.vim))
        };
        self.preference_list(title, current, choices);
    }

    pub(super) fn action_menu(&mut self, choices: Vec<Choice>) {
        self.preference_list(
            text("key_center.actions"),
            Choice::Action(Op::More),
            choices,
        );
    }

    fn preference_list(&mut self, title: &str, current: Choice, choices: Vec<Choice>) {
        let rows = choices
            .iter()
            .map(|choice| Row {
                id: choice.label(),
                title: String::new(),
                args: Value::Null,
                keys: vec![],
                target: None,
                registration: None,
                disabled: None,
            })
            .collect();
        let mut next = Self::inspection(Kind::Bindings, title.into(), rows);
        next.selected = choices
            .iter()
            .position(|v| *v == current)
            .unwrap_or_default();
        next.center = Some(Box::new(Center::Choose { choices, current }));
        let old = std::mem::replace(self, next);
        self.previous = Some(Box::new(old));
    }

    pub(in crate::grid) fn preview(&mut self, plan: Review) {
        let rows = plan
            .entries
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                plan.replacement
                    .as_ref()
                    .is_none_or(|item| item.conflicts.contains(index))
            })
            .map(|(_, entry)| Row {
                id: super::rows::review_label(entry),
                title: crate::grid::keymap::display_keys(&entry.keys),
                args: Value::Null,
                keys: Vec::new(),
                target: None,
                registration: None,
                disabled: None,
            })
            .collect();
        let mut next = Self::inspection(Kind::Bindings, String::new(), rows);
        next.center = Some(Box::new(Center::Review(plan)));
        let previous = std::mem::replace(self, next);
        self.previous = Some(Box::new(previous));
    }

    pub(in crate::grid) fn review(&self) -> Option<&Review> {
        match self.center.as_deref()? {
            Center::Review(plan) => Some(plan),
            _ => None,
        }
    }

    pub(in crate::grid) fn preference(&self) -> Option<(Location, Choice)> {
        let Center::Choose { choices, .. } = self.center.as_deref()? else {
            return None;
        };
        Some((self.center_scope()?, choices.get(self.selected)?.clone()))
    }
}
