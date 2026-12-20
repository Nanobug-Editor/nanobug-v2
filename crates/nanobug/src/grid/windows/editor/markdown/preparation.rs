//! One bounded shaping job per preview; late layout/appearance results cannot replace newer input.
use super::{LayoutKey, PreviewLayout, parser::Markdown};
use gpui::{App, Window, WindowTextSystem};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Default)]
pub(super) struct Preparation(Rc<RefCell<Job>>);

#[derive(Default)]
struct Job {
    wanted: Option<LayoutKey>,
    running: bool,
    ready: Option<(LayoutKey, PreviewLayout)>,
}

impl Preparation {
    /// Shape `markdown` and its matching `syntax` for `key`; publish only the latest requested layout.
    /// `window` and `cx` provide image handles, font services and the completion repaint.
    pub(super) fn prepare(
        &self,
        key: LayoutKey,
        markdown: Arc<Markdown>,
        syntax: super::code::CodeSyntax,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<PreviewLayout> {
        self.0.borrow_mut().wanted = Some(key.clone());
        if let Some((version, layout)) = self.0.borrow_mut().ready.take()
            && version == key
        {
            return Some(layout);
        }
        if self.0.borrow().running {
            return None;
        }
        self.0.borrow_mut().running = true;
        let images = PreviewLayout::image_snapshot(&markdown, key.path.as_deref(), window, cx);
        let system = WindowTextSystem::new(cx.text_system().clone());
        let weak = Rc::downgrade(&self.0);
        let task = cx.background_executor().spawn(async move {
            let layout = PreviewLayout::prepared(&markdown, &key, &system, images, syntax);
            (key, layout)
        });
        cx.spawn(async move |cx| {
            let (key, layout) = task.await;
            if let Some(job) = weak.upgrade() {
                let mut job = job.borrow_mut();
                job.running = false;
                if job.wanted.as_ref() == Some(&key) {
                    job.ready = Some((key, layout));
                }
                drop(job);
                cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
        None
    }
}
