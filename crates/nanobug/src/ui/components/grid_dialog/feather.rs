//! Choose which popup edges reserve a half-column gutter.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Feather {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

impl Default for Feather {
    fn default() -> Self {
        Self {
            top: true,
            right: true,
            bottom: true,
            left: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FeatherSettings {
    pub popup: Feather,
    pub toast: Feather,
    pub hint: Feather,
}

impl gpui::Global for FeatherSettings {}

impl Default for FeatherSettings {
    fn default() -> Self {
        Self {
            popup: Feather::default(),
            toast: Feather::default(),
            hint: Feather {
                bottom: false,
                right: false,
                ..Feather::default()
            },
        }
    }
}

impl FeatherSettings {
    pub fn groups(&self) -> [(&'static str, &'static str, Feather); 3] {
        [
            ("popup", "settings_core.popup_feather", self.popup),
            ("toast", "settings_core.toast_feather", self.toast),
            ("hint", "settings_core.hint_feather", self.hint),
        ]
    }

    pub fn update(&mut self, key: &str, value: &serde_json::Value) -> Option<()> {
        let (group, field) = key.split_once("_feather_")?;
        let target = match group {
            "popup" => &mut self.popup,
            "toast" => &mut self.toast,
            "hint" => &mut self.hint,
            _ => return None,
        };
        match field {
            "top" => target.top = value.as_bool()?,
            "right" => target.right = value.as_bool()?,
            "bottom" => target.bottom = value.as_bool()?,
            "left" => target.left = value.as_bool()?,
            _ => return None,
        }
        Some(())
    }
}

impl Feather {
    pub fn edges(self) -> [(&'static str, &'static str, bool); 4] {
        [
            ("top", "settings_core.feather_top", self.top),
            ("right", "settings_core.feather_right", self.right),
            ("bottom", "settings_core.feather_bottom", self.bottom),
            ("left", "settings_core.feather_left", self.left),
        ]
    }
}
