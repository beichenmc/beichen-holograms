use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::placeholder::contains_dynamic_placeholder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BillboardMode {
    Fixed,
    Vertical,
    Horizontal,
    #[default]
    Center,
}

impl BillboardMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fixed" => Some(Self::Fixed),
            "vertical" => Some(Self::Vertical),
            "horizontal" => Some(Self::Horizontal),
            "center" => Some(Self::Center),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Center,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum HoloLine {
    Text { content: String },
    Item { item: String },
}

impl HoloLine {
    /// Parse a user-entered line. Lines prefixed with `#ICON:` or `item:` become `HoloLine::Item`.
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if let Some(item) = trimmed
            .strip_prefix("#ICON:")
            .or_else(|| trimmed.strip_prefix("#icon:"))
            .or_else(|| trimmed.strip_prefix("item:"))
            .or_else(|| trimmed.strip_prefix("ITEM:"))
        {
            let id = item.trim();
            if !id.is_empty() {
                let canonical = if id.contains(':') {
                    id.to_ascii_lowercase()
                } else {
                    format!("minecraft:{}", id.to_ascii_lowercase())
                };
                return Self::Item { item: canonical };
            }
        }
        Self::Text {
            content: raw.to_string(),
        }
    }

    pub fn is_dynamic(&self) -> bool {
        match self {
            Self::Text { content } => contains_dynamic_placeholder(content),
            Self::Item { .. } => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HoloPage {
    #[serde(default)]
    pub lines: Vec<HoloLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hologram {
    pub name: String,
    pub world: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    #[serde(default)]
    pub yaw: f32,
    #[serde(default)]
    pub pitch: f32,
    #[serde(default)]
    pub billboard: BillboardMode,
    /// Packed ARGB background color (`0x40000000` default vanilla translucent black, `0` transparent).
    #[serde(default = "default_background")]
    pub background: i32,
    #[serde(default)]
    pub default_background: bool,
    /// Text opacity (`-1` = fully opaque, or `0..=255` mapped to signed byte).
    #[serde(default = "default_text_opacity")]
    pub text_opacity: i8,
    #[serde(default)]
    pub shadow: bool,
    #[serde(default)]
    pub see_through: bool,
    #[serde(default)]
    pub alignment: TextAlign,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default = "default_line_spacing")]
    pub line_spacing: f64,
    #[serde(default = "default_view_range")]
    pub view_range: f32,
    #[serde(default)]
    pub active_page: usize,
    #[serde(default)]
    pub pages: Vec<HoloPage>,
}

fn default_background() -> i32 {
    0x4000_0000
}

fn default_text_opacity() -> i8 {
    -1
}

fn default_scale() -> f32 {
    1.0
}

fn default_line_spacing() -> f64 {
    0.28
}

fn default_view_range() -> f32 {
    1.0
}

impl Hologram {
    pub fn new(name: String, world: String, x: f64, y: f64, z: f64, first_line: Option<String>) -> Self {
        let lines = match first_line {
            Some(l) if !l.is_empty() => vec![HoloLine::parse(&l)],
            _ => vec![HoloLine::Text {
                content: format!("<gold>{name}</gold>"),
            }],
        };
        Self {
            name,
            world,
            x,
            y,
            z,
            yaw: 0.0,
            pitch: 0.0,
            billboard: BillboardMode::Center,
            background: default_background(),
            default_background: false,
            text_opacity: default_text_opacity(),
            shadow: false,
            see_through: false,
            alignment: TextAlign::Center,
            scale: default_scale(),
            line_spacing: default_line_spacing(),
            view_range: default_view_range(),
            active_page: 0,
            pages: vec![HoloPage { lines }],
        }
    }

    pub fn current_lines(&self) -> &[HoloLine] {
        self.pages
            .get(self.active_page)
            .or_else(|| self.pages.first())
            .map(|p| p.lines.as_slice())
            .unwrap_or(&[])
    }

    pub fn current_lines_mut(&mut self) -> &mut Vec<HoloLine> {
        if self.pages.is_empty() {
            self.pages.push(HoloPage::default());
            self.active_page = 0;
        }
        if self.active_page >= self.pages.len() {
            self.active_page = self.pages.len() - 1;
        }
        &mut self.pages[self.active_page].lines
    }

    /// Compute the Y coordinate for line `idx` (0 = top line, stacked downward by `line_spacing * scale`).
    pub fn line_y(&self, idx: usize) -> f64 {
        let step = self.line_spacing * (self.scale.max(0.1) as f64);
        self.y - (idx as f64) * step
    }

    pub fn has_dynamic_lines(&self) -> bool {
        self.current_lines().iter().any(HoloLine::is_dynamic)
    }
}

pub fn normalize_holo_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 48 {
        return Err("Hologram name must be 1..=48 characters.".to_string());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Hologram name may only contain letters, digits, '_' and '-'.".to_string());
    }
    Ok(trimmed)
}

/// Parse `#AARRGGBB`, `#RRGGBB`, `transparent`, or `default` into `(background_argb, default_background)`.
pub fn parse_background(raw: &str) -> Result<(i32, bool), String> {
    let s = raw.trim().to_ascii_lowercase();
    if s == "transparent" || s == "none" || s == "clear" {
        return Ok((0, false));
    }
    if s == "default" {
        return Ok((0x4000_0000, true));
    }
    let hex = s.strip_prefix('#').or_else(|| s.strip_prefix("0x")).unwrap_or(&s);
    match hex.len() {
        8 => u32::from_str_radix(hex, 16)
            .map(|v| (v as i32, false))
            .map_err(|_| "Invalid hex ARGB color (expected #AARRGGBB).".to_string()),
        6 => u32::from_str_radix(hex, 16)
            .map(|v| ((0xFF00_0000u32 | v) as i32, false))
            .map_err(|_| "Invalid hex RGB color (expected #RRGGBB).".to_string()),
        _ => Err("Expected #AARRGGBB, #RRGGBB, 'transparent', or 'default'.".to_string()),
    }
}

#[derive(Debug, Default, Clone)]
pub struct HologramManager {
    holograms: BTreeMap<String, Hologram>,
}

impl HologramManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_map(holograms: BTreeMap<String, Hologram>) -> Self {
        Self { holograms }
    }

    pub fn all(&self) -> &BTreeMap<String, Hologram> {
        &self.holograms
    }

    pub fn get(&self, name: &str) -> Option<&Hologram> {
        self.holograms.get(&name.trim().to_ascii_lowercase())
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Hologram> {
        self.holograms.get_mut(&name.trim().to_ascii_lowercase())
    }

    pub fn create(&mut self, mut holo: Hologram) -> Result<String, String> {
        let norm = normalize_holo_name(&holo.name)?;
        if self.holograms.contains_key(&norm) {
            return Err(format!("Hologram '{norm}' already exists."));
        }
        holo.name = norm.clone();
        self.holograms.insert(norm.clone(), holo);
        Ok(norm)
    }

    pub fn delete(&mut self, name: &str) -> Option<Hologram> {
        self.holograms.remove(&name.trim().to_ascii_lowercase())
    }

    pub fn any_dynamic(&self) -> bool {
        self.holograms.values().any(Hologram::has_dynamic_lines)
    }
}
