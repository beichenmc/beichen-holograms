use crate::model::{HoloLine, Hologram};

pub const PREFIX: &str = "<dark_gray>[<light_purple>Holograms</light_purple>]</dark_gray> ";

pub fn escape_mm(input: &str) -> String {
    input.replace('<', "\\<")
}

pub fn format_holo_info(h: &Hologram) -> Vec<String> {
    let mut lines = vec![
        format!(
            "{PREFIX}<light_purple>Hologram <white>{}</white></light_purple> <gray>(page {}/{})</gray>",
            escape_mm(&h.name),
            h.active_page + 1,
            h.pages.len().max(1)
        ),
        format!(
            "<gray>Location:</gray> <white>{} ({:.2}, {:.2}, {:.2})</white>",
            escape_mm(&h.world),
            h.x,
            h.y,
            h.z
        ),
        format!(
            "<gray>Style:</gray> <white>billboard={:?}, scale={:.2}, spacing={:.2}, shadow={}, seethrough={}, viewrange={:.1}</white>",
            h.billboard, h.scale, h.line_spacing, h.shadow, h.see_through, h.view_range
        ),
    ];
    for (i, line) in h.current_lines().iter().enumerate() {
        match line {
            HoloLine::Text { content } => {
                lines.push(format!(" <gray>{}.</gray> <white>{}</white>", i + 1, escape_mm(content)));
            }
            HoloLine::Item { item } => {
                lines.push(format!(" <gray>{}.</gray> <aqua>[Item: {}]</aqua>", i + 1, escape_mm(item)));
            }
        }
    }
    lines
}

pub fn format_help() -> Vec<String> {
    vec![
        format!("{PREFIX}<light_purple>Commands:</light_purple>"),
        "<yellow>/holo create <name> [text...]</yellow> <gray>- Create hologram at your position</gray>".to_string(),
        "<yellow>/holo delete <name></yellow> <gray>- Delete hologram</gray>".to_string(),
        "<yellow>/holo list | info <name></yellow> <gray>- List or inspect holograms</gray>".to_string(),
        "<yellow>/holo movehere <name> | teleport <name></yellow>".to_string(),
        "<yellow>/holo addline <name> <text|#ICON:item></yellow>".to_string(),
        "<yellow>/holo setline|insertline <name> <line#> <text></yellow>".to_string(),
        "<yellow>/holo removeline <name> <line#></yellow>".to_string(),
        "<yellow>/holo billboard <name> <center|fixed|vertical|horizontal></yellow>".to_string(),
        "<yellow>/holo scale <name> <num> | spacing <name> <num> | viewrange <name> <num></yellow>".to_string(),
        "<yellow>/holo background <name> <#AARRGGBB|transparent|default></yellow>".to_string(),
        "<yellow>/holo shadow <name> <true|false> | seethrough <name> <true|false></yellow>".to_string(),
        "<yellow>/holo page <name> <add|remove|next|prev|set> [idx]</yellow>".to_string(),
        "<yellow>/holo reload</yellow> <gray>- Reload and respawn holograms</gray>".to_string(),
    ]
}
