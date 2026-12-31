//! A separate, finite inspection of ONE physical sequence. The live resolver, Vim,
//! macro recorder, clipboard and command handlers never receive the captured strokes.
use super::super::keymap::key_label;
use super::super::vim_commands::next_slot;
use super::{Context, KeyDownEvent, Kind, Palette, Row, Window, Workspace, i18n, json};
use nanobug::shortcuts::bindings::{Context as Owner, Reason, Sequence};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

struct Trace {
    steps: Vec<(Owner, Sequence)>,
    wait: Option<Duration>,
}

pub(in crate::grid::workspace) struct Diagnosis {
    owner: Owner,
    keys: Option<Sequence>,
    timer: Option<(Instant, gpui::Task<()>)>,
}

#[derive(Deserialize, Serialize, Default)]
pub(in crate::grid::workspace) struct Location {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::grid::workspace) command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::grid::workspace) keys: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::grid::workspace) origin: Option<String>,
}

use crate::grid::keymap::layer_name;

fn reason_name(reason: Reason) -> &'static str {
    i18n::text(match reason {
        Reason::Selected => "diagnosis.selected",
        Reason::Unbound => "diagnosis.unbound",
        Reason::Disabled => "diagnosis.disabled",
        Reason::Modal => "diagnosis.modal",
        Reason::Focus => "diagnosis.focus",
        Reason::Mode => "diagnosis.mode",
        Reason::Text => "diagnosis.text",
        Reason::Project => "diagnosis.other_project",
        Reason::Profile => "diagnosis.other_profile",
        Reason::LowerPriority => "diagnosis.lower",
        Reason::Generic => "diagnosis.generic",
        Reason::Conflict => "diagnosis.conflict",
        Reason::Condition => "diagnosis.condition",
        Reason::UnknownVariable => "diagnosis.unknown_variable",
        Reason::ImmediatePrefix => "diagnosis.immediate",
    })
}

fn context_header(owner: &Owner, keys: &str) -> String {
    format!(
        "{keys}   ·   {} / {}   ·   {}   ·   {} #{}",
        owner.focus,
        owner.mode,
        owner.profile,
        i18n::text("diagnosis.pane"),
        owner.pane
    )
}

impl Workspace {
    pub(super) fn start_diagnosis(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_palette(window, cx);
        self.arm_diagnosis();
        self.sync(window, cx);
    }

    pub(super) fn arm_diagnosis(&mut self) {
        let owner = self.shortcut_context();
        let header = context_header(&owner, i18n::text("diagnosis.next"));
        self.diagnosis = Some(Diagnosis {
            owner,
            keys: None,
            timer: None,
        });
        self.palette = Some(Palette::inspection(Kind::Capture, header, Vec::new()));
    }

    pub(super) fn inspect_stroke(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held || event.prefer_character_input {
            return;
        }
        let Some(mut session) = self.diagnosis.take() else {
            return;
        };
        if session
            .timer
            .take()
            .is_some_and(|(deadline, _)| Instant::now() >= deadline)
        {
            self.show_report(session, window, cx);
            return;
        }
        let Ok(stroke) = crate::ui::keys::stroke(&event.keystroke) else {
            self.close_palette(window, cx);
            return;
        };
        let text = session
            .keys
            .as_ref()
            .map_or_else(|| stroke.to_string(), |prefix| format!("{prefix} {stroke}"));
        let Ok(keys) = text.parse::<Sequence>() else {
            self.close_palette(window, cx);
            return;
        };
        let wait = self.inspect_path(&session.owner, &keys).wait;
        session.keys = Some(keys);
        let Some(delay) = wait else {
            self.show_report(session, window, cx);
            return;
        };
        let deadline = Instant::now() + delay;
        let timer = super::super::deadline::timeout(cx.background_executor(), deadline);
        let job = cx.spawn_in(window, async move |view, cx| {
            timer.await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |ws, cx| {
                    if ws
                        .diagnosis
                        .as_ref()
                        .and_then(|d| d.timer.as_ref())
                        .is_some_and(|(due, _)| *due == deadline)
                        && let Some(session) = ws.diagnosis.take()
                    {
                        ws.show_report(session, window, cx);
                    }
                });
            });
        });
        session.timer = Some((deadline, job));
        let header = context_header(
            &session.owner,
            &key_label(session.keys.as_ref().expect("captured key")),
        );
        self.diagnosis = Some(session);
        self.palette = Some(Palette::inspection(Kind::Capture, header, Vec::new()));
        self.repaint_palette(nanobug::animation::scroll::ScrollInput::Advance, window, cx);
    }

    /// A complete manual branch owns its entire input. Otherwise split off
    /// grammar steps and evaluate each suffix in the slot where it runs.
    /// Never collect literal arguments, pastes or text following a command.
    fn inspect_path(&self, owner: &Owner, keys: &Sequence) -> Trace {
        let resolver = &self.keymap.resolver;
        let map = resolver.map();
        let mut steps = Vec::new();
        let (mut current, mut rest) = (owner.clone(), keys.clone());
        let wait = loop {
            if let Some(delay) = map.continuation_delay(&rest, &current, resolver.timeout) {
                break Some(delay);
            }
            let Some((binding, _)) = map.longest_match(rest.strokes(), &current) else {
                break None;
            };
            let Some(next) = next_slot(&current, binding) else {
                break None;
            };
            let Some(tail) = rest.strip_prefix(&binding.keys) else {
                break Some(binding.timeout.unwrap_or(resolver.timeout));
            };
            steps.push((current, binding.keys.clone()));
            current = next;
            rest = tail;
        };
        steps.push((current, rest));
        Trace { steps, wait }
    }

    fn explanation(&self, owner: &Owner, keys: &Sequence, include_descendants: bool) -> Vec<Row> {
        let physical = keys.to_string();
        let mut rows = Vec::new();
        let map = self.keymap.resolver.map();
        // A completed grammar step must not advertise a different branch as
        // another winner. The last step can still have timed out on a prefix.
        let mut candidates = if include_descendants {
            map.explain_prefix(keys, owner)
        } else {
            map.explain(keys, owner)
        };
        candidates.sort_by_key(|candidate| {
            (
                candidate.keys != keys,
                match candidate.reason {
                    Reason::Selected | Reason::Unbound => 0,
                    // Candidates that lost this exact assignment are more useful than
                    // defaults from other panes and inactive modal contexts.
                    Reason::Conflict | Reason::LowerPriority | Reason::Generic => 1,
                    _ => 2,
                },
            )
        });
        for item in candidates {
            if item
                .command
                .and_then(|id| self.command_registry().definition(id))
                .is_some_and(|def| !self.discoverable(def))
            {
                continue;
            }
            let source = layer_name(item.layer);
            let reason = reason_name(item.reason);
            let location = Location {
                keys: Some(item.keys.to_string()),
                command: item.command.map(str::to_owned),
                origin: item.origin.map(str::to_owned),
            };
            let mut label = format!("{reason}  ·  {source}   {}", item.origin.unwrap_or(""));
            if let Some(reason) = item.command.and_then(|id| self.missing_plugin_binding(id)) {
                label = format!("{}  ·  {label}", i18n::text(reason));
            }
            rows.push(Row {
                id: item
                    .command
                    .unwrap_or_else(|| i18n::text("palette.unbound"))
                    .to_string(),
                title: label,
                keys: vec![key_label(item.keys)],
                target: Some(Default::default()),
                registration: None,
                args: json!(location),
                disabled: None,
            });
        }
        if rows.is_empty() {
            rows.push(Row {
                id: i18n::text("diagnosis.unmatched").to_owned(),
                title: String::new(),
                keys: vec![key_label(keys)],
                args: json!({"keys":physical}),
                target: Some(Default::default()),
                registration: None,
                disabled: None,
            });
        }
        rows
    }

    fn show_report(&mut self, session: Diagnosis, window: &mut Window, cx: &mut Context<Self>) {
        let Some(keys) = session.keys else {
            self.close_palette(window, cx);
            return;
        };
        let header = context_header(&session.owner, &key_label(&keys));
        let rows = self
            .inspect_path(&session.owner, &keys)
            .steps
            .into_iter()
            .rev()
            .enumerate()
            .flat_map(|(index, (owner, keys))| self.explanation(&owner, &keys, index == 0))
            .collect();
        self.palette = Some(Palette::inspection(Kind::Report, header, rows));
        self.sync(window, cx);
    }
}
