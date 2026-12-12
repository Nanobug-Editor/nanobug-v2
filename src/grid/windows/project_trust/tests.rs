use super::*;
use gpui::{FontId, NoopTextSystem};
use std::sync::Arc;

fn status() -> ProjectTrust {
    ProjectTrust {
        root: "/work/project".into(),
        parent: Some("/work".into()),
        trusted_directory: Some("/work".into()),
        outer_directory: None,
        explicit: true,
        trusted: false,
        decided: true,
    }
}

#[test]
fn trust_layout_keeps_first_choice_local_and_scope_confirmation_separate() {
    use TrustChoice::*;
    let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
    let state = status();
    for (w, h) in [(150, 40), (96, 24), (80, 22), (65, 16), (60, 13)] {
        let viewport = Rect { x: 0, y: 0, w, h };
        let layout = |page: Page| Layout::new(page.area(viewport), page, &state, &spacing);
        let first = layout(Page::First);
        assert_eq!(first.key("t"), Some(Choice::Save(Project)));
        assert_eq!(first.key("r"), Some(Choice::Save(Restricted)));
        assert_eq!(first.key("enter"), Some(Choice::Close));
        assert_eq!(first.key("d"), None);
        let manage = layout(Page::Manage);
        assert_eq!(manage.key("i"), Some(Choice::Review(InheritDirectory)));
        assert_eq!(
            manage.key("u"),
            Some(Choice::Review(RemoveTrustedDirectory))
        );
        assert_eq!(manage.key("y"), None);
        let confirm = layout(Page::Confirm(RemoveTrustedDirectory));
        assert_eq!(confirm.key("enter"), Some(Choice::Close));
        assert_eq!(confirm.key("escape"), Some(Choice::Close));
        assert_eq!(confirm.key("u"), None);
        assert_eq!(confirm.key("Y"), Some(Choice::Save(RemoveTrustedDirectory)));
        for page in [first, manage, confirm] {
            let area = page.area;
            assert!(area.x.abs_diff(w - area.x - area.w) <= 1);
            assert!(area.y.abs_diff(h - area.y - area.h) <= 1);
            page.draw(&state, std::iter::once(&state), false, &spacing);
            for button in &page.buttons {
                for column in button.columns.clone() {
                    assert_eq!(
                        page.hit(area.x + column, area.y + button.row),
                        Some(button.action)
                    );
                }
            }
            assert_eq!(page.hit(area.x, area.y), None);
        }
    }
}
