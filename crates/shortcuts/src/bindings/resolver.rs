use super::{Binding, Context, Keymap, Sequence, Stroke};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Only Unmatched permits the host's next input owner to see this stroke.
#[derive(Clone, Copy)]
pub enum Decision<'a> {
    Unmatched,
    Invoke(&'a Binding),
    /// The host must pass the held flag to command validation, which owns repeat policy.
    Repeat(&'a Binding),
    Pending,
    Suppressed,
    Cancelled,
    Masked,
    Invalid,
    TimedOut,
}

struct Pending {
    prefix: Sequence,
    context: Context,
    deadline: Instant,
    delay: Duration,
}

enum Repeat {
    Command,
    Text,
}

pub struct Resolver {
    map: Arc<Keymap>,
    pending: Option<Pending>,
    pub timeout: Duration,
    pub cancel_key: Option<Stroke>,
    last: Option<(Stroke, Option<(Context, Repeat)>)>,
}

impl Keymap {
    /// Pure prefix resolution shared by live dispatch and the user's one-shot inspector.
    /// A diagnostic must not start a resolver, remember a repeat or mutate a text prefix.
    pub fn continuation_delay(
        &self,
        prefix: &Sequence,
        cx: &Context,
        default: Duration,
    ) -> Option<Duration> {
        let typing = cx.text && prefix.0[0].printable();
        let exact = self
            .resolve(prefix, cx)
            .filter(|b| !typing || b.command.is_some());
        self.delay_for(prefix, cx, default, exact)
    }

    fn delay_for(
        &self,
        prefix: &Sequence,
        cx: &Context,
        default: Duration,
        exact: Option<&Binding>,
    ) -> Option<Duration> {
        if exact.is_some_and(|binding| binding.immediate) {
            return None;
        }
        let (_, longer) = self
            .candidates(prefix, cx)
            .find(|(keys, _)| keys.0.len() > prefix.0.len())?;
        // An implicit timeout on an existing short command must not hide the user's
        // explicit duration on its continuation. An explicit short timeout still wins.
        Some(
            exact
                .and_then(|binding| binding.timeout)
                .or(longer.timeout)
                .unwrap_or(default),
        )
    }

    /// A partial match may belong to a different context after the caller
    /// consumes an initial grammar prefix. Only retain a reachable branch.
    pub fn partial_match(&self, keys: &[Stroke], cx: &Context) -> Option<Sequence> {
        if keys.is_empty() {
            return None;
        }
        let prefix = Sequence(keys.to_vec());
        let partial = self
            .candidates(&prefix, cx)
            .any(|(candidate, _)| candidate.0.len() > keys.len());
        partial.then_some(prefix)
    }

    /// Longest complete match, counting explicit masks. Prefix owners can split
    /// an ambiguous sequence across contexts without replaying physical keys.
    pub fn longest_match(&self, keys: &[Stroke], cx: &Context) -> Option<(&Binding, usize)> {
        (1..=keys.len()).rev().find_map(|n| {
            let (sequence, _) = self.groups.get_key_value(&keys[..n])?;
            Some((self.resolve(sequence, cx)?, n))
        })
    }

    /// Only a complete assignment or mask shadows the corresponding branch.
    /// Another descendant sharing some of the same strokes is independent.
    pub fn overrides(&self, prefix: &Sequence, suffixes: &[&Sequence], cx: &Context) -> bool {
        let mut keys = prefix.clone();
        suffixes
            .iter()
            .flat_map(|suffix| suffix.strokes())
            .any(|stroke| {
                keys.0.push(stroke.clone());
                self.resolve(&keys, cx).is_some()
            })
    }

    /// Adjacent keys in the sorted table share a prefix. Other bindings are never evaluated.
    fn candidates<'a>(
        &'a self,
        prefix: &Sequence,
        cx: &Context,
    ) -> impl Iterator<Item = (&'a Sequence, &'a Binding)> {
        self.groups
            .range::<Sequence, _>(prefix..)
            .take_while(move |(keys, _)| keys.0.starts_with(&prefix.0))
            .filter_map(move |(keys, group)| {
                if self.masked_by_prefix(keys, cx) {
                    return None;
                }
                let b = group
                    .iter()
                    .find(|b| self.rejection(keys, b, cx).is_none())?;
                // A mask removes the command. It cannot justify delaying ordinary typing.
                if cx.text && keys.0[0].printable() && b.command.is_none() {
                    return None;
                }
                Some((keys, b))
            })
    }
}

impl Resolver {
    pub fn new(map: Keymap) -> Self {
        Self {
            map: Arc::new(map),
            pending: None,
            timeout: Duration::from_secs(1),
            cancel_key: Some("Escape".parse().expect("default cancel key")),
            last: None,
        }
    }

    pub fn map(&self) -> &Keymap {
        &self.map
    }

    /// Resolve a separate input stream against the same immutable assignments.
    /// Its prefixes, held keys and timeouts never advance the original stream.
    pub fn independent(&self) -> Self {
        Self {
            map: self.map.clone(),
            pending: None,
            timeout: self.timeout,
            cancel_key: self.cancel_key.clone(),
            last: None,
        }
    }

    /// A child sequence has just yielded a held printable key. Keep the
    /// parent's text owner so this and subsequent repeats reach native input,
    /// even if the same stroke would otherwise start another shortcut.
    pub fn adopt_text_repeat(&mut self, child: &Self) -> bool {
        if let Some(parent) = &self.pending
            && parent.context.text
            && Arc::ptr_eq(&self.map, &child.map)
            && child.pending.is_none()
            && let Some((key, Some((_, Repeat::Text)))) = &child.last
        {
            self.last = Some((key.clone(), Some((parent.context.clone(), Repeat::Text))));
            return true;
        }
        false
    }

    /// Both prefixes were committed as text before the first held event.
    /// An unavailable short binding can also have become text even though
    /// the key was originally reserved for a command.
    pub fn finish_child_text(&mut self, child: &Self, owner: &Context) {
        self.cancel();
        if owner.text
            && Arc::ptr_eq(&self.map, &child.map)
            && let Some((key, _)) = &child.last
            && key.printable()
        {
            self.last = Some((key.clone(), Some((owner.clone(), Repeat::Text))));
        }
    }

    /// Fast path for the host before capturing a potentially expensive input snapshot.
    pub fn may_consume(&self, key: &Stroke) -> bool {
        self.pending.is_some() || self.last.is_some() || self.map.starting.contains(key)
    }

    pub fn replace(&mut self, mut map: Keymap) {
        self.cancel();
        // A refresh can enumerate providers in a different order. Preserve active peers
        // within a rank, without keeping stale definitions or overriding a stronger layer.
        for (keys, group) in &mut map.groups {
            if group.len() < 2 {
                continue;
            }
            let Some(previous) = self.map.groups.get(keys) else {
                continue;
            };
            group.sort_by_cached_key(|b| {
                let position = previous.iter().position(|old| {
                    old.enabled
                        && old.layer == b.layer
                        && old.command == b.command
                        && old.args == b.args
                        && old.project == b.project
                        && old.profile == b.profile
                        && old.mode == b.mode
                        && old.focus == b.focus
                        && old.modal == b.modal
                        && old.text == b.text
                        && old.when == b.when
                });
                (
                    std::cmp::Reverse(b.rank()),
                    b.install_order,
                    position.unwrap_or(usize::MAX),
                )
            });
        }
        self.map = Arc::new(map);
    }

    /// True when a prefix was removed. A held key stays suppressed until a fresh press.
    pub fn cancel(&mut self) -> bool {
        if let Some((_, owner)) = &mut self.last {
            *owner = None;
        }
        self.pending.take().is_some()
    }

    pub fn sync_context(&mut self, cx: &Context) -> bool {
        if self.pending.as_ref().is_some_and(|p| &p.context != cx)
            || self
                .last
                .as_ref()
                .and_then(|(_, owner)| owner.as_ref())
                .is_some_and(|(owner, repeat)| match repeat {
                    Repeat::Command => owner != cx,
                    // Once a hold has become typing, completion variables can
                    // change on every character without changing its recipient.
                    Repeat::Text => !cx.text || owner.mode != cx.mode || !owner.same_target(cx),
                })
        {
            self.cancel()
        } else {
            false
        }
    }

    pub fn prefix(&self) -> Option<&Sequence> {
        self.pending.as_ref().map(|p| &p.prefix)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.deadline)
    }

    pub fn delay(&self) -> Option<Duration> {
        self.pending.as_ref().map(|p| p.delay)
    }

    pub fn tracking_context(&self) -> bool {
        self.pending.is_some() || self.last.as_ref().is_some_and(|(_, owner)| owner.is_some())
    }

    pub fn candidates(&self) -> impl Iterator<Item = (&Sequence, &Binding)> {
        self.pending
            .iter()
            .flat_map(|p| self.map.candidates(&p.prefix, &p.context))
            .filter(|(_, b)| b.command.is_some())
    }

    /// A grammar may consume the prefix when no longer configured sequence
    /// (including an explicit mask) claims the next stroke in this context.
    pub fn unclaimed_prefix(&self, next: &Stroke, cx: &Context) -> Option<&Sequence> {
        let pending = self.pending.as_ref()?;
        if &pending.context != cx || self.cancel_key.as_ref() == Some(next) {
            return None;
        }
        let mut keys = pending.prefix.clone();
        keys.0.push(next.clone());
        self.map
            .candidates(&keys, cx)
            .next()
            .is_none()
            .then_some(&pending.prefix)
    }

    /// Continue a physical suffix that was already received while an outer
    /// binding was ambiguous. Its strokes must not be dispatched or recorded twice.
    pub fn resume_prefix(&mut self, prefix: Sequence, cx: &Context, now: Instant) -> bool {
        let Some(delay) = self.map.continuation_delay(&prefix, cx, self.timeout) else {
            return false;
        };
        self.pending = Some(Pending {
            prefix,
            context: cx.clone(),
            deadline: now.checked_add(delay).unwrap_or(now),
            delay,
        });
        true
    }

    /// Deliver timer events before new keys to preserve ordering even when the UI is busy.
    pub fn expire(&mut self, cx: &Context, now: Instant) -> Option<Decision<'_>> {
        if self.pending.as_ref()?.deadline > now {
            return None;
        }
        let pending = self.pending.take()?;
        if &pending.context != cx {
            return None;
        }
        Some(match self.map.resolve(&pending.prefix, cx) {
            Some(b) if b.command.is_some() => Decision::Invoke(b),
            _ => Decision::TimedOut,
        })
    }

    pub fn press(&mut self, key: Stroke, held: bool, cx: &Context, now: Instant) -> Decision<'_> {
        // Only a repeat or a continuation can use a previous owner. A new
        // sequence replaces it without comparing two full variable snapshots.
        if held || self.pending.is_some() {
            self.sync_context(cx);
        }
        if held {
            // A held printable prefix is ordinary auto-repeat, never a second press of jj.
            if matches!(&self.last, Some((last, Some((_, Repeat::Text)))) if *last == key) {
                self.pending = None;
                return Decision::Unmatched;
            }
            if self.pending.is_some() {
                return Decision::Suppressed;
            }
            if let Some((last, owner)) = &self.last
                && *last == key
            {
                if owner.is_some()
                    && let Some(binding) = self.map.resolve(&Sequence(vec![key]), cx)
                {
                    return Decision::Repeat(binding);
                }
                return Decision::Suppressed;
            }
            // A repeat that started under a different owner may never start a new binding.
            if !self.map.starting.contains(&key) {
                return Decision::Unmatched;
            }
            let sequence = Sequence(vec![key]);
            return if self.map.candidates(&sequence, cx).next().is_some() {
                Decision::Suppressed
            } else {
                Decision::Unmatched
            };
        }
        self.last = None;
        if self.pending.is_none() && !self.map.starting.contains(&key) {
            return Decision::Unmatched;
        }
        let mut prefix = self
            .pending
            .take()
            .map_or_else(|| Sequence(Vec::new()), |p| p.prefix);
        prefix.0.push(key);
        let typing = cx.text && prefix.0[0].printable();
        let exact = self
            .map
            .resolve(&prefix, cx)
            .filter(|b| !typing || b.command.is_some());
        let last = prefix.0.last().expect("appended stroke");
        if let Some(delay) = self.map.delay_for(&prefix, cx, self.timeout, exact) {
            let deadline = now.checked_add(delay).unwrap_or(now);
            let typed = typing && last.printable() && exact.is_none();
            self.last = Some((last.clone(), typed.then(|| (cx.clone(), Repeat::Text))));
            self.pending = Some(Pending {
                prefix,
                context: cx.clone(),
                deadline,
                delay,
            });
            return Decision::Pending;
        }
        if prefix.0.len() > 1 || exact.is_some() {
            let repeat = prefix.0.len() == 1 && exact.is_some_and(|b| b.command.is_some());
            self.last = Some((last.clone(), repeat.then(|| (cx.clone(), Repeat::Command))));
        }
        match exact {
            Some(b) if b.command.is_some() => Decision::Invoke(b),
            Some(_) => Decision::Masked,
            // A recorded Escape can be an explicit part of a sequence. It only
            // cancels when no assignment or continuation accepts it here.
            None if prefix.0.len() > 1 && self.cancel_key.as_ref() == Some(last) => {
                Decision::Cancelled
            }
            None if prefix.0.len() > 1 => Decision::Invalid,
            None => Decision::Unmatched,
        }
    }
}
