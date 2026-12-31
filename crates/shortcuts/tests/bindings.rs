//! The host and configuration editor use the same public key interpretation.
use nanobug_shortcuts::bindings::{Modifiers, Sequence, Stroke};

#[test]
fn losing_plugin_prefix_does_not_hide_an_independent_sibling() {
    use nanobug_shortcuts::bindings::{Binding, Context, Keymap, Layer, Reason};
    let plugin = |keys, command, order| {
        let mut key = Binding::new(Layer::Plugin, keys, command).unwrap();
        key.install_order = Some(order);
        key
    };
    let earlier = plugin("<Leader> g", "second.group", 2);
    let sibling = plugin("<Leader> g g", "third.open", 3);
    let owner = Context::default();
    let root = "Space g".parse().unwrap();
    let leaf = "Space g g".parse().unwrap();
    for winner in [
        plugin("<Leader> g a", "first.inspect", 1),
        Binding::new(Layer::User, "<Leader> g a", "missing.inspect").unwrap(),
    ] {
        let keys = Keymap::new([earlier.clone(), sibling.clone(), winner]);
        assert!(keys.resolve(&root, &owner).is_none());
        assert_eq!(
            keys.resolve(&leaf, &owner)
                .and_then(|key| key.command.as_deref()),
            Some("third.open")
        );
        assert_eq!(keys.explain(&leaf, &owner)[0].reason, Reason::Selected);
        assert_eq!(keys.effective(&owner).count(), 2);
    }
}

#[test]
fn native_and_config_keys_keep_physical_differences() {
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    for (raw, mods, configured, displayed) in [
        ("f8", Modifiers::default(), "F8", "F8"),
        ("F24", shift, "shift+f24", "Shift+F24"),
        ("escape", Modifiers::default(), "Esc", "Escape"),
        ("a", shift, "A", "A"),
        ("A", Modifiers::default(), "a", "a"),
        ("6", shift, "^", "^"),
        ("+", ctrl, "ctrl++", "Ctrl++"),
        ("break", ctrl, "Ctrl+Break", "Ctrl+Break"),
        (
            "g",
            Modifiers {
                shift: true,
                ..ctrl
            },
            "SHIFT+Ctrl+G",
            "Ctrl+Shift+g",
        ),
    ] {
        let key = Stroke::from_platform(raw, mods).unwrap();
        assert_eq!(key, configured.parse().unwrap(), "{raw}");
        assert_eq!(key.to_string(), displayed);
    }
    assert_ne!("Ctrl+6".parse::<Stroke>(), "Ctrl+^".parse());
    assert_ne!("Ctrl+i".parse::<Stroke>(), "Tab".parse());
    assert_ne!("Ctrl+a".parse::<Stroke>(), "Ctrl+Shift+a".parse());
    assert_eq!(
        "<Leader> w F8".parse::<Sequence>().unwrap().to_string(),
        "<Leader> w F8"
    );
    for invalid in ["", "F25", "f0", "shift+ctrl+ctrl+a", "f8 alt+", "NoSuchKey"] {
        assert!(invalid.parse::<Sequence>().is_err(), "{invalid}");
    }
}

use nanobug_shortcuts::bindings::{Binding, Context, Keymap, Layer};

#[test]
fn each_layer_can_override_the_lower_layers_in_its_own_scope() {
    use Layer::*;
    let mut bindings = vec![];
    let mut cx = Context {
        project: Some(7),
        project_enabled: true,
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    let key = "F8".parse().unwrap();
    for (layer, id) in [
        (Host, "host.last"),
        (Plugin, "addon.example"),
        (Profile, "editor.move"),
        (User, "workspace.toggle_fullscreen"),
        (Project, "project.open"),
        (Session, "session.open"),
    ] {
        let mut entry = Binding::new(layer, "F8", id)
            .unwrap()
            .focus("editor")
            .mode("normal");
        if layer == Project {
            entry.project = Some(7);
        }
        bindings.push(entry);
        let map = Keymap::new(bindings.clone());
        assert_eq!(map.resolve(&key, &cx).unwrap().command.as_deref(), Some(id));
        if layer == Project {
            for (project, enabled) in [(Some(8), true), (Some(7), false)] {
                cx.project = project;
                cx.project_enabled = enabled;
                assert_eq!(
                    map.resolve(&key, &cx).unwrap().command.as_deref(),
                    Some("workspace.toggle_fullscreen")
                );
            }
            cx.project = Some(7);
            cx.project_enabled = true;
        }
    }
    bindings.push(
        Binding::new(Session, "F8", "menu.next")
            .unwrap()
            .modal("menu"),
    );
    let map = Keymap::new(bindings);
    cx.modal = Some("menu");
    assert_eq!(
        map.resolve(&key, &cx).unwrap().command.as_deref(),
        Some("menu.next")
    );
    cx.modal = None;
    cx.focus = "explorer";
    assert!(map.resolve(&key, &cx).is_none());
    cx.focus = "editor";
    cx.mode = "insert";
    assert!(map.resolve(&key, &cx).is_none());
}

use nanobug_shortcuts::bindings::Reason;
use serde_json::json;

#[test]
fn profile_conflicts_and_unbinding_leave_one_effective_primary_key() {
    use Layer::*;
    let mut incumbent = Binding::new(User, "F8", "buffer.pin")
        .unwrap()
        .profile("work");
    incumbent.args = json!({"pinned":false});
    incumbent.primary = true;
    let mut disabled = Binding::new(Session, "F8", "workspace.quit").unwrap();
    disabled.enabled = false;
    let map = Keymap::new([
        Binding::new(User, "F8", "tab.close").unwrap(),
        incumbent,
        Binding::new(User, "F8", "project.close")
            .unwrap()
            .profile("work"),
        disabled,
        Binding::new(Plugin, "F8", "plugin.open").unwrap(),
        Binding::new(User, "F7", "buffer.pin").unwrap(),
        Binding::new(Profile, "F6", "buffer.pin").unwrap(),
        Binding::unbind(Project, "F6").unwrap().project(7),
    ]);
    let key = "F8".parse().unwrap();
    let mut cx = Context {
        project: Some(7),
        project_enabled: true,
        ..Default::default()
    };
    assert_eq!(
        map.resolve(&key, &cx).unwrap().command.as_deref(),
        Some("tab.close")
    );
    cx.profile = "work".into();
    assert_eq!(
        map.resolve(&key, &cx).unwrap().args,
        json!({"pinned":false})
    );
    assert_eq!(map.primary("buffer.pin", &cx).unwrap().to_string(), "F8");
    assert_eq!(map.effective(&cx).count(), 2);
    assert!(
        map.resolve(&"F6".parse().unwrap(), &cx)
            .unwrap()
            .command
            .is_none()
    );
    let reasons: Vec<_> = map
        .explain(&key, &cx)
        .into_iter()
        .map(|d| (d.layer, d.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            (Session, Reason::Disabled),
            (User, Reason::Selected),
            (User, Reason::Conflict),
            (User, Reason::Generic),
            (Plugin, Reason::LowerPriority),
        ]
    );
}

use nanobug_shortcuts::bindings::When;

#[test]
fn when_is_compiled_and_plugin_variables_are_scoped_and_fail_closed() {
    let binding = Binding::new(Layer::User, "F8", "buffer.pin")
        .unwrap()
        .when(
            r#"focus == "editor" && (mode != "insert" || vim.pending) && !plugin.acme.tools.busy"#,
        )
        .unwrap();
    let map = Keymap::new([binding]);
    let key = "F8".parse().unwrap();
    let mut cx = Context {
        project: Some(7),
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    cx.variables
        .set_plugin(8, "acme.tools", "busy", false)
        .unwrap();
    cx.variables.set_plugin(7, "acme", "busy", false).unwrap();
    assert!(
        cx.variables
            .set_plugin(7, "acme", "tools.busy", false)
            .is_err()
    );
    assert_eq!(map.explain(&key, &cx)[0].reason, Reason::UnknownVariable);
    assert!(map.resolve(&key, &cx).is_none());
    cx.variables
        .set_plugin(7, "acme.tools", "busy", false)
        .unwrap();
    assert!(map.resolve(&key, &cx).is_some());
    cx.variables
        .set_plugin(7, "acme.tools", "busy", true)
        .unwrap();
    assert_eq!(map.explain(&key, &cx)[0].reason, Reason::Condition);
    cx.project = Some(8);
    assert!(map.resolve(&key, &cx).is_some());
    cx.variables.remove_plugin(8, "acme.tools");
    assert!(map.resolve(&key, &cx).is_none());
    for bad in [
        "",
        "a &&",
        "(a",
        "a || && b",
        "a.b()",
        "a == 123",
        "a..b",
        "!",
        "a && true false",
        "a = true",
        "a == '",
    ] {
        assert!(bad.parse::<When>().is_err(), "{bad}");
    }
    assert_eq!("a && )".parse::<When>().unwrap_err().offset, 5);
}

use nanobug_shortcuts::bindings::{Decision, Resolver};
use std::time::{Duration, Instant};

#[test]
fn longest_match_keeps_only_the_active_prefix_and_uses_the_exact_deadline() {
    let mut short = Binding::new(Layer::User, "F8", "buffer.pin").unwrap();
    short.timeout = Some(Duration::from_millis(40));
    let long = Binding::new(Layer::User, "F8 F9", "workspace.toggle_fullscreen").unwrap();
    let mut resolver = Resolver::new(Keymap::new([short.clone(), long.clone()]));
    let start = Instant::now();
    let cx = Context::default();
    let f8 = || "F8".parse().unwrap();
    assert!(matches!(
        resolver.press(f8(), false, &cx, start),
        Decision::Pending
    ));
    let deadline = start + Duration::from_millis(40);
    assert_eq!(resolver.deadline(), Some(deadline));
    let choices: Vec<_> = resolver
        .candidates()
        .map(|(seq, _)| seq.to_string())
        .collect();
    assert_eq!(choices, ["F8", "F8 F9"]);
    assert!(
        resolver
            .expire(&cx, deadline - Duration::from_nanos(1))
            .is_none()
    );
    assert!(
        matches!(resolver.expire(&cx, deadline), Some(Decision::Invoke(b)) if b.command == short.command)
    );
    assert!(resolver.expire(&cx, deadline).is_none());
    resolver.press(f8(), false, &cx, deadline);
    assert!(
        matches!(resolver.press("f9".parse().unwrap(), false, &cx, deadline), Decision::Invoke(b) if b.command == long.command)
    );
    assert!(resolver.deadline().is_none());
    short.immediate = true;
    resolver.replace(Keymap::new([short.clone(), long]));
    assert!(
        matches!(resolver.press(f8(), false, &cx, deadline), Decision::Invoke(b) if b.command == short.command)
    );
    assert!(resolver.deadline().is_none());
}

#[test]
fn unbinding_a_text_sequence_releases_its_printable_prefix() {
    let cx = Context {
        mode: "insert",
        text: true,
        ..Default::default()
    };
    let mut r = Resolver::new(Keymap::new([
        Binding::new(Layer::Profile, "j j", "vim.leave_insert")
            .unwrap()
            .mode("insert"),
        Binding::unbind(Layer::User, "j j").unwrap().mode("insert"),
        Binding::new(Layer::User, "j k", "buffer.pin")
            .unwrap()
            .focus("explorer")
            .mode("insert"),
    ]));
    assert!(matches!(
        r.press("j".parse().unwrap(), false, &cx, Instant::now()),
        Decision::Unmatched
    ));
    assert!(r.deadline().is_none());
}

#[test]
fn repeating_text_survives_completion_updates_but_never_changes_owners() {
    let mut owner = Context {
        focus: "editor",
        mode: "insert",
        text: true,
        ..Default::default()
    };
    let mut resolver = Resolver::new(Keymap::new([Binding::new(
        Layer::User,
        "j j",
        "execution.cancel",
    )
    .unwrap()
    .mode("insert")]));
    let now = Instant::now();
    let j = || "j".parse().unwrap();
    assert!(matches!(
        resolver.press(j(), false, &owner, now),
        Decision::Pending
    ));
    assert!(matches!(
        resolver.press(j(), true, &owner, now),
        Decision::Unmatched
    ));
    owner
        .variables
        .set_host("completion_pending", true)
        .unwrap();
    assert!(matches!(
        resolver.press(j(), true, &owner, now),
        Decision::Unmatched
    ));
    owner.document += 1;
    assert!(matches!(
        resolver.press(j(), true, &owner, now),
        Decision::Suppressed
    ));
}

#[test]
fn leader_mismatch_cancellation_and_repeat_never_run_a_fresh_command() {
    let map = Keymap::new([
        Binding::new(Layer::User, "<Leader> w f", "workspace.toggle_fullscreen").unwrap(),
        Binding::new(Layer::User, "F8", "buffer.pin").unwrap(),
        Binding::new(Layer::Session, "Esc", "picker.close").unwrap(),
        Binding::unbind(Layer::Session, "F7").unwrap(),
    ]);
    let mut r = Resolver::new(map);
    let mut cx = Context::default();
    let now = Instant::now();
    let key = |s: &str| s.parse().unwrap();
    assert!(matches!(
        r.press(key("Space"), false, &cx, now),
        Decision::Pending
    ));
    assert!(matches!(
        r.press(key("Space"), true, &cx, now),
        Decision::Suppressed
    ));
    assert!(matches!(
        r.press(key("w"), false, &cx, now),
        Decision::Pending
    ));
    assert!(matches!(
        r.press(key("F8"), false, &cx, now),
        Decision::Invalid
    ));
    assert!(r.prefix().is_none());
    assert!(matches!(
        r.press(key("F8"), true, &cx, now),
        Decision::Suppressed
    ));
    r.press(key("Space"), false, &cx, now);
    assert!(matches!(
        r.press(key("Esc"), false, &cx, now),
        Decision::Cancelled
    ));
    assert!(matches!(
        r.press(key("Esc"), false, &cx, now),
        Decision::Invoke(_)
    ));
    r.press(key("Space"), false, &cx, now);
    cx.pane = 9;
    assert!(r.sync_context(&cx));
    assert!(r.deadline().is_none());
    assert!(matches!(
        r.press(key("w"), false, &cx, now),
        Decision::Unmatched
    ));
    assert!(matches!(
        r.press(key("F7"), false, &cx, now),
        Decision::Masked
    ));
    assert!(matches!(
        r.press(key("F8"), false, &cx, now),
        Decision::Invoke(_)
    ));
    assert!(matches!(
        r.press(key("F8"), true, &cx, now),
        Decision::Repeat(_)
    ));
    cx.mode = "insert";
    assert!(matches!(
        r.press(key("F8"), true, &cx, now),
        Decision::Suppressed
    ));
    cx.mode = "";
    assert!(matches!(
        r.press(key("F8"), true, &cx, now),
        Decision::Suppressed
    ));
    r.press(key("Space"), false, &cx, now);
    assert!(matches!(
        r.expire(&cx, now + Duration::from_secs(2)),
        Some(Decision::TimedOut)
    ));
    assert!(r.candidates().next().is_none());
}

#[test]
fn plugin_reload_does_not_steal_a_tied_key_or_revive_a_pending_sequence() {
    let existing = Binding::new(Layer::Plugin, "F8", "installed.run").unwrap();
    let incoming = Binding::new(Layer::Plugin, "F8", "added.run").unwrap();
    let long = Binding::new(Layer::User, "F8 F9", "user.run").unwrap();
    let cx = Context::default();
    let mut resolver = Resolver::new(Keymap::new([existing.clone(), long]));
    let now = Instant::now();
    resolver.press("F8".parse().unwrap(), false, &cx, now);
    resolver.replace(Keymap::new([incoming.clone(), existing]));
    assert!(resolver.expire(&cx, now + Duration::from_secs(2)).is_none());
    assert!(
        matches!(resolver.press("F8".parse().unwrap(), false, &cx, now),
        Decision::Invoke(binding) if binding.command.as_deref() == Some("installed.run"))
    );
    resolver.replace(Keymap::new([incoming]));
    assert!(
        matches!(resolver.press("F8".parse().unwrap(), false, &cx, now),
        Decision::Invoke(binding) if binding.command.as_deref() == Some("added.run"))
    );
}

#[test]
fn unreachable_bindings_are_explained_and_do_not_advertise_a_shortcut() {
    let mut prefix = Binding::new(Layer::Session, "F8", "workspace.toggle_fullscreen").unwrap();
    prefix.immediate = true;
    let mut dormant = Binding::new(Layer::User, "F8 F9", "buffer.pin").unwrap();
    dormant.origin = Some("user.toml#2".into());
    let map = Keymap::new([prefix, dormant]);
    let cx = Context::default();
    let keys = "F8 F9".parse().unwrap();
    assert!(map.resolve(&keys, &cx).is_none());
    assert!(map.primary("buffer.pin", &cx).is_none());
    let trace = map.explain_prefix(&"F8".parse().unwrap(), &cx);
    assert_eq!(trace[0].reason, Reason::Selected);
    assert_eq!(trace[1].origin, Some("user.toml#2"));
    assert_eq!(trace[1].reason, Reason::ImmediatePrefix);
}

#[test]
fn assigned_continuation_timeout_survives_default_shorter_binding_and_back_navigation() {
    use nanobug_shortcuts::bindings::{Binding, Context, Keymap, Layer};
    let owner = Context::default();
    let start = Instant::now();
    let prefix = "F7".parse::<Sequence>().unwrap();
    let timeout = Duration::from_secs(5);
    let mut long = Binding::new(Layer::User, "F7 0 1", "buffer.pin").unwrap();
    long.timeout = Some(timeout);
    for (explicit, expected) in [
        (None, timeout),
        (Some(Duration::from_millis(320)), Duration::from_millis(320)),
    ] {
        let mut short = Binding::new(Layer::Profile, "F7", "cursor.reload").unwrap();
        short.timeout = explicit;
        let mut resolver = Resolver::new(Keymap::new([short, long.clone()]));
        assert_eq!(
            resolver
                .map()
                .continuation_delay(&prefix, &owner, resolver.timeout),
            Some(expected)
        );
        assert!(matches!(
            resolver.press("F7".parse().unwrap(), false, &owner, start),
            Decision::Pending
        ));
        assert_eq!(resolver.deadline(), Some(start + expected));
        assert!(
            resolver
                .expire(&owner, start + expected - Duration::from_millis(1))
                .is_none()
        );
        assert!(resolver.resume_prefix(prefix.clone(), &owner, start + expected));
        assert_eq!(resolver.deadline(), Some(start + expected + expected));
        assert!(
            matches!(resolver.expire(&owner,start+expected+expected), Some(Decision::Invoke(item)) if item.command.as_deref()==Some("cursor.reload"))
        );
    }
}
