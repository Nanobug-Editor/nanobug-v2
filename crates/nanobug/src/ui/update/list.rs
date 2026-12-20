//! Host lists publish immutable keyed rows; navigation never rebuilds the result collection.
use super::{HostPaint, HostView};
use nanobug_ui_model::{
    NodeKind, NodeProps, NodeSpec, PreparedResource, ResourceKind, ResourceRef, ResourceSlot,
};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

/// Business rows and identities are pinned together for painting and activation.
pub(crate) struct ListRows<T> {
    pub ids: Vec<String>,
    pub values: Vec<Arc<T>>,
}
pub(crate) struct ListFrame<T> {
    pub rows: Arc<ListRows<T>>,
    pub selected: usize,
}
pub(crate) struct ListPublication<T> {
    rows: Arc<ListRows<T>>,
    version: u64,
    view: RefCell<HostView<ListFrame<T>>>,
}
impl<T> Default for ListPublication<T> {
    fn default() -> Self {
        Self {
            rows: Arc::new(ListRows {
                ids: Vec::new(),
                values: Vec::new(),
            }),
            version: 0,
            view: RefCell::new(HostView::default()),
        }
    }
}
impl<T> ListPublication<T> {
    /// Reconcile a new query/result generation. Reuse unchanged row payloads and retain selection
    /// by identity; a removed selection deterministically falls back to its nearest surviving row.
    pub fn replace(
        &mut self,
        rows: Vec<(String, T)>,
        selected: usize,
        equal: impl Fn(&T, &T) -> bool,
    ) -> usize {
        let old_id = self.rows.ids.get(selected);
        let old: HashMap<_, _> = self
            .rows
            .ids
            .iter()
            .zip(&self.rows.values)
            .map(|(id, value)| (id.as_str(), value))
            .collect();
        let mut ids = Vec::with_capacity(rows.len());
        let mut values = Vec::with_capacity(rows.len());
        for (id, value) in rows {
            values.push(
                old.get(id.as_str())
                    .filter(|before| equal(before, &value))
                    .map_or_else(|| Arc::new(value), |before| (*before).clone()),
            );
            ids.push(id);
        }
        let selected = old_id
            .and_then(|id| ids.iter().position(|next| next == id))
            .unwrap_or(selected.min(ids.len().saturating_sub(1)));
        let changed = self.rows.ids != ids
            || self
                .rows
                .values
                .iter()
                .zip(&values)
                .any(|(a, b)| !Arc::ptr_eq(a, b));
        if changed || self.version == 0 {
            let data = Arc::new(ListRows { ids, values });
            let version = self.version.checked_add(1).expect("list version exhausted");
            let resource = ResourceRef {
                id: "rows".into(),
                version,
                kind: ResourceKind::Rows,
            };
            self.view
                .borrow_mut()
                .publish(
                    declaration(&data, selected, resource.clone()),
                    Arc::new(ListFrame {
                        rows: data.clone(),
                        selected,
                    }),
                    vec![PreparedResource {
                        reference: resource,
                        bytes: 0,
                    }],
                )
                .expect("trusted host list");
            self.rows = data;
            self.version = version;
        }
        selected
    }
    pub fn rows(&self) -> &Arc<ListRows<T>> {
        &self.rows
    }
    /// Selection is a property-only publication against the retained row resource.
    pub fn frame(&self, selected: usize) -> Arc<ListFrame<T>> {
        if self.version == 0 {
            return Arc::new(ListFrame {
                rows: self.rows.clone(),
                selected: 0,
            });
        }
        let selected = selected.min(self.rows.values.len().saturating_sub(1));
        self.view
            .borrow_mut()
            .publish(
                declaration(
                    &self.rows,
                    selected,
                    ResourceRef {
                        id: "rows".into(),
                        version: self.version,
                        kind: ResourceKind::Rows,
                    },
                ),
                Arc::new(ListFrame {
                    rows: self.rows.clone(),
                    selected,
                }),
                Vec::new(),
            )
            .expect("trusted host navigation")
    }
    pub fn begin_frame(&self) -> Option<HostPaint<ListFrame<T>>> {
        self.view.borrow().begin_frame()
    }
}
fn declaration<T>(rows: &ListRows<T>, selected: usize, resource: ResourceRef) -> NodeSpec {
    NodeSpec::new("list", NodeKind::List)
        .with_props(NodeProps {
            selection: rows.ids.get(selected).cloned(),
            ..Default::default()
        })
        .with_resource(ResourceSlot::Content, resource)
}

/// Stable compact identity for paths/provider keys; hashing keeps arbitrary Unicode out of budgets.
pub(crate) fn list_identity(value: impl std::hash::Hash) -> String {
    use sha2::{Digest, Sha256};
    use std::hash::Hasher;
    struct Identity(Sha256);
    impl Hasher for Identity {
        fn finish(&self) -> u64 {
            unreachable!("use full digest")
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
    }
    let mut hash = Identity(Sha256::new());
    value.hash(&mut hash);
    format!("{:x}", hash.0.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_lists_reconcile_reorder_remove_and_scroll_without_copying() {
        let mut list = ListPublication::default();
        list.replace(
            (0..100_000).map(|i| (i.to_string(), i)).collect(),
            0,
            PartialEq::eq,
        );
        let source = list.rows().clone();
        let keep = source.values[50_000].clone();
        let selected = list.replace(
            (1..100_000).rev().map(|i| (i.to_string(), i)).collect(),
            50_000,
            PartialEq::eq,
        );
        assert_eq!(list.rows.values[selected].as_ref(), &50_000);
        assert!(Arc::ptr_eq(&keep, &list.rows.values[selected]));
        let source = list.rows().clone();
        let mut timings = Vec::new();
        for row in 0..1000 {
            let start = std::time::Instant::now();
            assert!(Arc::ptr_eq(&source, &list.frame(row).rows));
            timings.push(start.elapsed().as_nanos());
        }
        timings.sort_unstable();
        eprintln!(
            "100k retained list selection: p95={} us, p99={} us; processing only",
            timings[950] as f64 / 1000.,
            timings[990] as f64 / 1000.
        );
        let selected = list.replace(vec![("other".into(), 9)], selected, PartialEq::eq);
        assert_eq!(selected, 0);
        assert_eq!(list.frame(0).selected, 0);
        assert!(!list.begin_frame().unwrap().finish());
    }
}
