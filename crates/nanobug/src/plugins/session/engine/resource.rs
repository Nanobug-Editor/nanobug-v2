//! Estimates for host-owned plugin models. Process memory and transport buffers are separate.

use super::{Engine, Key};
use crate::plugins::session::HostScopeStatus;
use nanobug_plugin_sdk::{
    GridSurface,
    canvas::{Draw, FontOptions, MeasureText, Segment},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    mem::size_of,
    sync::Arc,
    time::{Duration, Instant},
};

impl Engine {
    /// Account each retained allocation once, while keeping its owner scope visible.
    pub(super) fn publish_host_resources(&mut self) {
        let now = Instant::now();
        if now < self.resource_sample_due {
            return;
        }
        self.resource_sample_due = now + Duration::from_millis(100);
        let mut by_scope = BTreeMap::<Key, HostScopeStatus>::new();
        let mut seen = BTreeMap::<usize, (Key, usize, bool)>::new();
        let mut shared = 0usize;
        let mut claim = |ptr: usize, key: &Key, bytes: usize, drawing| {
            use std::collections::btree_map::Entry;
            if let Entry::Occupied(mut entry) = seen.entry(ptr) {
                let (owner, counted, was_drawing) = entry.get_mut();
                if owner == key || *counted == 0 {
                    return;
                }
                if let Some(first) = by_scope.get_mut(owner) {
                    if *was_drawing {
                        first.drawing_bytes -= *counted;
                    } else {
                        first.model_bytes -= *counted;
                    }
                }
                shared += *counted;
                *counted = 0;
                return;
            }
            seen.insert(ptr, (key.clone(), bytes, drawing));
            let entry = by_scope.entry(key.clone()).or_default();
            if drawing {
                entry.drawing_bytes += bytes;
            } else {
                entry.model_bytes += bytes;
            }
        };
        for (key, surface) in &self.view.surfaces {
            let model = &surface.frame;
            claim(
                Arc::as_ptr(model) as usize,
                key,
                surface_bytes(model),
                false,
            );
            if let Some(drawing) = &surface.drawing {
                claim(
                    Arc::as_ptr(drawing) as usize,
                    key,
                    drawing.resource_bytes,
                    true,
                );
            }
        }

        for ((key, _), (_, annotations)) in &self.view.document_annotations {
            claim(
                Arc::as_ptr(annotations) as usize,
                key,
                std::mem::size_of_val(annotations.as_ref())
                    + annotations.rows.len() * std::mem::size_of::<String>()
                    + annotations.rows.iter().map(String::capacity).sum::<usize>(),
                false,
            );
        }
        let mut preparing = BTreeMap::new();
        self.frames.model_bytes(&mut preparing);
        for (key, bytes) in preparing {
            by_scope.entry(key).or_default().model_bytes += bytes;
        }
        for request in self.view.text_measurements.values() {
            by_scope
                .entry(request.owner.clone())
                .or_default()
                .layout_queue_bytes += measurement_bytes(&request.lines, &request.prepared);
        }
        for request in self.view.repository_tools.values() {
            by_scope
                .entry(request.owner.clone())
                .or_default()
                .layout_queue_bytes += request.stdin.len()
                + request.root.as_os_str().len() * 2
                + request.args.iter().map(String::len).sum::<usize>();
        }
        for (key, bytes) in self.requests.pending_measurements.values() {
            by_scope.entry(key.clone()).or_default().layout_queue_bytes += bytes;
        }
        let mut snapshots = BTreeMap::new();
        for (namespace, runtime) in &self.lifecycle.runtimes {
            for (instance, live) in &runtime.instances {
                let key = Key {
                    namespace: namespace.clone(),
                    instance: instance.clone(),
                };
                if let Some(frame) = &live.startup_frame {
                    by_scope.entry(key.clone()).or_default().model_bytes += surface_bytes(frame);
                }
                let mut scoped = None;
                for snapshot in [&live.document_base, &live.pending_document]
                    .into_iter()
                    .flatten()
                {
                    let ptr = Arc::as_ptr(snapshot) as usize;
                    let bytes = snapshot.text.capacity()
                        + size_of::<nanobug_plugin_sdk::DocumentSnapshot>()
                        + snapshot
                            .path
                            .as_ref()
                            .map_or(0, std::path::PathBuf::capacity);
                    if scoped != Some(ptr) {
                        by_scope
                            .entry(key.clone())
                            .or_default()
                            .shared_document_bytes += bytes;
                        snapshots.insert(ptr, bytes);
                        scoped = Some(ptr);
                    }
                }
            }
        }
        shared += snapshots.values().sum::<usize>();
        if self.view.host_resources != by_scope || self.view.shared_plugin_resources != shared {
            self.view.host_resources = by_scope;
            self.view.shared_plugin_resources = shared;
            self.changed = true;
        }
    }
}

fn vec_bytes<T>(items: &Vec<T>) -> usize {
    items.capacity() * size_of::<T>()
}

fn string_bytes(value: &Option<String>) -> usize {
    value.as_ref().map_or(0, String::capacity)
}

fn font_bytes(font: &Option<FontOptions>) -> usize {
    font.as_ref().map_or(0, |font| {
        font.features.as_ref().map_or(0, |features| {
            features
                .keys()
                .map(|name| size_of::<(String, u32)>() + name.capacity())
                .sum()
        }) + font.fallbacks.as_ref().map_or(0, |fonts| {
            vec_bytes(fonts) + fonts.iter().map(String::capacity).sum::<usize>()
        })
    })
}

/// Count a scene's model, excluding its separately allocated prepared geometry and images.
pub(super) fn surface_bytes(surface: &GridSurface) -> usize {
    size_of::<GridSurface>()
        + surface.title.capacity()
        + vec_bytes(&surface.lines)
        + surface.lines.iter().map(String::capacity).sum::<usize>()
        + string_bytes(&surface.input)
        + surface.panel.as_ref().map_or(0, native_panel_bytes)
        + surface.canvas.as_ref().map_or(0, |canvas| {
            let interaction = &canvas.interaction;
            draw_bytes(&canvas.draw)
                + vec_bytes(&canvas.hits)
                + canvas
                    .hits
                    .iter()
                    .map(|hit| hit.action.capacity())
                    .sum::<usize>()
                + vec_bytes(&interaction.pointer)
                + interaction
                    .pointer
                    .iter()
                    .map(|region| {
                        string_bytes(&region.mouse_down)
                            + string_bytes(&region.mouse_up)
                            + string_bytes(&region.mouse_move)
                            + string_bytes(&region.wheel)
                    })
                    .sum::<usize>()
                + vec_bytes(&interaction.keys)
                + interaction
                    .keys
                    .iter()
                    .map(|key| key.key.capacity() + key.action.capacity())
                    .sum::<usize>()
                + string_bytes(&interaction.next_frame)
                + canvas.text_input.as_ref().map_or(0, |field| {
                    string_bytes(&field.font) + font_bytes(&field.font_options)
                })
        })
}

/// Account retained native descriptions without serializing them on every sampling tick.
fn native_panel_bytes(panel: &nanobug_plugin_sdk::panel::Panel) -> usize {
    use nanobug_plugin_sdk::panel::{Content, Layout, MenuItem};
    fn layout(node: &Layout) -> usize {
        match node {
            Layout::Pane { id } | Layout::Inline { id } => id.capacity(),
            Layout::PaneWithFooter { id, footer, .. } => id.capacity() + footer.capacity(),
            Layout::Frame { title, child } => {
                title.capacity() + size_of::<Layout>() + layout(child)
            }
            Layout::ExpandedRow { row, next, child } => {
                row.capacity()
                    + next.as_ref().map_or(0, String::capacity)
                    + size_of::<Layout>()
                    + layout(child)
            }
            Layout::Split { children, .. } => {
                vec_bytes(children)
                    + children
                        .iter()
                        .map(|child| layout(&child.node))
                        .sum::<usize>()
            }
        }
    }
    fn items(items: &Vec<MenuItem>) -> usize {
        vec_bytes(items)
            + items
                .iter()
                .map(|item| {
                    item.label.capacity() + item.action.capacity() + json_heap_bytes(&item.argument)
                })
                .sum::<usize>()
    }
    size_of::<nanobug_plugin_sdk::panel::Panel>()
        + panel.id.capacity()
        + panel.hints.capacity()
        + panel
            .svg_icons
            .iter()
            .map(|(key, svg)| size_of::<(String, String)>() + key.capacity() + svg.capacity())
            .sum::<usize>()
        + panel
            .notice
            .as_ref()
            .map_or(0, |notice| notice.message.capacity())
        + panel
            .list_snapshots
            .keys()
            .map(|id| {
                size_of::<(String, nanobug_plugin_sdk::panel::ListSnapshot)>() + id.capacity()
            })
            .sum::<usize>()
        + string_bytes(&panel.focus)
        + string_bytes(&panel.on_escape)
        + layout(&panel.layout)
        + panel
            .open_file
            .as_ref()
            .map_or(0, |request| request.path.capacity())
        + vec_bytes(&panel.locked_panes)
        + vec_bytes(&panel.retained_selections)
        + panel
            .retained_selections
            .iter()
            .map(String::capacity)
            .sum::<usize>()
        + panel
            .locked_panes
            .iter()
            .map(String::capacity)
            .sum::<usize>()
        + panel
            .action_locks
            .iter()
            .map(|(action, panes)| {
                action.capacity()
                    + vec_bytes(panes)
                    + panes.iter().map(String::capacity).sum::<usize>()
            })
            .sum::<usize>()
        + panel.menu.as_ref().map_or(0, |menu| {
            menu.title.capacity() + string_bytes(&menu.on_close) + items(&menu.items)
        })
        + vec_bytes(&panel.panes)
        + panel
            .panes
            .iter()
            .map(|pane| {
                pane.id.capacity()
                    + pane.title.capacity()
                    + string_bytes(&pane.on_focus)
                    + vec_bytes(&pane.bindings)
                    + pane
                        .bindings
                        .iter()
                        .map(|binding| {
                            binding.key.capacity()
                                + binding.action.capacity()
                                + json_heap_bytes(&binding.argument)
                        })
                        .sum::<usize>()
                    + match &pane.content {
                        Content::Label { text } => text.capacity(),
                        Content::Buttons { items: buttons } => items(buttons),
                        Content::List {
                            rows,
                            header,
                            selected,
                            on_select,
                            on_activate,
                            on_reach_end,
                        } => {
                            rows.len() * std::mem::size_of::<nanobug_plugin_sdk::panel::Row>()
                                + vec_bytes(header)
                                + header
                                    .iter()
                                    .map(|column| column.text.capacity())
                                    .sum::<usize>()
                                + string_bytes(selected)
                                + string_bytes(on_select)
                                + string_bytes(on_activate)
                                + string_bytes(on_reach_end)
                                + rows
                                    .iter()
                                    .map(|row| {
                                        row.id.capacity()
                                            + row.text.capacity()
                                            + string_bytes(&row.svg_icon)
                                            + row.file.as_ref().map_or(0, |file| {
                                                file.path.capacity() + file.decoration.capacity()
                                            })
                                            + row.graph.as_ref().map_or(0, |graph| {
                                                vec_bytes(&graph.incoming)
                                                    + vec_bytes(&graph.outgoing)
                                                    + vec_bytes(&graph.cuts)
                                            })
                                            + vec_bytes(&row.columns)
                                            + vec_bytes(&row.dimmed_columns)
                                            + row
                                                .columns
                                                .iter()
                                                .map(|column| column.text.capacity())
                                                .sum::<usize>()
                                    })
                                    .sum::<usize>()
                        }
                        Content::Text { document } => {
                            document.id.capacity()
                                + document.text.capacity()
                                + string_bytes(&document.path)
                                + string_bytes(&document.on_change)
                                + vec_bytes(&document.presentation.rows)
                                + vec_bytes(&document.presentation.marks)
                                + document
                                    .presentation
                                    .annotations
                                    .as_ref()
                                    .map_or(0, |rows| {
                                        rows.len() * std::mem::size_of::<String>()
                                            + rows.iter().map(String::capacity).sum::<usize>()
                                    })
                                + string_bytes(&document.presentation.scroll_group)
                        }
                    }
            })
            .sum::<usize>()
}

fn draw_bytes(draw: &Vec<Draw>) -> usize {
    vec_bytes(draw)
        + draw
            .iter()
            .map(|command| match command {
                Draw::Path { segments, dash, .. } => {
                    vec_bytes(segments)
                        + vec_bytes(dash)
                        + segments
                            .iter()
                            .map(|segment| {
                                if let Segment::Polygon { points, .. } = segment {
                                    vec_bytes(points)
                                } else {
                                    0
                                }
                            })
                            .sum::<usize>()
                }
                Draw::Shadows { values, .. } => vec_bytes(values),
                Draw::Text { text, runs, .. } => text.capacity() + text_run_bytes(runs),
                Draw::ShapedLine {
                    text,
                    runs,
                    underlines,
                    ..
                } => {
                    text.capacity()
                        + text_run_bytes(runs)
                        + vec_bytes(underlines)
                        + underlines
                            .iter()
                            .map(|rule| vec_bytes(&rule.exclusions))
                            .sum::<usize>()
                }
                Draw::Glyphs {
                    text,
                    font,
                    font_options,
                    ..
                } => text.capacity() + string_bytes(font) + font_bytes(font_options),
                Draw::PackageText { text, font, .. } => text.capacity() + font.asset.capacity(),
                Draw::Underline { exclusions, .. } => vec_bytes(exclusions),
                Draw::Svg { asset, .. }
                | Draw::Image { asset, .. }
                | Draw::AppleSurface { asset, .. } => asset.capacity(),
                Draw::Group { draw, .. } => draw_bytes(draw),
                Draw::Quad { .. } | Draw::Strike { .. } => 0,
            })
            .sum::<usize>()
}

/// Count text run storage, including the allocated native font descriptions.
fn text_run_bytes(runs: &Vec<nanobug_plugin_sdk::canvas::TextRun>) -> usize {
    vec_bytes(runs)
        + runs
            .iter()
            .map(|run| string_bytes(&run.font) + font_bytes(&run.font_options))
            .sum::<usize>()
}

/// The pending text descriptions plus the already shaped caret positions awaiting the UI.
pub(super) fn measurement_bytes(lines: &Vec<MeasureText>, prepared: &[Option<Value>]) -> usize {
    vec_bytes(lines)
        + lines
            .iter()
            .map(|line| {
                line.text.capacity()
                    + string_bytes(&line.font)
                    + font_bytes(&line.font_options)
                    + line
                        .package_font
                        .as_ref()
                        .map_or(0, |font| font.asset.capacity())
            })
            .sum::<usize>()
        + std::mem::size_of_val(prepared)
        + prepared
            .iter()
            .flatten()
            .map(json_heap_bytes)
            .sum::<usize>()
}

fn json_heap_bytes(value: &Value) -> usize {
    match value {
        Value::String(text) => text.capacity(),
        Value::Array(values) => {
            vec_bytes(values) + values.iter().map(json_heap_bytes).sum::<usize>()
        }
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| {
                size_of::<(String, Value)>() + key.capacity() + json_heap_bytes(value)
            })
            .sum(),
        _ => 0,
    }
}

#[cfg(test)]
mod native_column_tests {
    use super::*;
    use nanobug_plugin_sdk::panel::{Content, FileRow, ListColumn, Pane, Panel, Row};

    /// Topology edge vectors are retained model allocations, including spare capacity.
    #[test]
    fn native_topology_heap_is_included_in_resource_estimates() {
        use nanobug_plugin_sdk::panel::{GraphEdge, GraphRow};
        let mut panel = Panel {
            panes: vec![Pane {
                id: "history".into(),
                title: String::new(),
                on_focus: None,
                bindings: vec![],
                content: Content::List {
                    rows: vec![Row::default()].into(),
                    header: vec![],
                    selected: None,
                    on_select: None,
                    on_activate: None,
                    on_reach_end: None,
                },
            }],
            ..Default::default()
        };
        let before = native_panel_bytes(&panel);
        let Content::List { rows, .. } = &mut panel.panes[0].content else {
            unreachable!()
        };
        rows[0].graph = Some(GraphRow {
            cuts: vec![],
            reserved_lanes: 0,
            omitted: false,
            shallow: false,
            lanes: 1,
            node: 0,
            color: 0,
            incoming: Vec::<GraphEdge>::with_capacity(23),
            outgoing: Vec::<GraphEdge>::with_capacity(31),
        });
        assert_eq!(
            native_panel_bytes(&panel),
            before + (23 + 31) * size_of::<GraphEdge>()
        );
    }

    #[test]
    fn native_list_column_heap_is_included_in_resource_estimates() {
        let mut panel = Panel {
            panes: vec![Pane {
                id: "list".into(),
                title: String::new(),
                on_focus: None,
                bindings: vec![],
                content: Content::List {
                    rows: vec![Row::default()].into(),
                    header: vec![],
                    selected: None,
                    on_select: None,
                    on_activate: None,
                    on_reach_end: None,
                },
            }],
            ..Default::default()
        };
        let before = native_panel_bytes(&panel);
        let Content::List { rows, .. } = &mut panel.panes[0].content else {
            unreachable!()
        };
        rows[0].columns.push(ListColumn {
            text: String::with_capacity(4096),
            weight: 1,
        });
        assert!(native_panel_bytes(&panel) >= before + 4096 + size_of::<ListColumn>());
    }

    #[test]
    fn native_file_metadata_heap_is_included_in_resource_estimates() {
        let mut panel = Panel {
            panes: vec![Pane {
                id: "files".into(),
                title: String::new(),
                on_focus: None,
                bindings: vec![],
                content: Content::List {
                    rows: vec![Row::default()].into(),
                    header: vec![],
                    selected: None,
                    on_select: None,
                    on_activate: None,
                    on_reach_end: None,
                },
            }],
            ..Default::default()
        };
        let before = native_panel_bytes(&panel);
        let Content::List { rows, .. } = &mut panel.panes[0].content else {
            unreachable!()
        };
        let file = FileRow {
            path: String::with_capacity(8192),
            decoration: String::with_capacity(256),
        };
        let metadata_heap = file.path.capacity() + file.decoration.capacity();
        rows[0].file = Some(file);
        assert_eq!(native_panel_bytes(&panel), before + metadata_heap);
    }

    #[test]
    fn nested_frame_titles_and_fixed_headers_are_counted() {
        let mut panel = Panel {
            panes: vec![Pane {
                id: "list".into(),
                title: String::new(),
                on_focus: None,
                bindings: vec![],
                content: Content::List {
                    rows: vec![].into(),
                    header: vec![],
                    selected: None,
                    on_select: None,
                    on_activate: None,
                    on_reach_end: None,
                },
            }],
            ..Default::default()
        };
        let before = native_panel_bytes(&panel);
        let Content::List { header, .. } = &mut panel.panes[0].content else {
            unreachable!()
        };
        header.push(ListColumn {
            text: String::with_capacity(4096),
            weight: 1,
        });
        panel.layout = nanobug_plugin_sdk::panel::Layout::Frame {
            title: String::with_capacity(8192),
            child: Box::new(nanobug_plugin_sdk::panel::Layout::Inline { id: "list".into() }),
        };
        assert!(
            native_panel_bytes(&panel)
                >= before
                    + 4096
                    + 8192
                    + size_of::<ListColumn>()
                    + size_of::<nanobug_plugin_sdk::panel::Layout>()
        );
    }
}
