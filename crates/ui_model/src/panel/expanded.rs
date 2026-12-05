//! Validate adjacent list rows used as the boundaries of an expanded detail layout.

use super::{Content, MAX_EXPANDED_NEXT_ROWS, Pane};

/// Require one top row and up to three following rows with matching columns and continuous lanes.
pub(super) fn validate(row: &str, next: Option<&str>, panes: &[Pane]) -> Result<(), String> {
    let top = &boundary(row, false, panes)?[0];
    if let Some(next) = next {
        let mut previous = top;
        for bottom in boundary(next, true, panes)? {
            if previous
                .columns
                .iter()
                .map(|column| column.weight)
                .ne(bottom.columns.iter().map(|column| column.weight))
                || previous.graph.is_some() != bottom.graph.is_some()
            {
                return Err("Expanded rows must share column weights and graph presence".into());
            }
            if let (Some(top), Some(bottom)) = (&previous.graph, &bottom.graph) {
                let outgoing: std::collections::BTreeSet<_> = top
                    .outgoing
                    .iter()
                    .map(|edge| (edge.to, edge.color))
                    .collect();
                let incoming: std::collections::BTreeSet<_> = bottom
                    .incoming
                    .iter()
                    .map(|edge| (edge.from, edge.color))
                    .collect();
                if outgoing != incoming {
                    return Err("Expanded row graph boundaries must be continuous".into());
                }
            }
            previous = bottom;
        }
    }
    Ok(())
}

/// Return complete plain rows from `id`; a bottom list omits headings and contains at most three rows.
fn boundary<'a>(id: &str, bottom: bool, panes: &'a [Pane]) -> Result<&'a super::Rows, String> {
    let Some(Pane {
        content: Content::List { rows, header, .. },
        ..
    }) = panes.iter().find(|pane| pane.id == id)
    else {
        return Err("Expanded row boundaries require list panes".into());
    };
    if !(1..=if bottom { MAX_EXPANDED_NEXT_ROWS } else { 1 }).contains(&rows.len())
        || bottom && !header.is_empty()
        || rows.iter().any(|row| {
            row.file.is_some()
                || row.depth != 0
                || row.expanded.is_some()
                || row.checked.is_some()
                || row.checkbox.is_some()
        })
    {
        return Err(
            "Expanded boundaries require one plain top row and 1–3 plain bottom rows without headings".into(),
        );
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::super::{
        CONTRACT, EXPANDED_CONTRACT, GRAPH_CONTRACT, Layout, Panel, accepts_contract,
        supports_large_documents,
    };
    use serde_json::{Value, json};

    /// A merge row followed by one parent while the other parent continues in its own lane.
    fn fixture() -> Value {
        json!({"id":"expanded", "layout":{"type":"expanded_row","row":"summary","next":"next","child":{"type":"pane","id":"detail"}},
        "panes":[
            {"id":"summary","title":"","content":{"type":"list","header":[{"text":"Commit","weight":1}],"rows":[
                {"id":"merge","columns":[{"text":"merge","weight":1}],"graph":{"lanes":2,"node":0,"color":0,"incoming":[],
                    "outgoing":[{"from":0,"to":0,"color":0},{"from":0,"to":1,"color":1}]}}]}},
            {"id":"next","title":"","content":{"type":"list","rows":[
                {"id":"parent","columns":[{"text":"parent","weight":1}],"graph":{"lanes":2,"node":0,"color":0,
                    "incoming":[{"from":0,"to":0,"color":0},{"from":1,"to":1,"color":1}],"outgoing":[]}}]}},
            {"id":"detail","title":"File","content":{"type":"text","document":{"id":"file","read_only":true}}}
        ]})
    }

    /// Missing/repeated panes and inconsistent row boundaries are rejected before host layout.
    #[test]
    fn expanded_rows_validate_references_columns_and_continuous_graph_boundaries() {
        let value = fixture();
        let panel: Panel = serde_json::from_value(value.clone()).unwrap();
        panel.validate().unwrap();
        let mut wider = value.clone();
        wider["panes"][1]["content"]["rows"][0]["graph"]["lanes"] = json!(3);
        serde_json::from_value::<Panel>(wider)
            .unwrap()
            .validate()
            .unwrap();
        for pointer in ["/layout/row", "/layout/next"] {
            let mut invalid = value.clone();
            *invalid.pointer_mut(pointer).unwrap() = json!("missing");
            assert!(
                serde_json::from_value::<Panel>(invalid)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        for (pointer, replacement) in [
            ("/layout/next", json!("summary")),
            ("/layout/child/id", json!("summary")),
            ("/panes/0/content/rows", json!([])),
            ("/panes/1/content/rows/0/columns/0/weight", json!(2)),
            ("/panes/1/content/rows/0/graph/incoming/1/color", json!(2)),
        ] {
            let mut invalid = value.clone();
            *invalid.pointer_mut(pointer).unwrap() = replacement;
            assert!(
                serde_json::from_value::<Panel>(invalid)
                    .unwrap()
                    .validate()
                    .is_err(),
                "accepted {pointer}"
            );
        }
        let mut repeated_heading = value;
        repeated_heading["panes"][1]["content"]["header"] = json!([{"text":"Commit","weight":1}]);
        assert!(
            serde_json::from_value::<Panel>(repeated_heading)
                .unwrap()
                .validate()
                .is_err()
        );
    }

    /// The final row may expand without inventing a footer; graph absence remains valid.
    #[test]
    fn expanded_rows_allow_last_commit_and_preserve_older_contract_budgets() {
        let mut value = fixture();
        value["layout"]["next"] = Value::Null;
        value["panes"].as_array_mut().unwrap().remove(1);
        value["panes"][0]["content"]["rows"][0]
            .as_object_mut()
            .unwrap()
            .remove("graph");
        let panel: Panel = serde_json::from_value(value).unwrap();
        panel.validate().unwrap();
        assert!(matches!(
            panel.layout,
            Layout::ExpandedRow { next: None, .. }
        ));
        assert!(accepts_contract(CONTRACT, GRAPH_CONTRACT));
        assert!(accepts_contract(CONTRACT, EXPANDED_CONTRACT));
        assert!(!accepts_contract(EXPANDED_CONTRACT, CONTRACT));
        assert!(!accepts_contract(GRAPH_CONTRACT, CONTRACT));
        assert!(supports_large_documents(GRAPH_CONTRACT));
        assert!(supports_large_documents(CONTRACT));
        assert!(supports_large_documents(EXPANDED_CONTRACT));
    }

    /// Every following row shares the table and graph boundary; the footer cannot exceed three rows.
    #[test]
    fn expanded_bottom_rows_validate_all_three_rows_and_preserve_plain_lists() {
        let mut value = fixture();
        let mut following = value["panes"][1]["content"]["rows"][0].clone();
        following["graph"]["outgoing"] = following["graph"]["incoming"].clone();
        let mut rows = vec![];
        for index in 0..3 {
            following["id"] = json!(format!("following-{index}"));
            rows.push(following.clone());
        }
        value["panes"][1]["content"]["rows"] = json!(rows);
        serde_json::from_value::<Panel>(value.clone())
            .unwrap()
            .validate()
            .unwrap();
        for (pointer, replacement) in [
            ("/panes/1/content/rows/1/columns/0/weight", json!(2)),
            ("/panes/1/content/rows/1/graph/incoming/0/color", json!(2)),
            ("/panes/1/content/rows/2/depth", json!(1)),
        ] {
            let mut invalid = value.clone();
            // Missing optional fields may be added to the selected row by direct indexing below.
            if pointer.ends_with("/depth") {
                invalid["panes"][1]["content"]["rows"][2]["depth"] = replacement;
            } else {
                *invalid.pointer_mut(pointer).unwrap() = replacement;
            }
            assert!(
                serde_json::from_value::<Panel>(invalid)
                    .unwrap()
                    .validate()
                    .is_err(),
                "accepted {pointer}"
            );
        }
        let mut too_many = value.clone();
        following["id"] = json!("fourth");
        too_many["panes"][1]["content"]["rows"]
            .as_array_mut()
            .unwrap()
            .push(following);
        assert!(
            serde_json::from_value::<Panel>(too_many)
                .unwrap()
                .validate()
                .is_err()
        );
        for pane in value["panes"].as_array_mut().unwrap() {
            if let Some(rows) = pane
                .get_mut("content")
                .and_then(|content| content.get_mut("rows"))
                .and_then(Value::as_array_mut)
            {
                for row in rows {
                    row.as_object_mut().unwrap().remove("graph");
                }
            }
        }
        serde_json::from_value::<Panel>(value)
            .unwrap()
            .validate()
            .unwrap();
    }
}
