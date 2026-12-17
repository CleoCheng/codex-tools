//! Native Codex metadata, separate from the lightweight OpenAI /v1/models list.
use super::{
    api_proxy_key_allows_persistent_mode, api_proxy_visible_models_for_key, ApiProxyKey,
    AppSettings,
};
use serde_json::{json, Value};

fn filter_model_reasoning_levels_for_key(model: &mut Value, key: &ApiProxyKey) {
    if key.allowed_reasoning_efforts.is_empty() {
        return;
    }
    let allows_persistent = api_proxy_key_allows_persistent_mode(key);
    let allows_max = key
        .allowed_reasoning_efforts
        .iter()
        .any(|effort| effort == "max");
    let default_effort = model
        .get("default_reasoning_level")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let fallback = {
        let Some(levels) = model
            .get_mut("supported_reasoning_levels")
            .and_then(Value::as_array_mut)
        else {
            return;
        };
        levels.retain(|level| {
            let Some(effort) = level.get("effort").and_then(Value::as_str) else {
                return false;
            };
            if effort == "persistent" {
                return allows_persistent;
            }
            if effort == "ultra" {
                return allows_max;
            }
            key.allowed_reasoning_efforts
                .iter()
                .any(|allowed| allowed == effort)
        });
        default_effort.as_deref().and_then(|current| {
            if levels
                .iter()
                .any(|level| level["effort"].as_str() == Some(current))
            {
                None
            } else {
                levels.first().and_then(|level| level.get("effort")).cloned()
            }
        })
    };
    if let Some(fallback) = fallback {
        model["default_reasoning_level"] = fallback;
    }
}

pub(super) fn catalog_for_key(
    settings: &AppSettings,
    key: &ApiProxyKey,
    agy_installed: bool,
) -> Value {
    let catalog = super::discovery::snapshot();
    let visible = api_proxy_visible_models_for_key(settings, key);
    let mut models: Vec<_> = catalog
        .entries
        .iter()
        .filter(|model| {
            key.enabled
                && model["slug"]
                    .as_str()
                    .is_some_and(|slug| visible.iter().any(|name| name == slug))
        })
        .cloned()
        .map(|mut model| {
            filter_model_reasoning_levels_for_key(&mut model, key);
            model
        })
        .collect();
    if agy_installed && key.enabled {
        models.extend(
            super::agy::entries()
                .filter(|model| {
                    visible
                        .iter()
                        .any(|name| model["slug"].as_str() == Some(name.as_str()))
                })
                .filter_map(|mut model| {
                    if !key.allowed_reasoning_efforts.is_empty() {
                        let levels = model["supported_reasoning_levels"].as_array_mut().unwrap();
                        levels.retain(|level| {
                            key.allowed_reasoning_efforts
                                .iter()
                                .any(|effort| level["effort"] == *effort)
                        });
                        let fallback = levels.first()?["effort"].clone();
                        if !levels.iter().any(|level| level["effort"] == "medium") {
                            model["default_reasoning_level"] = fallback;
                        }
                    }
                    Some(model)
                }),
        );
    }
    if models.is_empty() {
        // Codex 0.159 treats an empty explicit catalog as absent and exposes
        // bundled models again. Keep a non-selectable entry to prevent that
        // fallback when every text model (or the bound key) is disabled.
        let mut hidden = catalog.entries[0].clone();
        hidden["visibility"] = json!("hide");
        hidden["supported_in_api"] = json!(false);
        models.push(hidden);
    }
    json!({ "models": models })
}

#[cfg(test)]
#[path = "codex_catalog_tests.rs"]
mod tests;
