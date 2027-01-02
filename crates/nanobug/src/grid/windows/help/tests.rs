//! Shortcut navigation, filtering and popup geometry regressions.

use super::{
    HelpCommand,
    list::{HelpList, Scope},
};
use crate::{
    grid::render::{Metrics, Rect},
    ui::text::TextSpacing,
};
use gpui::{FontId, Keystroke, NoopTextSystem, point, px};
use nanobug::{
    animation::scroll::ScrollInput,
    i18n::{self, Locale},
};
use std::sync::Arc;

/// A rebound key can force compact mode even in a wide popup.
#[test]
fn footer_uses_measured_width_and_the_current_filter_mode() {
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
    let keys = super::HelpKeys {
        close: Some("Esc".into()),
        filter: Some("/".into()),
        clear: Some("Ctrl+L".into()),
        movement: [Some("j".into()), Some("k".into())],
        tabs: [
            Some("Ctrl+Shift+PageUp".into()),
            Some("Ctrl+Shift+PageDown".into()),
        ],
        buttons: [Some("Enter".into()), None],
        backspace: Some("Backspace".into()),
    };
    let wide = keys.footer(false, 200, &spacing);
    let width = wide.width();
    assert_eq!(wide.len(), 5);
    assert!(width > 72);
    let movement = format!("{}: j/k", i18n::text("help.hint_move"));
    let close = format!("{}: Esc", i18n::text("help.hint_close"));
    let exact = keys.footer(false, width, &spacing);
    assert_eq!(exact.visible(width).next(), Some(movement.as_str()));
    let compact = keys.footer(false, width - 1, &spacing);
    assert_eq!(compact.visible(width - 1).next(), Some(close.as_str()));
    let narrow = spacing.columns(&close);
    assert!(
        keys.footer(false, narrow, &spacing)
            .visible(narrow)
            .eq([close.as_str()])
    );
    let input = keys.footer(true, 200, &spacing);
    assert!(input.visible(200).eq([
        format!("{}: Enter", i18n::text("help.hint_apply")),
        format!(
            "{}: {}",
            i18n::text("help.hint_cancel"),
            i18n::text("palette.unbound")
        ),
        format!("{}: Backspace", i18n::text("help.hint_delete")),
    ]));
}

/// A search term present in the save/open and refresh descriptions of the current locale.
fn file_query() -> &'static str {
    match i18n::locale() {
        Locale::English => "FILE",
        Locale::SimplifiedChinese => "文件",
    }
}

/// Press a binding in `list` with a `height`-row viewport at `now` and apply its scroll intent.
fn press(list: &mut HelpList, key: &'static str, height: usize, now: f64) -> HelpCommand {
    let token = if key == "g g" {
        key.to_owned()
    } else {
        crate::ui::keys::stroke(&Keystroke::parse(key).unwrap())
            .unwrap()
            .to_string()
    };
    let action = super::HELP_KEYS.iter().find_map(|(keys, action)| {
        let keys: nanobug::shortcuts::bindings::Sequence = keys.parse().unwrap();
        (keys.to_string() == token).then_some(*action)
    });
    let command = action.map_or(HelpCommand::Ignore, |action| {
        list.operate(action, height, now)
    });
    match command {
        HelpCommand::Update(input) => {
            list.track(input, height, now);
        }
        HelpCommand::FinishFilter { cancel } => {
            list.finish_filter(cancel, now);
            list.track(ScrollInput::Advance, height, now);
        }
        _ => {}
    }
    command
}

/// The window and global lists stay separate, and only descriptions match a query.
#[test]
fn switch_scopes_and_filter_descriptions_from_the_keyboard() {
    let mut list = HelpList::new(true, true);
    let title = match i18n::locale() {
        Locale::English => "Explorer shortcuts",
        Locale::SimplifiedChinese => "文件管理器快捷键",
    };
    assert_eq!(list.window_title(), title);
    assert!(list.scope() == Scope::Window);
    assert!(!list.rows.iter().any(|(key, _)| *key == "F5"));
    for key in ["l", "right", "ctrl-shift-l", "ctrl-alt-right"] {
        assert!(matches!(press(&mut list, key, 10, 0.), HelpCommand::Ignore));
        assert!(list.scope() == Scope::Window);
    }
    press(&mut list, "ctrl-l", 10, 0.);
    assert!(list.scope() == Scope::Global);
    assert!(list.rows.iter().any(|(key, _)| *key == "F5"));
    for key in ["h", "left"] {
        assert!(matches!(press(&mut list, key, 10, 0.), HelpCommand::Ignore));
        assert!(list.scope() == Scope::Global);
    }
    for (key, scope) in [("ctrl-left", Scope::Window), ("ctrl-right", Scope::Global)] {
        assert!(matches!(
            press(&mut list, key, 10, 0.),
            HelpCommand::Update(_)
        ));
        assert!(list.scope() == scope);
    }

    press(&mut list, "/", 10, 0.);
    assert!(list.is_filtering());
    assert!(matches!(press(&mut list, "j", 10, 0.), HelpCommand::Ignore));
    list.commit_filter("F5", 0.);
    assert_eq!(list.len(), 0);
    list.commit_filter("🙂", 0.);
    for _ in 0..3 {
        press(&mut list, "backspace", 10, 0.);
    }
    list.commit_filter(file_query(), 0.);
    assert!(
        list.rows
            .contains(&("F5".into(), i18n::text("global_shortcuts.refresh").into()))
    );
    press(&mut list, "ctrl-h", 10, 0.);
    assert!(list.is_filtering());
    assert_eq!(list.query, file_query());
    assert!(list.rows.contains(&(
        "l / Enter".into(),
        i18n::text("manager_shortcuts.open").into()
    )));
    press(&mut list, "ctrl-right", 10, 0.);
    assert!(list.is_filtering());
    assert!(
        list.rows
            .contains(&("F5".into(), i18n::text("global_shortcuts.refresh").into()))
    );
    press(&mut list, "enter", 10, 0.);
    assert!(!list.is_filtering());
    press(&mut list, "ctrl-h", 10, 0.);
    assert!(list.rows.contains(&(
        "l / Enter".into(),
        i18n::text("manager_shortcuts.open").into()
    )));

    press(&mut list, "/", 10, 0.);
    list.commit_filter("不存在", 0.);
    assert_eq!(list.len(), 0);
    press(&mut list, "escape", 10, 0.);
    assert!(list.query.is_empty());
    assert_eq!(list.rows, HelpList::new(true, true).rows);
    assert!(matches!(
        press(&mut list, "escape", 10, 0.),
        HelpCommand::Update(_)
    ));
}

/// The localized titles remain separate click targets when the close button is visible.
#[test]
fn help_tab_targets_follow_localized_title_widths() {
    let metrics = Metrics {
        cw: 10.,
        lh: 21.,
        font_size: 16.,
        origin: point(px(14.), px(9.)),
    };
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 10.);
    let area = Rect {
        x: 2,
        y: 2,
        w: 56,
        h: 16,
    };
    let footer = super::HelpWindow::footer_bounds(area, metrics);
    let border = area.pixels(metrics).bottom() - px(metrics.lh * 0.5);
    assert_eq!(border - footer.bottom(), px(metrics.lh * 0.125));
    let list = HelpList::for_window(
        super::catalog::files(false, false),
        "picker.help_title",
        true,
    );
    let [_, (left_scope, left), (right_scope, right)] =
        list.tab_targets(area, metrics, &spacing, true);
    assert!(left_scope == Scope::Window && right_scope == Scope::Global);
    assert_eq!(left.top(), area.pixels(metrics).top());
    assert_eq!(
        left.size.width,
        px((spacing.columns(list.window_title()) + 1) as f32 * metrics.cw)
    );
    assert_eq!(right.left() - left.right(), px(2. * metrics.cw));
    assert_eq!(
        right.size.width,
        px((spacing.columns(i18n::text("help.global_title")) + 1) as f32 * metrics.cw)
    );
    let close = area.corner_controls(false).unwrap().close.pixels(metrics);
    assert!(right.right() < close.left());
}

#[test]
fn help_close_keys_respect_filter_input() {
    let mut list = HelpList::new(true, true);
    assert!(matches!(
        press(&mut list, "shift-x", 10, 0.),
        HelpCommand::Ignore
    ));
    assert!(matches!(press(&mut list, "q", 10, 0.), HelpCommand::Close));
    assert!(matches!(
        press(&mut list, "escape", 10, 0.),
        HelpCommand::Update(_)
    ));
    press(&mut list, "/", 10, 0.);
    for key in ["q", "x", "space"] {
        assert!(matches!(press(&mut list, key, 10, 0.), HelpCommand::Ignore));
    }
    assert!(matches!(
        press(&mut list, "escape", 10, 0.),
        HelpCommand::FinishFilter { cancel: true }
    ));
    assert!(!list.is_filtering());
}

/// Opening search over the selected bottom row preserves the rows above it.
#[test]
fn search_covers_the_last_visible_row_without_scrolling() {
    let mut list = HelpList::new(false, true);
    let height = list.len();
    press(&mut list, "shift-g", height, 0.);
    assert_eq!(list.selected, height - 1);

    press(&mut list, "/", height - 1, 0.);
    assert_eq!(list.scroll.y().target(), 0);
    assert_eq!(list.scroll.y().position(), 0.);
    press(&mut list, "escape", height, 0.);
    assert_eq!(list.selected, height - 1);
    assert_eq!(list.scroll.y().position(), 0.);
}

/// Page keys move the selection by the visible row count, then reveal it smoothly.
#[test]
fn page_keys_use_the_editors_row_distance() {
    let mut list = HelpList::new(false, true);
    let height = 8;
    list.track(ScrollInput::Advance, height, 0.);
    press(&mut list, "pagedown", height, 0.);
    assert_eq!(list.selected, 8);
    assert_eq!(list.scroll.y().target(), 4);
    list.track(ScrollInput::Advance, height, 0.03);
    assert!(list.scroll.y().fraction() > 0.);
    list.track(ScrollInput::Advance, height, 0.5);
    assert_eq!(list.scroll.y().position(), 4.);
    press(&mut list, "pageup", height, 0.5);
    assert_eq!(list.selected, 0);
}

#[test]
fn refreshing_bindings_preserves_a_scrolling_help_page_until_its_matches_change() {
    let mut list = HelpList::for_window(Vec::new(), "help.editor_title", true);
    let mut keys: Vec<_> = (1..=12)
        .map(|n| (format!("F{n}"), format!("Move {n}")))
        .collect();
    let publish = |list: &mut HelpList, rows| {
        list.replace_commands(false, &Default::default(), Vec::new(), rows, Vec::new());
    };
    publish(&mut list, keys.clone());
    press(&mut list, "/", 8, 0.);
    list.commit_filter("MOVE", 0.);
    press(&mut list, "enter", 8, 0.);
    press(&mut list, "pagedown", 8, 0.);
    list.track(ScrollInput::Advance, 8, 0.03);
    let position = list.scroll.y().position();
    assert!(position > 0. && position < 4.);
    keys.push(("F13".into(), "Copy".into()));
    publish(&mut list, keys.clone());
    assert_eq!(list.selected, 8);
    assert_eq!(list.scroll.y().position(), position);
    assert_eq!(list.scroll.y().target(), 4);
    list.track(ScrollInput::Advance, 8, 0.5);
    assert_eq!(list.scroll.y().position(), 4.);

    keys[8].0 = "F14".into();
    publish(&mut list, keys.clone());
    assert_eq!(list.rows[8], ("F14".into(), "Move 9".into()));
    assert_eq!(list.len(), 12);
    press(&mut list, "shift-g", 8, 0.5);
    keys.drain(1..12);
    publish(&mut list, keys);
    assert_eq!(list.rows, [("F1".into(), "Move 1".into())]);
    assert_eq!(list.selected, 0);
    assert_eq!(list.scroll.y().target(), 0);
    assert_eq!(list.scroll.y().position(), 0.);
    publish(&mut list, vec![("F13".into(), "Copy".into())]);
    assert_eq!(list.len(), 0);
    assert_eq!(list.scroll.y().target(), 0);
}

/// Read-only Normal jumps work, while editing commands and retired chords stay local and inert.
#[test]
fn normal_jumps_are_available_without_editor_modes() {
    let mut list = HelpList::new(false, true);
    let last = list.len() - 1;
    press(&mut list, "shift-g", 10, 0.);
    assert_eq!(list.selected, last);
    press(&mut list, "g g", 10, 0.);
    assert_eq!(list.selected, 0);
    for key in ["1", "2", "shift-g"] {
        press(&mut list, key, 10, 0.);
    }
    assert_eq!(list.selected, 11);
    for key in ["3", "g g"] {
        press(&mut list, key, 10, 0.);
    }
    assert_eq!(list.selected, 2);
    for key in ["ctrl-j", "ctrl-k", "i", "v", "shift-v", ":", "d", "x"] {
        assert!(matches!(press(&mut list, key, 10, 0.), HelpCommand::Ignore));
    }
    assert!(list.scope() == Scope::Vim);
    assert_eq!(list.selected, 2);
    assert_eq!(list.len(), last + 1);
    assert!(!list.is_filtering());

    press(&mut list, "/", 10, 0.);
    list.commit_filter(file_query(), 0.);
    press(&mut list, "enter", 10, 0.);
    assert!(list.len() > 1);
    press(&mut list, "shift-n", 10, 0.);
    assert_eq!(list.selected, list.len() - 1);
    press(&mut list, "n", 10, 0.);
    assert_eq!(list.selected, 0);
}

/// Numeric row commands move the caret by the whole count, revealing the fourth row at either edge.
#[test]
fn counted_motion_reveals_the_selection_with_editor_margins() {
    let mut list = HelpList::new(false, true);
    let height = 10;
    list.track(ScrollInput::Advance, height, 0.);
    for key in ["1", "2", "j"] {
        press(&mut list, key, height, 0.);
    }
    assert_eq!(list.selected, 12);
    assert_eq!(list.scroll.y().target() + height - 4, list.selected);
    list.track(ScrollInput::Advance, height, 0.5);
    for key in ["7", "k"] {
        press(&mut list, key, height, 0.5);
    }
    assert_eq!(list.selected, 5);
    assert_eq!(list.scroll.y().target() + 3, list.selected);
}

#[test]
fn wrapped_rows_move_by_binding_and_escape_clears_confirmed_filter() {
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 10.);
    let mut list = HelpList::new(false, true);
    list.reflow(32, &spacing);
    assert!(list.line_count() > list.len());
    press(&mut list, "j", 10, 0.);
    let start = list.selected_line();
    press(&mut list, "j", 10, 0.);
    assert!(list.selected_line() > start + 2);
    let end = list.selected_line();
    press(&mut list, "k", 10, 0.);
    assert_eq!(list.selected_lines(), start..end - 1);
    assert_eq!(list.binding_at(start - 1), None);
    assert_eq!(list.binding_at(end - 2), Some(1));
    assert_eq!(list.binding_at(end - 1), None);
    assert_eq!(list.binding_at(end), Some(2));
    list.scroll.y_mut().snap(0, 0.);
    let rules = list.separators(end + 1).collect::<Vec<_>>();
    assert_eq!(rules, [start as f32 - 0.5, end as f32 - 0.5]);
    press(&mut list, "j", 10, 0.);
    assert_eq!(list.entry_at(start + 1), 1);
    press(&mut list, "k", 10, 0.);
    assert_eq!(list.selected_line(), start);
    press(&mut list, "/", 10, 0.);
    list.commit_filter("unmatched123", 0.);
    press(&mut list, "enter", 10, 0.);
    assert_eq!(list.len(), 0);
    press(&mut list, "escape", 10, 0.);
    assert!(!list.rows.is_empty() && list.query.is_empty());
}

#[test]
fn editor_tabs_share_filter_and_cover_registered_keys() {
    let mut list = HelpList::new(false, true);
    assert!(list.scope() == Scope::Vim);
    let metrics = Metrics {
        cw: 10.,
        lh: 21.,
        font_size: 16.,
        origin: point(px(0.), px(0.)),
    };
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 10.);
    let tabs = list.tab_targets(
        Rect {
            x: 0,
            y: 0,
            w: 98,
            h: 32,
        },
        metrics,
        &spacing,
        false,
    );
    assert!(tabs.iter().all(|(_, bounds)| !bounds.is_empty()));
    assert!(
        tabs.windows(2)
            .all(|pair| pair[0].1.right() <= pair[1].1.left())
    );
    let mut all = list.rows.clone();
    for key in [
        "ciw",
        "q",
        "@",
        "Q",
        "r",
        "R",
        "gU",
        "zA",
        "[d",
        "]d",
        "iw",
        "aw",
        "Ctrl+x Ctrl+o",
    ] {
        assert!(
            list.rows
                .iter()
                .any(|(k, _)| k.split(" / ").any(|s| s == key)),
            "missing {key}"
        );
    }
    for expected in [Scope::Window, Scope::Global] {
        press(&mut list, "ctrl-l", 12, 0.);
        assert!(list.scope() == expected);
        all.extend(list.rows.clone());
    }
    assert!(
        all.iter()
            .all(|(k, d)| !k.to_lowercase().contains("<leader>") && !k.is_empty() && !d.is_empty())
    );
    for (key, _, _) in nanobug::vim::shortcuts::examples() {
        let label = match key {
            "Left" => "←",
            "Right" => "→",
            "Up" => "↑",
            "Down" => "↓",
            "\\" => continue,
            _ => key,
        };
        assert!(
            all.iter().any(|(k, _)| k.split(" / ").any(|s| s == label)),
            "missing {label}"
        );
    }
    press(&mut list, "/", 10, 0.);
    list.commit_filter("no-such-text-123", 0.);
    for expected in [Scope::Window, Scope::Vim] {
        press(&mut list, "ctrl-h", 10, 0.);
        assert!(list.scope() == expected && list.is_filtering() && list.rows.is_empty());
    }
    press(&mut list, "escape", 10, 0.);
    assert!(!list.rows.is_empty());
}
