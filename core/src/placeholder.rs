/// Runtime server metrics substituted into dynamic hologram lines.
#[derive(Debug, Clone)]
pub struct PlaceholderContext<'a> {
    pub online: usize,
    pub max_players: i32,
    pub tps: f64,
    pub world: &'a str,
}

const DYNAMIC_TOKENS: &[&str] = &["{online}", "{max_players}", "{tps}", "{world}"];

pub fn contains_dynamic_placeholder(input: &str) -> bool {
    DYNAMIC_TOKENS.iter().any(|tok| input.contains(tok))
}

pub fn expand_placeholders(input: &str, ctx: &PlaceholderContext<'_>) -> String {
    if !contains_dynamic_placeholder(input) {
        return input.to_string();
    }
    let tps_clamped = ctx.tps.clamp(0.0, 20.0);
    input
        .replace("{online}", &ctx.online.to_string())
        .replace("{max_players}", &ctx.max_players.to_string())
        .replace("{tps}", &format!("{tps_clamped:.1}"))
        .replace("{world}", ctx.world)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_detection_and_expansion() {
        assert!(!contains_dynamic_placeholder("Static welcome text"));
        assert!(contains_dynamic_placeholder("Players: {online}/{max_players}"));

        let ctx = PlaceholderContext {
            online: 42,
            max_players: 100,
            tps: 19.94,
            world: "minecraft:overworld",
        };
        let out = expand_placeholders(
            "Online: {online}/{max_players} | TPS: {tps} | {world}",
            &ctx,
        );
        assert_eq!(out, "Online: 42/100 | TPS: 19.9 | minecraft:overworld");
    }
}
