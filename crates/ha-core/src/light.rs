// SPDX-License-Identifier: GPL-2.0-or-later
use serde::Serialize;
use serde_json::Value;

/// A Home Assistant `light.*` entity in the shape consumed by the C++ shim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LightState {
    pub entity_id: String,
    pub name: String,
    pub state: String,
    pub rgb: Option<[u8; 3]>,
    pub brightness: Option<u8>,
}

impl LightState {
    pub(crate) fn from_ha_state(value: &Value) -> Option<Self> {
        let entity_id = value.get("entity_id")?.as_str()?;
        if !entity_id.starts_with("light.") {
            return None;
        }

        let attributes = value.get("attributes").unwrap_or(&Value::Null);
        let name = attributes
            .get("friendly_name")
            .and_then(Value::as_str)
            .unwrap_or(entity_id);

        Some(Self {
            entity_id: entity_id.to_owned(),
            name: name.to_owned(),
            state: value
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_owned(),
            rgb: rgb_from_attributes(attributes),
            brightness: attributes
                .get("brightness")
                .and_then(Value::as_u64)
                .map(|value| value.min(255) as u8),
        })
    }

    /// HA omits unchanged attributes from some state updates. Keep the last
    /// known colour in that case instead of flashing the lamp to black.
    fn merge_missing(mut self, previous: &Self) -> Self {
        if self.rgb.is_none() {
            self.rgb = previous.rgb;
        }
        if self.brightness.is_none() {
            self.brightness = previous.brightness;
        }
        self
    }
}

fn rgb_from_attributes(attributes: &Value) -> Option<[u8; 3]> {
    let rgb = attributes.get("rgb_color")?.as_array()?;
    if rgb.len() < 3 {
        return None;
    }

    Some([
        rgb[0].as_u64()?.min(255) as u8,
        rgb[1].as_u64()?.min(255) as u8,
        rgb[2].as_u64()?.min(255) as u8,
    ])
}

/// Snapshot shared between the network task and FFI callers.
#[derive(Clone, Debug, Default, Serialize)]
pub struct HaSnapshot {
    pub connected: bool,
    pub error: Option<String>,
    pub lights: Vec<LightState>,
}

impl HaSnapshot {
    pub(crate) fn apply_state_event(&mut self, event: &Value) {
        let data = event.get("data").unwrap_or(&Value::Null);
        let Some(entity_id) = data.get("entity_id").and_then(Value::as_str) else {
            return;
        };
        if !entity_id.starts_with("light.") {
            return;
        }

        let new_state = data.get("new_state").unwrap_or(&Value::Null);
        if new_state.is_null() {
            self.lights.retain(|light| light.entity_id != entity_id);
            return;
        }

        let Some(light) = LightState::from_ha_state(new_state) else {
            return;
        };

        if let Some(existing) = self
            .lights
            .iter_mut()
            .find(|existing| existing.entity_id == light.entity_id)
        {
            let merged = light.merge_missing(existing);
            *existing = merged;
        } else {
            self.lights.push(light);
            self.lights.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
        }
    }

    pub(crate) fn replace_lights(&mut self, lights: Vec<LightState>) {
        let previous = std::mem::take(&mut self.lights);
        let mut merged = Vec::with_capacity(lights.len());

        for light in lights {
            if let Some(old) = previous.iter().find(|old| old.entity_id == light.entity_id) {
                merged.push(light.merge_missing(old));
            } else {
                merged.push(light);
            }
        }

        merged.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
        self.lights = merged;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn filters_non_lights_and_parses_attributes() {
        let state = json!({
            "entity_id": "light.desk",
            "state": "on",
            "attributes": {
                "friendly_name": "Desk lamp",
                "rgb_color": [12, 34, 56],
                "brightness": 200
            }
        });

        let light = LightState::from_ha_state(&state).unwrap();
        assert_eq!(light.entity_id, "light.desk");
        assert_eq!(light.name, "Desk lamp");
        assert_eq!(light.rgb, Some([12, 34, 56]));
        assert_eq!(light.brightness, Some(200));

        let switch = json!({"entity_id": "switch.desk", "state": "on"});
        assert!(LightState::from_ha_state(&switch).is_none());
    }

    #[test]
    fn state_event_merges_and_removes_lights() {
        let mut snapshot = HaSnapshot::default();
        snapshot.apply_state_event(&json!({
            "data": {
                "entity_id": "light.desk",
                "new_state": {
                    "entity_id": "light.desk",
                    "state": "on",
                    "attributes": {
                        "friendly_name": "Desk",
                        "rgb_color": [1, 2, 3],
                        "brightness": 10
                    }
                }
            }
        }));

        // A brightness-only update must retain the colour.
        snapshot.apply_state_event(&json!({
            "data": {
                "entity_id": "light.desk",
                "new_state": {
                    "entity_id": "light.desk",
                    "state": "on",
                    "attributes": {"friendly_name": "Desk", "brightness": 20}
                }
            }
        }));

        assert_eq!(snapshot.lights[0].rgb, Some([1, 2, 3]));
        assert_eq!(snapshot.lights[0].brightness, Some(20));

        snapshot.apply_state_event(&json!({
            "data": {"entity_id": "light.desk", "new_state": null}
        }));
        assert!(snapshot.lights.is_empty());
    }
}
