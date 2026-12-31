//! Post only to the hidden test window. Keep the desktop focus and keyboard state untouched.
use super::{
    Focus, Workspace, fields::session_keys, json, plain::set_vim, run_key_test, text::hwnd,
};
use anyhow::{Result, ensure};
use gpui::{AppContext, AsyncApp, EntityInputHandler, WindowHandle};
use nanobug::vim::Mode;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::{
    Input::{
        Ime::{ImmGetContext, ImmReleaseContext},
        KeyboardAndMouse::{
            GetFocus, VK_DOWN, VK_ESCAPE, VK_F8, VK_F9, VK_F11, VK_I, VK_J, VK_L, VK_Q, VK_RETURN,
            VK_UP, VK_V, VK_X,
        },
    },
    WindowsAndMessaging::{PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_PAINT},
};

mod text_toolbar;

struct Input {
    handle: WindowHandle<Workspace>,
    hwnd: isize,
}

impl Input {
    fn new(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<Self> {
        // Publish the input handler once. Subsequent transitions use the real message pump.
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        let hwnd = handle.update(app, |_, w, _| hwnd(w))??;
        Ok(Self { handle, hwnd })
    }

    fn post(&self, message: u32, value: impl Into<usize>, flags: isize) -> Result<()> {
        ensure!(
            unsafe { PostMessageW(self.hwnd as _, message, value.into(), flags) } != 0,
            "posting {message:#x} to the test window: {}",
            std::io::Error::last_os_error()
        );
        Ok(())
    }

    fn keys(&self, keys: &[u16]) -> Result<()> {
        for &key in keys {
            self.post(WM_KEYDOWN, key, 1)?;
            self.post(WM_KEYUP, key, 0xc0000001u32 as isize)?;
        }
        Ok(())
    }

    fn chars(&self, text: &str) -> Result<()> {
        for unit in text.encode_utf16() {
            self.post(WM_CHAR, unit, 1)?;
        }
        Ok(())
    }

    fn wheel_at_editor(&self, app: &mut AsyncApp) -> Result<(u32, isize)> {
        use windows_sys::Win32::{
            Foundation::POINT,
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::{SPI_GETWHEELSCROLLLINES, SystemParametersInfoW},
        };
        let mut point = self.handle.update(app, |ws, w, _| {
            let center = ws.active_editor_area().pixels(ws.metrics).center();
            POINT {
                x: (f32::from(center.x) * w.scale_factor()).round() as i32,
                y: (f32::from(center.y) * w.scale_factor()).round() as i32,
            }
        })?;
        let mut lines = 0u32;
        ensure!(
            unsafe {
                SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0)
            } != 0
        );
        ensure!(lines > 0, "Windows vertical wheel scrolling is disabled");
        ensure!(unsafe { ClientToScreen(self.hwnd as _, &mut point) } != 0);
        let x = i16::try_from(point.x)?;
        let y = i16::try_from(point.y)?;
        Ok((lines, (isize::from(x) & 0xffff) | (isize::from(y) << 16)))
    }

    fn wheel(&self, position: isize, delta: i16) -> Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL;
        self.post(WM_MOUSEWHEEL, usize::from(delta as u16) << 16, position)
    }

    async fn wait(
        &self,
        app: &mut AsyncApp,
        step: &str,
        text: bool,
        ready: impl Fn(&Workspace) -> bool,
    ) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let done = self.handle.update(app, |ws, w, _| -> Result<bool> {
                let hwnd = self.hwnd as _;
                ensure!(
                    !w.is_window_active() && unsafe { GetFocus() } != hwnd,
                    "{step}: test window gained focus"
                );
                let context = unsafe { ImmGetContext(hwnd) };
                let attached = !context.is_null();
                if attached {
                    ensure!(unsafe { ImmReleaseContext(hwnd, context) } != 0);
                }
                if attached == text && ws.accepts_native_text() == text && ready(ws) {
                    return Ok(true);
                }
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                let scroll = ws
                    .help
                    .list
                    .as_ref()
                    .map_or_else(|| editor.buffer().scroll.y(), |list| list.scroll.y());
                ensure!(
                    Instant::now() < deadline,
                    "{step}: expected text input={text}, HIMC attached={attached}, accepts={}, \
                     mode={:?}, cursor={}, modal={:?}, filtering={}, preedit={}, scroll={} -> {}",
                    ws.accepts_native_text(),
                    vim.mode,
                    vim.doc.cursor,
                    ws.shortcut_modal(),
                    ws.help.is_filtering(),
                    ws.has_active_composition(),
                    scroll.position(),
                    scroll.target(),
                );
                // Windows does not automatically paint a hidden HWND. Let GPUI run the pending
                // frame callbacks instead of advancing the model or changing its clock here.
                if scroll.is_active() {
                    self.post(WM_PAINT, 0u16, 0)?;
                }
                Ok(false)
            })??;
            if done {
                return Ok(());
            }
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
    }
}

#[test]
#[ignore = "requires an offscreen Windows window with an IMM input context"]
fn native_ime_follows_editor_and_filter_across_queued_keys() -> Result<()> {
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        input
            .wait(app, "normal", false, |ws| {
                ws.projects.active().editor.vim().mode == Mode::Normal
            })
            .await?;
        input.keys(&[VK_I])?;
        input
            .wait(app, "insert", true, |ws| {
                ws.projects.active().editor.vim().mode == Mode::Insert
            })
            .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            // Stage preedit at the GPUI boundary, then queue Escape and the first visual command.
            ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
            ensure!(ws.marked_text_range(w, cx) == Some(0..5));
            Ok(())
        })??;
        input.keys(&[VK_ESCAPE, VK_V, VK_L])?;
        input
            .wait(app, "visual selection", false, |ws| {
                let vim = ws.projects.active().editor.vim();
                vim.mode == Mode::Visual && vim.selection_text().as_deref() == Some("ab")
            })
            .await?;
        input.keys(&[VK_ESCAPE])?;
        input
            .wait(app, "normal after selection", false, |ws| {
                ws.projects.active().editor.vim().mode == Mode::Normal
            })
            .await?;
        handle.update(app, |ws, w, cx| {
            ensure!(ws.marked_text_range(w, cx).is_none());
            session_keys(
                ws,
                json!([
                    {"keys":"F8","command":"shortcuts.open"},
                    {"keys":"F9","command":"shortcuts.filter","modal":"help"}
                ]),
                w,
                cx,
            )
        })??;
        input.keys(&[VK_F8, VK_F9])?;
        input
            .wait(app, "help filter", true, |ws| ws.help.is_filtering())
            .await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx);
            ensure!(ws.marked_text_range(w, cx) == Some(0..2));
            Ok(())
        })??;
        input.keys(&[VK_ESCAPE, VK_J])?;
        input
            .wait(app, "first list move", false, |ws| {
                !ws.help.is_filtering()
                    && ws.help.list.as_ref().is_some_and(|list| list.selected == 1)
            })
            .await?;
        input.keys(&[VK_F9])?;
        input
            .wait(app, "reopened filter", true, |ws| {
                ws.help.is_filtering() && !ws.has_active_composition()
            })
            .await?;
        input.keys(&[VK_ESCAPE, VK_Q])?;
        input
            .wait(app, "back to document", false, |ws| !ws.help.is_open())
            .await?;
        handle.update(app, |ws, w, cx| set_vim(ws, false, w, cx))??;
        input
            .wait(app, "plain editor", true, |ws| {
                let vim = ws.projects.active().editor.vim();
                vim.mode == Mode::Plain && vim.doc.text == "abcd" && !ws.has_active_composition()
            })
            .await?;
        let cursor = handle.update(app, |ws, _, _| ws.projects.active().editor.vim().doc.cursor)?;
        let mut expected = "abcd".to_owned();
        expected.insert(cursor, '中');
        input.chars("中")?;
        input
            .wait(app, "plain editor commit", true, |ws| {
                ws.projects.active().editor.vim().doc.text == expected
            })
            .await
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_char_preserves_committed_text_and_rebound_save_flushes_a_pending_key_once() -> Result<()>
{
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        let (file, before) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([
                    {"keys":"j j","mode":"insert","command":"buffer.pin","timeout_ms":30000},
                    {"keys":"F8","focus":"editor","command":"file.save"}
                ]),
                w,
                cx,
            )?;
            let project = ws.projects.active();
            Ok((
                project.root.join("README.md"),
                project.editor.vim().doc.save_generation(),
            ))
        })??;
        input.keys(&[VK_I])?;
        input
            .wait(app, "insert", true, |ws| {
                ws.projects.active().editor.vim().mode == Mode::Insert
            })
            .await?;
        // Include a surrogate pair and the same text as the bound two-key chord.
        input.chars("中文🦀jj")?;
        input
            .wait(app, "committed WM_CHAR text", true, |ws| {
                let editor = &ws.projects.active().editor;
                editor.vim().doc.text == "中文🦀jjabcd" && !editor.buffer().pinned()
            })
            .await?;
        input.keys(&[VK_J, VK_J, VK_J])?;
        input
            .wait(app, "jj command, then pending j", true, |ws| {
                let editor = &ws.projects.active().editor;
                editor.buffer().pinned()
                    && ws.registered_hint().is_some()
                    && editor.vim().doc.text == "中文🦀jjabcd"
            })
            .await?;
        ensure!(std::fs::read_to_string(&file)? == "abcd");
        input.post(WM_KEYDOWN, VK_F8, 1)?;
        input.post(WM_KEYDOWN, VK_F8, 0x40000001)?;
        input.post(WM_KEYUP, VK_F8, 0xc0000001u32 as isize)?;
        // Escape follows the repeat so the assertion cannot race ahead of the second keydown.
        input.keys(&[VK_ESCAPE])?;
        input
            .wait(app, "saved and left insert", false, |ws| {
                ws.projects.active().editor.vim().mode == Mode::Normal
            })
            .await?;
        handle.update(app, |ws, _, _| -> Result<()> {
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.save_generation() == before + 1 && !doc.modified());
            ensure!(doc.text == "中文🦀jjjabcd" || doc.text == "中文🦀jjJabcd");
            ensure!(std::fs::read_to_string(&file)? == doc.text);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_rebound_tab_menu_and_save_key_act_on_the_same_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        let input = Input::new(handle, app)?;
        let (file, before) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([
                    {"keys":"F8","command":"menu.open","args":{"kind":"tab"}},
                    {"keys":"Ctrl+s","unbind":true},
                    {"keys":"F9","command":"file.save","primary":true},
                    {"keys":"Enter","modal":"menu","unbind":true},
                    {"keys":"F11","modal":"menu","command":"menu.activate"}
                ]),
                w,
                cx,
            )?;
            let project = ws.projects.active();
            Ok((
                project.root.join("README.md"),
                project.editor.vim().doc.save_generation(),
            ))
        })??;
        let selected_save = |ws: &Workspace| {
            ws.cursor_menu()
                .and_then(|menu| menu.selected())
                .is_some_and(|row| {
                    row.id == "tab_menu.save" && row.shortcut.as_deref() == Some("F9")
                })
        };
        input.keys(&[VK_X, VK_F8])?;
        input
            .wait(app, "menu save hint", false, selected_save)
            .await?;
        // Moving to the next row witnesses that the unbound Enter has already been consumed.
        input.keys(&[VK_RETURN, VK_DOWN])?;
        input
            .wait(app, "menu still open", false, |ws| {
                ws.cursor_menu()
                    .and_then(|menu| menu.selected())
                    .is_some_and(|row| row.id == "tab_menu.save_as")
            })
            .await?;
        ensure!(std::fs::read_to_string(&file)? == "abcd");
        input.keys(&[VK_UP])?;
        input
            .wait(app, "return to save", false, selected_save)
            .await?;
        input.keys(&[VK_F11, VK_X])?;
        input
            .wait(app, "edit after menu save", false, |ws| {
                let project = ws.projects.active();
                let doc = &project.editor.vim().doc;
                ws.cursor_menu().is_none()
                    && project.focus == Focus::Editor
                    && doc.text == "cd"
                    && doc.modified()
                    && doc.save_generation() == before + 1
            })
            .await?;
        ensure!(std::fs::read_to_string(&file)? == "bcd");
        input.keys(&[VK_F9])?;
        input
            .wait(app, "shortcut save", false, |ws| {
                let doc = &ws.projects.active().editor.vim().doc;
                !doc.modified() && doc.save_generation() == before + 2
            })
            .await?;
        ensure!(std::fs::read_to_string(&file)? == "cd");
        Ok(())
    })
}

#[test]
#[ignore = "requires an offscreen Windows window and vertical wheel scrolling enabled"]
fn native_text_prefix_commits_before_the_wheel_carries_the_caret() -> Result<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_U;
    run_key_test(async move |handle, app| {
        let original = "line\n".repeat(400);
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("pending.txt");
            std::fs::write(&file, &original)?;
            ws.open(file, w, cx);
            session_keys(
                ws,
                json!([{"keys":"j j","mode":"insert","command":"buffer.pin","timeout_ms":30000}]),
                w,
                cx,
            )
        })??;
        let input = Input::new(handle, app)?;
        let (lines, position) = input.wheel_at_editor(app)?;
        let maximum = handle.update(app, |ws, _, _| {
            let editor = &ws.projects.active().editor;
            editor.vim().doc.display_rows() - editor.text_area(ws.active_editor_area()).h
        })?;
        input.keys(&[VK_I, VK_J])?;
        input
            .wait(app, "pending j", true, |ws| {
                ws.registered_hint().is_some()
                    && ws.projects.active().editor.vim().doc.text == original
            })
            .await?;
        input.wheel(position, -120 * 80)?;
        input
            .wait(app, "wheel carried caret", true, |ws| {
                let buffer = ws.projects.active().editor.buffer();
                buffer.scroll.y().position() > 0. && !buffer.scroll.is_active()
            })
            .await?;
        let mut expected = format!("j{original}");
        let cursor = handle.update(app, |ws, w, cx| -> Result<usize> {
            let before_timeout = ws.projects.active().editor.vim().doc.cursor;
            ensure!(before_timeout > 5, "wheel did not carry the caret");
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(31), w, cx);
            let editor = &ws.projects.active().editor;
            let doc = &editor.vim().doc;
            ensure!(
                doc.text == expected && doc.cursor == before_timeout,
                "pending j landed at {:?}, caret moved from {before_timeout} to {}",
                doc.text.find('j'),
                doc.cursor
            );
            ensure!(!editor.buffer().pinned());
            ensure!(editor.buffer().scroll.y().target() == (lines as usize * 80).min(maximum));
            ensure!(doc.location(doc.cursor).1 == 1);
            Ok(doc.cursor)
        })??;
        expected.insert(cursor, '中');
        input.chars("中")?;
        input.keys(&[VK_ESCAPE])?;
        input
            .wait(app, "insert after wheel", false, |ws| {
                ws.projects.active().editor.vim().doc.text == expected
            })
            .await?;
        input.keys(&[VK_U])?;
        input
            .wait(app, "undo insert", false, |ws| {
                ws.projects.active().editor.vim().doc.text == original
            })
            .await
    })
}

#[test]
#[ignore = "requires an offscreen Windows window and vertical wheel scrolling enabled"]
fn native_wheel_reverses_in_shortcut_help_without_scrolling_the_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("scroll.txt");
            std::fs::write(&file, "line\n".repeat(400))?;
            ws.open(file, w, cx);
            session_keys(ws, json!([{"keys":"F8","command":"shortcuts.open"}]), w, cx)
        })??;
        let input = Input::new(handle, app)?;
        let (lines, position) = input.wheel_at_editor(app)?;
        let wheel = |delta| input.wheel(position, delta);
        // Use the same screen point with and without the modal list.
        input.keys(&[VK_F8])?;
        input
            .wait(app, "open help", false, |ws| ws.help.is_open())
            .await?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        let maximum = handle.update(app, |ws, _, _| {
            let height = ws.help.body(ws.help_layout()).h;
            ws.help
                .list
                .as_ref()
                .unwrap()
                .line_count()
                .saturating_sub(height)
        })?;
        ensure!(maximum > 0, "expected scrollable shortcut help");
        let expected = (lines as usize).saturating_mul(2).min(maximum);
        wheel(-120)?;
        wheel(-120)?;
        input
            .wait(app, "scroll help down", false, |ws| {
                ws.help.list.as_ref().is_some_and(|list| {
                    list.scroll.y().position() == expected as f32 && !list.scroll.is_active()
                })
            })
            .await?;
        ensure!(handle.update(app, |ws, _, _| {
            ws.projects.active().editor.buffer().scroll.y().target() == 0
        })?);
        wheel(120)?;
        wheel(120)?;
        wheel(120)?;
        input
            .wait(app, "return to top", false, |ws| {
                ws.help.list.as_ref().is_some_and(|list| {
                    list.scroll.y().position() == 0. && !list.scroll.is_active()
                })
            })
            .await?;
        ensure!(handle.update(app, |ws, _, _| {
            ws.projects.active().editor.buffer().scroll.y().target() == 0
        })?);
        input.keys(&[VK_Q])?;
        input
            .wait(app, "close help", false, |ws| !ws.help.is_open())
            .await?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        wheel(-120)?;
        input
            .wait(app, "scroll editor", false, |ws| {
                let buffer = ws.projects.active().editor.buffer();
                buffer.scroll.y().target() > 0
                    && !buffer.scroll.is_active()
                    && !buffer.vim.doc.modified()
            })
            .await
    })
}
