//! Combines saves coming from several windows.
//!
//! A window sends the state it started from along with its new state, and only what it changed is
//! applied. Its copy of everything else may be out of date, so that is ignored.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::types::AppStatePayload;

/// Applies the changes between `base` and `next` on top of `current`.
pub fn merge_states(
    current: &AppStatePayload,
    base: &AppStatePayload,
    next: &AppStatePayload,
) -> Result<AppStatePayload, String> {
    let to_value = |state: &AppStatePayload| {
        serde_json::to_value(state).map_err(|e| format!("Failed to read state: {}", e))
    };
    let merged = merge(&to_value(current)?, &to_value(base)?, &to_value(next)?);
    serde_json::from_value(merged).map_err(|e| format!("Failed to combine changes: {}", e))
}

fn merge(current: &Value, base: &Value, next: &Value) -> Value {
    if base == next {
        return current.clone();
    }
    match (current, base, next) {
        (Value::Object(current), Value::Object(base), Value::Object(next)) => {
            Value::Object(merge_objects(current, base, next))
        }
        (Value::Array(current), Value::Array(base), Value::Array(next))
            if [current, base, next].iter().all(|list| list.iter().all(|v| id_of(v).is_some())) =>
        {
            Value::Array(merge_lists(current, base, next))
        }
        _ => next.clone(),
    }
}

fn merge_objects(
    current: &Map<String, Value>,
    base: &Map<String, Value>,
    next: &Map<String, Value>,
) -> Map<String, Value> {
    let mut merged = current.clone();
    for key in base.keys().chain(next.keys()) {
        match (base.get(key), next.get(key)) {
            (old, Some(new)) if old != Some(new) => {
                let value = match (current.get(key), old) {
                    (Some(now), Some(old)) => merge(now, old, new),
                    _ => new.clone(),
                };
                merged.insert(key.clone(), value);
            }
            (Some(_), None) => {
                merged.remove(key);
            }
            _ => {}
        }
    }
    merged
}

fn id_of(value: &Value) -> Option<&str> {
    value.get("id")?.as_str()
}

fn by_id(list: &[Value]) -> HashMap<&str, &Value> {
    list.iter().filter_map(|v| Some((id_of(v)?, v))).collect()
}

/// Merges lists of tabs, workspaces and the like, matching entries by `id`.
fn merge_lists(current: &[Value], base: &[Value], next: &[Value]) -> Vec<Value> {
    let base_by_id = by_id(base);
    let next_by_id = by_id(next);

    // Drop what this window removed, and apply its edits to what is left. An entry that another
    // window removed stays removed.
    let mut merged: Vec<Value> = current
        .iter()
        .filter(|v| {
            let id = id_of(v).unwrap_or_default();
            !base_by_id.contains_key(id) || next_by_id.contains_key(id)
        })
        .map(|v| {
            let id = id_of(v).unwrap_or_default();
            match (base_by_id.get(id), next_by_id.get(id)) {
                (Some(old), Some(new)) => merge(v, old, new),
                (None, Some(new)) => (*new).clone(),
                _ => v.clone(),
            }
        })
        .collect();

    // If this window rearranged entries, take its order for the ones it knows about.
    let shared_order = |list: &[Value], other: &HashMap<&str, &Value>| -> Vec<String> {
        list.iter()
            .filter_map(id_of)
            .filter(|id| other.contains_key(id))
            .map(str::to_owned)
            .collect()
    };
    if shared_order(base, &next_by_id) != shared_order(next, &base_by_id) {
        let slots: Vec<usize> = (0..merged.len())
            .filter(|&i| id_of(&merged[i]).is_some_and(|id| next_by_id.contains_key(id)))
            .collect();
        let mut reordered: Vec<Value> = slots.iter().map(|&i| merged[i].clone()).collect();
        let position: HashMap<&str, usize> =
            next.iter().enumerate().filter_map(|(i, v)| Some((id_of(v)?, i))).collect();
        reordered.sort_by_key(|v| id_of(v).and_then(|id| position.get(id).copied()));
        for (slot, value) in slots.into_iter().zip(reordered) {
            merged[slot] = value;
        }
    }

    // Add what this window created, next to the same neighbour it put it beside.
    let mut present: HashSet<String> = merged.iter().filter_map(id_of).map(str::to_owned).collect();
    for (index, value) in next.iter().enumerate() {
        let Some(id) = id_of(value) else { continue };
        if base_by_id.contains_key(id) || present.contains(id) {
            continue;
        }
        let at = next[..index]
            .iter()
            .rev()
            .filter_map(id_of)
            .find_map(|prev| merged.iter().position(|v| id_of(v) == Some(prev)))
            .map_or(0, |i| i + 1);
        merged.insert(at, value.clone());
        present.insert(id.to_owned());
    }
    merged
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::merge;

    fn tab(id: &str, title: &str) -> serde_json::Value {
        json!({ "id": id, "title": title })
    }

    #[test]
    fn keeps_changes_made_by_both_windows() {
        let base = json!({ "active": "a", "tabs": [tab("1", "one"), tab("2", "two")] });
        // Another window renamed tab 2 and added tab 3.
        let current =
            json!({ "active": "a", "tabs": [tab("1", "one"), tab("2", "TWO"), tab("3", "three")] });
        // This window renamed tab 1 and switched workspace.
        let next = json!({ "active": "b", "tabs": [tab("1", "ONE"), tab("2", "two")] });

        assert_eq!(
            merge(&current, &base, &next),
            json!({ "active": "b", "tabs": [tab("1", "ONE"), tab("2", "TWO"), tab("3", "three")] })
        );
    }

    #[test]
    fn a_stale_copy_does_not_bring_back_a_closed_tab() {
        let base = json!([tab("1", "one"), tab("2", "two")]);
        let current = json!([tab("1", "one")]);
        let next = json!([tab("1", "one"), tab("2", "renamed")]);

        assert_eq!(merge(&current, &base, &next), json!([tab("1", "one")]));
    }

    #[test]
    fn removes_and_inserts_in_place() {
        let base = json!([tab("1", "one"), tab("2", "two")]);
        let current = json!([tab("1", "one"), tab("2", "two"), tab("9", "elsewhere")]);
        let next = json!([tab("0", "first"), tab("1", "one"), tab("5", "after one")]);

        assert_eq!(
            merge(&current, &base, &next),
            json!([tab("0", "first"), tab("1", "one"), tab("5", "after one"), tab("9", "elsewhere")])
        );
    }

    #[test]
    fn applies_a_reorder_without_moving_other_entries() {
        let base = json!([tab("1", "a"), tab("2", "b"), tab("3", "c")]);
        let current = json!([tab("1", "a"), tab("9", "new"), tab("2", "b"), tab("3", "c")]);
        let next = json!([tab("3", "c"), tab("1", "a"), tab("2", "b")]);

        assert_eq!(
            merge(&current, &base, &next),
            json!([tab("3", "c"), tab("9", "new"), tab("1", "a"), tab("2", "b")])
        );
    }

    #[test]
    fn plain_lists_and_removed_fields_are_replaced() {
        let base = json!({ "sites": ["a"], "color": "red" });
        let current = base.clone();
        let next = json!({ "sites": ["a", "b"] });

        assert_eq!(merge(&current, &base, &next), next);
    }
}
