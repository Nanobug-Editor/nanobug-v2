//! Expand the same live bindings that keyboard dispatch sees. No derived alias
//! is stored in the keymap, so a reload cannot leave a stale operator sequence.
use super::super::keymap::{BoundCommand, Hint, HintRow, editor_awaits_suffix, key_label};
use super::super::macros::StopKeys;
use super::{EditorCommand, Workspace};
use nanobug::i18n;
use nanobug::shortcuts::bindings::{Binding, Context, Keymap, Layer, Resolver, Sequence, Stroke};
use std::collections::{BTreeMap, BTreeSet};

type Rank = (bool, Layer, bool);
type PathRank = (bool, Rank, Rank);

struct Route<'a> {
    keys: &'a Sequence,
    prefix: Option<(&'a Sequence, &'static str)>,
    command: EditorCommand,
    rank: PathRank,
}

impl Route<'_> {
    fn display(&self) -> String {
        self.prefix.map_or_else(
            || key_label(self.keys),
            |(prefix, _)| format!("{} {}", key_label(prefix), key_label(self.keys)),
        )
    }
}

fn rank(binding: &Binding) -> Rank {
    (binding.primary, binding.layer, binding.profile.is_some())
}

fn routes<'a>(map: &'a Keymap, context: &Context, stop_keys: &StopKeys) -> Vec<Route<'a>> {
    let mut routes = Vec::new();
    for (keys, binding) in map.effective(context) {
        let Some(command) = binding.command.as_deref().and_then(EditorCommand::named) else {
            continue;
        };
        if !stop_keys.reachable(keys.strokes()) {
            continue;
        }
        let Some(position) = command.prefix_position() else {
            routes.push(Route {
                keys,
                prefix: None,
                command,
                rank: (binding.primary, rank(binding), rank(binding)),
            });
            continue;
        };
        let Some(next) = next_slot(context, binding) else {
            continue;
        };
        for (tail, terminal) in map.effective(&next) {
            let Some(command) = terminal.command.as_deref().and_then(EditorCommand::named) else {
                continue;
            };
            if command.completes_prefix(position)
                && stop_keys.reachable(tail.strokes())
                && !map.overrides(keys, &[tail], context)
            {
                routes.push(Route {
                    keys: tail,
                    prefix: Some((keys, position)),
                    command,
                    rank: (
                        binding.primary && terminal.primary,
                        rank(binding),
                        rank(terminal),
                    ),
                });
            }
        }
    }
    routes
}

/// Project one grammar transition onto the opening context. A terminal may
/// also have a direct binding (e.g. first line), which competes in the same
/// ranking. Prefixes themselves remain usable as ordinary commands.
pub(in crate::grid::workspace) fn vim_groups(
    map: &Keymap,
    context: &Context,
    stop_keys: &StopKeys,
) -> BTreeMap<&'static str, Vec<String>> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    if context.focus != "editor" || !context.vim || context.vim_pending {
        return groups;
    }
    let mut paths = routes(map, context, stop_keys);
    paths.sort_unstable_by_key(|path| std::cmp::Reverse((path.rank, path.prefix, path.keys)));
    for path in paths {
        groups
            .entry(path.command.id)
            .or_default()
            .push(path.display());
    }
    groups
}

pub(in crate::grid::workspace) struct Deferred {
    pub(in crate::grid::workspace) steps: Vec<BoundCommand>,
    pub(in crate::grid::workspace) partial: Option<Sequence>,
    owner: Context,
}

fn successor(owner: &Context, binding: &Binding) -> Option<EditorCommand> {
    let command = EditorCommand::named(binding.command.as_deref()?)?;
    if EditorCommand::named(owner.vim_operator).is_some_and(|op| !command.can_follow(op))
        || owner.vim_position != "operator" && !command.completes_prefix(owner.vim_position)
    {
        return None;
    }
    Some(command)
}

impl Deferred {
    fn edits_count(&self, key: &Stroke) -> bool {
        self.partial.is_none()
            && self
                .steps
                .last()
                .is_some_and(|step| step.motion_count.consumes(key.as_str()))
    }

    /// A live key may take over a paused macro only if it starts a real
    /// continuation. Check all aliases, including those hidden by the primary.
    pub(in crate::grid::workspace) fn accepts(&self, map: &Keymap, key: &Stroke) -> bool {
        self.edits_count(key) || accepts_suffix_key(map, &self.owner, self.partial.as_ref(), key)
    }
}

/// A borrowed key can extend both a deferred alias and a grammar slot
/// already reached in the editor. It cannot start an unrelated command.
fn accepts_suffix_key(
    map: &Keymap,
    owner: &Context,
    partial: Option<&Sequence>,
    key: &Stroke,
) -> bool {
    let stroke = std::slice::from_ref(key);
    if partial.is_none() && map.partial_match(stroke, owner).is_none() {
        return match map.longest_match(stroke, owner) {
            Some((binding, _)) => successor(owner, binding).is_some(),
            None => super::starts_suffix_count(owner.vim_position, key.as_str()),
        };
    }
    let partial = partial.map_or(&[][..], Sequence::strokes);
    map.effective(owner).any(|(keys, binding)| {
        keys.strokes()
            .strip_prefix(partial)
            .and_then(|rest| rest.first())
            == Some(key)
            && successor(owner, binding).is_some()
    })
}

/// An operator candidate remembers its grammar position and full suffix, even
/// when the popup only shows the untyped part of a multi-key binding.
#[derive(Clone, PartialEq)]
pub(in crate::grid::workspace) enum VimChoice {
    Timeout,
    Suffix {
        id: &'static str,
        position: &'static str,
        operator: &'static str,
        keys: Sequence,
    },
}

impl VimChoice {
    pub(in crate::grid::workspace) fn resolve(&self, ws: &Workspace) -> Option<Vec<BoundCommand>> {
        let resolver = &ws.keymap.resolver;
        let current = ws.shortcut_context();
        if current.focus != "editor" || !current.vim {
            return None;
        }
        let Self::Suffix {
            id,
            position,
            operator,
            keys,
        } = self
        else {
            return Workspace::completed_vim_action(resolver, &current);
        };
        let (mut steps, owner, suffix) = if let Some(prefix) = resolver.prefix() {
            let pending = prefix_steps(resolver.map(), &current, prefix)?;
            let suffix =
                ws.vim_suffix_keys(resolver.map(), keys, Some((&current, prefix, &pending)))?;
            (pending.steps, pending.owner, suffix)
        } else {
            (
                Vec::new(),
                current,
                ws.vim_suffix_keys(resolver.map(), keys, None)?,
            )
        };
        if !ws.stop_keys().reachable(suffix.strokes())
            || owner.vim_position != *position
            || owner.vim_operator != *operator
        {
            return None;
        }
        let binding = resolver.map().resolve(keys, &owner)?;
        (binding.command.as_deref() == Some(*id)).then(|| {
            steps.push(binding.into());
            steps
        })
    }
}

/// Project exactly one grammar command without executing it. This also lets
/// the one-shot inspector follow an operator without modifying the editor.
pub(in crate::grid::workspace) fn next_slot(
    current: &Context,
    binding: &Binding,
) -> Option<Context> {
    if current.focus != "editor" || !current.vim {
        return None;
    }
    let command = EditorCommand::named(binding.command.as_deref()?)?;
    if let Some(operator) = EditorCommand::named(current.vim_operator)
        && !command.can_follow(operator)
    {
        return None;
    }
    match current.vim_position {
        "command" | "operator" => {}
        "input"
            if matches!(current.mode, "insert" | "replace")
                && matches!(
                    command.prefix_position(),
                    Some("insert_control" | "completion")
                ) => {}
        slot if command.completes_prefix(slot) => {}
        _ => return None,
    }
    if command.is_operator() && current.mode == "normal" && current.vim_operator.is_empty() {
        return Some(pending_slot(current, "operator", command.id));
    }
    let position = command.prefix_position()?;
    if matches!(position, "inner" | "around")
        && current.vim_operator.is_empty()
        && current.mode == "normal"
    {
        return None;
    }
    Some(pending_slot(current, position, current.vim_operator))
}

fn pending_slot(current: &Context, position: &'static str, operator: &'static str) -> Context {
    let mut next = Context {
        vim_pending: true,
        vim_has_count: false,
        vim_position: position,
        vim_operator: operator,
        text: false,
        ..current.clone()
    };
    Workspace::pending_editor_navigation(&mut next);
    next
}

fn grammar_step(
    map: &Keymap,
    owner: &mut Context,
    rest: &mut &[Stroke],
    binding: &Binding,
    length: usize,
) -> Option<BoundCommand> {
    *owner = next_slot(owner, binding)?;
    *rest = &rest[length..];
    let mut command = BoundCommand::from(binding);
    if owner.vim_position == "operator" {
        while let Some((key, tail)) = rest.split_first() {
            if !command.motion_count.active() {
                let stroke = std::slice::from_ref(key);
                if !super::starts_suffix_count("operator", key.as_str())
                    || map.longest_match(stroke, owner).is_some()
                    || map.partial_match(stroke, owner).is_some()
                {
                    break;
                }
            }
            if !command.motion_count.edit(key.as_str()) {
                break;
            }
            *rest = tail;
        }
    }
    Some(command)
}

/// Resolve grammar steps hidden behind an explicit longer binding. Validate
/// every step first so an invalid branch cannot leave an operator armed.
pub(in crate::grid::workspace) fn prefix_steps(
    map: &Keymap,
    context: &Context,
    prefix: &Sequence,
) -> Option<Deferred> {
    if context.focus != "editor" || !context.vim || context.text {
        return None;
    }
    let mut owner = context.clone();
    let mut steps = Vec::new();
    let mut rest = prefix.strokes();
    while !rest.is_empty() {
        if !steps.is_empty()
            && let Some(partial) = map.partial_match(rest, &owner)
        {
            return Some(Deferred {
                steps,
                owner,
                partial: Some(partial),
            });
        }
        let (binding, length) = map.longest_match(rest, &owner)?;
        steps.push(grammar_step(map, &mut owner, &mut rest, binding, length)?);
    }
    Some(Deferred {
        steps,
        owner,
        partial: None,
    })
}

impl Workspace {
    /// A longer manual chord can delay the handoff to Vim. Respect masks
    /// and use the same suffix check before and after that handoff.
    pub(in crate::grid::workspace) fn accepts_vim_continuation(
        &self,
        owner: &Context,
        key: &Stroke,
    ) -> bool {
        let resolver = &self.keymap.resolver;
        if resolver.prefix().is_none() {
            // Vim owns both a leading count and one following an operator.
            if owner.focus != "editor" || !owner.vim || owner.text {
                return false;
            }
            let vim = self.projects.active().editor.vim();
            return vim.consumes_count_key(key.as_str())
                || editor_awaits_suffix(owner)
                    && accepts_suffix_key(resolver.map(), owner, None, key);
        }
        resolver
            .unclaimed_prefix(key, owner)
            .and_then(|prefix| prefix_steps(resolver.map(), owner, prefix))
            .is_some_and(|deferred| deferred.accepts(resolver.map(), key))
    }

    /// A manual descendant keeps the outer resolver pending even when the
    /// entire prefix already spells a valid Vim action in successive slots.
    pub(in crate::grid::workspace) fn completed_vim_action(
        resolver: &Resolver,
        context: &Context,
    ) -> Option<Vec<BoundCommand>> {
        let mut rest = resolver.prefix()?.strokes();
        if context.focus != "editor" || !context.vim || context.text || rest.len() < 2 {
            return None;
        }
        let mut owner = context.clone();
        let mut steps = Vec::new();
        loop {
            let (binding, length) = resolver.map().longest_match(rest, &owner)?;
            if length == rest.len() {
                // The outer resolver owns exact assignments and explicit masks.
                if steps.is_empty() {
                    return None;
                }
                successor(&owner, binding)?;
                steps.push(binding.into());
                return Some(steps);
            }
            steps.push(grammar_step(
                resolver.map(),
                &mut owner,
                &mut rest,
                binding,
                length,
            )?);
        }
    }

    /// The first stroke of an alias competes with an active count. Once the
    /// alias itself has started, its remaining digits belong to that binding.
    fn vim_suffix_keys(
        &self,
        map: &Keymap,
        keys: &Sequence,
        deferred: Option<(&Context, &Sequence, &Deferred)>,
    ) -> Option<Sequence> {
        let first = keys.strokes().first()?;
        if let Some((start, prefix, pending)) = deferred {
            if pending.edits_count(first) {
                return None;
            }
            let label = match &pending.partial {
                Some(partial) => keys.strip_prefix(partial)?,
                None => keys.clone(),
            };
            return (!map.overrides(prefix, &[&label], start)).then_some(label);
        }
        let vim = self.projects.active().editor.vim();
        (!vim.consumes_count_key(first.as_str())).then(|| keys.clone())
    }

    /// Use exactly the bindings that would be accepted in this grammar slot.
    /// A deferred prefix also owns explicit descendants, already listed above
    /// the automatic rows. Keep only the highest-ranked alias of each action.
    fn vim_rows(
        &self,
        map: &Keymap,
        owner: &Context,
        deferred: Option<(&Context, &Sequence, &Deferred)>,
    ) -> Vec<HintRow> {
        let vim = self.projects.active().editor.vim();
        let stop_keys = self.stop_keys();
        let mut selected = BTreeMap::new();
        for (keys, binding) in map.effective(owner) {
            let Some(command) = successor(owner, binding) else {
                continue;
            };
            if deferred.is_none() && !vim.accepts_command(command) {
                continue;
            }
            let Some(label) = self.vim_suffix_keys(map, keys, deferred) else {
                continue;
            };
            // An unavailable primary must not hide a usable secondary alias.
            if !stop_keys.reachable(label.strokes()) {
                continue;
            }
            let candidate = (rank(binding), label, command.title, keys);
            selected
                .entry(command.id)
                .and_modify(|best| {
                    if candidate > *best {
                        *best = candidate.clone();
                    }
                })
                .or_insert(candidate);
        }
        let mut rows = selected
            .into_iter()
            .map(|(id, (_, label, title, keys))| {
                let choice = VimChoice::Suffix {
                    id,
                    keys: keys.clone(),
                    position: owner.vim_position,
                    operator: owner.vim_operator,
                };
                HintRow::vim(key_label(&label), i18n::text(title).to_owned(), choice)
            })
            .collect::<Vec<_>>();
        rows.sort_unstable_by(|a, b| a.label.cmp(&b.label).then_with(|| a.name.cmp(&b.name)));
        rows
    }

    pub(in crate::grid::workspace) fn deferred_vim_rows(
        &self,
        resolver: &Resolver,
        start: &Context,
    ) -> Vec<HintRow> {
        let Some(prefix) = resolver.prefix() else {
            return Vec::new();
        };
        let mut rows = prefix_steps(resolver.map(), start, prefix)
            .map(|pending| {
                self.vim_rows(
                    resolver.map(),
                    &pending.owner,
                    Some((start, prefix, &pending)),
                )
            })
            .unwrap_or_default();
        rows.extend(self.timed_vim_hint(resolver, start));
        rows
    }

    pub(in crate::grid::workspace) fn vim_grammar_hint(&self) -> Option<Hint> {
        let owner = self.shortcut_context();
        let command = if owner.vim_position == "operator" {
            EditorCommand::named(owner.vim_operator)?
        } else {
            *EditorCommand::ALL
                .iter()
                .find(|command| command.prefix_position() == Some(owner.vim_position))?
        };
        let rows = self.vim_rows(self.keymap.resolver.map(), &owner, None);
        let group = i18n::text(command.title);
        let prefix = self
            .keymap
            .vim_prefix
            .as_ref()
            .filter(|(start, _)| owner.same_target(start))
            .map_or_else(String::new, |(_, keys)| keys.clone());
        (!rows.is_empty()).then(|| Hint {
            title: format!("{prefix}   +{group}"),
            deadline: None,
            prefix,
            rows,
        })
    }

    /// Return physical combinations and their terminal command, one primary
    /// sequence per terminal by default. This is also usable from a help modal.
    pub(in crate::grid::workspace) fn vim_combinations(
        &self,
        operator_id: &str,
        primary_only: bool,
    ) -> Vec<(String, &'static str)> {
        let Some(operator) = EditorCommand::named(operator_id).filter(|op| op.is_operator()) else {
            return Vec::new();
        };
        if !self.keymap.vim_enabled {
            return Vec::new();
        }
        let map = self.keymap.resolver.map();
        let start = Context {
            focus: "editor",
            mode: "normal",
            modal: None,
            text: false,
            vim: true,
            vim_pending: false,
            vim_has_count: false,
            vim_position: "command",
            vim_operator: "",
            ..self.shortcut_context()
        };
        let waiting = pending_slot(&start, "operator", operator.id);
        let stop_keys = self.stop_keys();
        let starts = routes(map, &start, &stop_keys);
        let suffixes = routes(map, &waiting, &stop_keys);
        let mut results = Vec::new();
        for op in starts.iter().filter(|route| route.command == operator) {
            let group = op
                .prefix
                .map(|(_, position)| pending_slot(&start, position, ""));
            let owner = group.as_ref().unwrap_or(&start);
            for suffix in suffixes
                .iter()
                .filter(|route| route.command.can_follow(operator))
            {
                let mut path = vec![op.keys];
                if let Some((keys, _)) = suffix.prefix {
                    path.push(keys);
                }
                path.push(suffix.keys);
                if map.overrides(op.keys, &path[1..], owner)
                    || op
                        .prefix
                        .is_some_and(|(prefix, _)| map.overrides(prefix, &path, &start))
                {
                    continue;
                }
                results.push((
                    op.rank,
                    suffix.rank,
                    format!("{} {}", op.display(), suffix.display()),
                    suffix.command.id,
                ));
            }
        }
        results.sort_unstable_by(|a, b| b.cmp(a));
        let mut seen = BTreeSet::new();
        results
            .into_iter()
            .filter_map(|(_, _, keys, successor)| {
                (!primary_only || seen.insert(successor)).then_some((keys, successor))
            })
            .collect()
    }
}
