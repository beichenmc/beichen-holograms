use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Hologram, HologramManager};

#[derive(Debug, Default, Serialize, Deserialize)]
struct HologramsDiskFile {
    #[serde(default)]
    holograms: BTreeMap<String, Hologram>,
}

pub fn serialize_holograms(mgr: &HologramManager) -> Result<String, String> {
    let file = HologramsDiskFile {
        holograms: mgr.all().clone(),
    };
    serde_yaml::to_string(&file).map_err(|e| format!("Failed to serialize holograms.yml: {e}"))
}

pub fn deserialize_holograms(raw: &str) -> Result<HologramManager, String> {
    if raw.trim().is_empty() {
        return Ok(HologramManager::new());
    }
    let file: HologramsDiskFile =
        serde_yaml::from_str(raw).map_err(|e| format!("Invalid holograms.yml: {e}"))?;
    Ok(HologramManager::from_map(file.holograms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BillboardMode, HoloLine, parse_background};

    #[test]
    fn roundtrip_holograms_yaml_and_lines() {
        let mut mgr = HologramManager::new();
        let mut h = Hologram::new(
            "spawn_info".to_string(),
            "minecraft:overworld".to_string(),
            0.5,
            70.0,
            0.5,
            Some("<gold>Welcome! Online: {online}</gold>".to_string()),
        );
        h.current_lines_mut().push(HoloLine::parse("#ICON:diamond"));
        h.billboard = BillboardMode::Vertical;
        h.scale = 1.5;
        let (bg, def) = parse_background("#80000000").unwrap();
        h.background = bg;
        h.default_background = def;
        h.shadow = true;

        assert!(h.has_dynamic_lines());
        mgr.create(h).unwrap();
        assert!(mgr.any_dynamic());

        let yaml = serialize_holograms(&mgr).unwrap();
        let loaded = deserialize_holograms(&yaml).unwrap();
        let h2 = loaded.get("spawn_info").unwrap();
        assert_eq!(h2.billboard, BillboardMode::Vertical);
        assert_eq!(h2.scale, 1.5);
        assert_eq!(h2.current_lines().len(), 2);
        assert_eq!(
            h2.current_lines()[1],
            HoloLine::Item {
                item: "minecraft:diamond".to_string()
            }
        );
    }
}
