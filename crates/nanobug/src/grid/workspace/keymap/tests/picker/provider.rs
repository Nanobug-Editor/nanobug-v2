//! A binary preview has no fallback keyboard interpreter.
use super::*;
use crate::grid::{FilePreviewProvider, PluginPreview, PreviewShortcut, render::Frame};
use crate::ui::text::TextSpacing;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

struct Book {
    pages: Arc<AtomicUsize>,
    actions: [PreviewShortcut; 1],
}

impl PluginPreview for Book {
    fn shortcuts(&self) -> &[PreviewShortcut] {
        &self.actions
    }
    fn frame(&self, width: usize, height: usize, _: &TextSpacing) -> Frame {
        Frame::new(width, height)
    }
    fn activate(&mut self, action: &str) -> bool {
        assert_eq!(action, "book.next");
        self.pages.fetch_add(1, Ordering::Relaxed);
        true
    }
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_picker_provider_actions_follow_effective_keys_and_retire_on_exit() -> Result<()> {
    run_key_test(async move |handle, app| {
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("book.bin"), [0, 1, 2])?;
        let pages = Arc::new(AtomicUsize::new(0));
        let seen = pages.clone();
        app.update(|cx| {
            cx.set_global(FilePreviewProvider(Arc::new(move |_| {
                Ok(Some(Box::new(Book {
                    pages: seen.clone(),
                    actions: [PreviewShortcut {
                        id: "book.next".into(),
                        action: "Next".into(),
                        key: "F8".into(),
                    }],
                })))
            })))
        });
        for (cmd, args) in [
            ("picker.open", json!({"path":temp.path()})),
            ("picker.enter", json!({})),
        ] {
            handle
                .update(app, |ws, w, cx| {
                    ws.execute_command(cmd, args, Call::user(Source::Menu), w, cx)
                })?
                .wait()
                .await?;
        }
        let until = Instant::now() + Duration::from_secs(4);
        while !handle.update(app, |ws, _, _| {
            ws.file_picker
                .as_ref()
                .is_some_and(|s| s.preview_actions().is_some())
        })? {
            ensure!(
                Instant::now() < until,
                "provider never received the selected file"
            );
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        handle.update(app,|ws,w,cx| -> Result<()> {
            let page=||pages.load(Ordering::Relaxed);
            ensure!(footer(ws,cx).contains("F8"),"{}",footer(ws,cx));
            key(ws,"f8",false,w,cx)?;
            ensure!(page()==1);
            session_keys(ws,json!([
                {"modal":"picker","mode":"preview","keys":"F8","unbind":true},
                {"modal":"picker","mode":"preview","keys":"F9","command":"picker.preview_action","args":{"action":"book.next"}}
            ]),w,cx)?;
            let hints=footer(ws,cx);
            ensure!(!hints.contains("F8") && hints.contains("F9"),"{hints}");
            key(ws,"f8",false,w,cx)?;
            ensure!(page()==1);
            key(ws,"f9",false,w,cx)?;
            ensure!(page()==2);
            session_keys(ws,json!([{"modal":"picker","mode":"preview","keys":"F8","unbind":true}]),w,cx)?;
            key(ws,"f8",false,w,cx)?;
            key(ws,"f9",false,w,cx)?;
            ensure!(page()==2);
            session_keys(ws,json!([]),w,cx)?;
            key(ws,"f8",false,w,cx)?;
            ensure!(page()==3);
            key(ws,"escape",false,w,cx)?;
            ensure!(ws.file_picker.as_ref().is_some_and(|s|s.preview_actions().is_none()));
            key(ws,"f8",false,w,cx)?;
            ensure!(page()==3 && ws.keymap.picker_keys.is_none());
            Ok(())
        })?
    })
}
