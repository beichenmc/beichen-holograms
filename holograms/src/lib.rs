#![forbid(unsafe_code)]
//! `holograms` — Independent Rust/WASM Display-entity hologram plugin for BeichenMC.
//!
//! Uses `minecraft:text_display` and `minecraft:item_display` via `entity::spawn_display`
//! and `entity::set_display`, with zero-orphan despawn/respawn lifecycle and on-demand
//! dynamic placeholder refresh.

use std::collections::HashMap;
use std::sync::LazyLock;

use beichen_plugin_bindings::Guest;
use beichen_plugin_bindings::bindings;
use beichen_plugin_bindings::bindings::beichenmc::plugin::commands::{CommandSender, SenderKind};
use beichen_plugin_bindings::bindings::beichenmc::plugin::entity::{
    self, Billboard, DisplayContent, DisplayItem, DisplaySpec, DisplayText, DisplayTransform,
    ItemDisplayContext, TextAlignment,
};
use beichen_plugin_bindings::bindings::beichenmc::plugin::events::{self, Event, EventKind};
use beichen_plugin_bindings::bindings::beichenmc::plugin::types::{
    ChatTarget, Location, Priority, Vec3,
};
use beichen_plugin_bindings::bindings::beichenmc::plugin::{
    inventory, log, player, scheduler, server, storage,
};
use beichen_plugin_fmt::minimessage_to_json;
use holograms_core::format::{PREFIX, escape_mm, format_help, format_holo_info};
use holograms_core::model::{
    BillboardMode, HoloLine, HoloPage, Hologram, HologramManager, TextAlign, parse_background,
};
use holograms_core::placeholder::{PlaceholderContext, expand_placeholders};
use holograms_core::storage::{deserialize_holograms, serialize_holograms};
use parking_lot::Mutex;

const HOLOGRAMS_FILE: &str = "holograms.yml";
const COMMANDS: &[&str] = &["holo", "hd", "hologram"];
const REFRESH_PERIOD_TICKS: u32 = 20;

struct SpawnedLine {
    eid: i32,
    last_rendered: String,
    is_dynamic: bool,
}

struct Runtime {
    manager: HologramManager,
    spawned: HashMap<String, Vec<SpawnedLine>>,
    refresh_task: Option<u32>,
    dirty: bool,
}

impl Runtime {
    fn new() -> Self {
        Self {
            manager: HologramManager::new(),
            spawned: HashMap::new(),
            refresh_task: None,
            dirty: false,
        }
    }

    fn load_and_spawn(&mut self) {
        self.despawn_all();
        if let Some(bytes) = storage::read_file(HOLOGRAMS_FILE) {
            if let Ok(raw) = std::str::from_utf8(&bytes) {
                match deserialize_holograms(raw) {
                    Ok(mgr) => self.manager = mgr,
                    Err(e) => log::log(log::Level::Warn, &format!("holograms: {e}")),
                }
            }
        }
        self.dirty = false;
        let names: Vec<String> = self.manager.all().keys().cloned().collect();
        for name in names {
            self.respawn_one(&name);
        }
        self.sync_refresh_task();
    }

    fn save(&mut self) {
        match serialize_holograms(&self.manager) {
            Ok(yaml) => {
                if let Err(e) = storage::write_file(HOLOGRAMS_FILE, yaml.as_bytes()) {
                    log::log(log::Level::Error, &format!("holograms: save failed: {e}"));
                } else {
                    self.dirty = false;
                }
            }
            Err(e) => log::log(log::Level::Error, &format!("holograms: {e}")),
        }
    }

    fn despawn_one(&mut self, name: &str) {
        if let Some(lines) = self.spawned.remove(name) {
            for sl in lines {
                entity::remove(sl.eid);
            }
        }
    }

    fn despawn_all(&mut self) {
        for (_, lines) in self.spawned.drain() {
            for sl in lines {
                entity::remove(sl.eid);
            }
        }
    }

    fn respawn_one(&mut self, name: &str) {
        self.despawn_one(name);
        let Some(holo) = self.manager.get(name).cloned() else {
            return;
        };

        let online = server::online_players().len();
        let max_players = server::get_max_players();
        let tps = server::tps();
        let ctx = PlaceholderContext {
            online,
            max_players,
            tps,
            world: &holo.world,
        };

        let mut spawned_lines = Vec::new();
        for (idx, line) in holo.current_lines().iter().enumerate() {
            let y = holo.line_y(idx);
            let pos = Vec3 {
                x: holo.x,
                y,
                z: holo.z,
            };
            let (spec, rendered, is_dyn) = match line {
                HoloLine::Text { content } => {
                    let expanded = expand_placeholders(content, &ctx);
                    let json = minimessage_to_json(&expanded);
                    let spec = build_text_spec(&holo, json);
                    (spec, expanded, line.is_dynamic())
                }
                HoloLine::Item { item } => {
                    let Some(stack) = inventory::make_item(item, 1) else {
                        continue;
                    };
                    let spec = build_item_spec(&holo, stack);
                    (spec, item.clone(), false)
                }
            };

            if let Some(eid) = entity::spawn_display(&holo.world, pos, &spec) {
                spawned_lines.push(SpawnedLine {
                    eid,
                    last_rendered: rendered,
                    is_dynamic: is_dyn,
                });
            }
        }

        if !spawned_lines.is_empty() {
            self.spawned.insert(holo.name, spawned_lines);
        }
    }

    fn sync_refresh_task(&mut self) {
        let need_timer = self.manager.any_dynamic();
        if need_timer && self.refresh_task.is_none() {
            let id = scheduler::run_task_timer(REFRESH_PERIOD_TICKS, REFRESH_PERIOD_TICKS);
            self.refresh_task = Some(id);
        } else if !need_timer {
            if let Some(id) = self.refresh_task.take() {
                scheduler::cancel_task(id);
            }
        }
    }

    fn refresh_dynamic_holograms(&mut self) {
        let online = server::online_players().len();
        let max_players = server::get_max_players();
        let tps = server::tps();

        for (name, lines) in &mut self.spawned {
            let Some(holo) = self.manager.get(name) else {
                continue;
            };
            let ctx = PlaceholderContext {
                online,
                max_players,
                tps,
                world: &holo.world,
            };
            let current = holo.current_lines();
            for (idx, sl) in lines.iter_mut().enumerate() {
                if !sl.is_dynamic {
                    continue;
                }
                if let Some(HoloLine::Text { content }) = current.get(idx) {
                    let expanded = expand_placeholders(content, &ctx);
                    if expanded != sl.last_rendered {
                        let json = minimessage_to_json(&expanded);
                        let spec = DisplaySpec {
                            content: Some(DisplayContent::Text(DisplayText {
                                text: json,
                                line_width: 200,
                                background: holo.background,
                                text_opacity: holo.text_opacity,
                                shadow: holo.shadow,
                                see_through: holo.see_through,
                                default_background: holo.default_background,
                                alignment: to_wit_align(holo.alignment),
                            })),
                            transform: None,
                            billboard: None,
                            brightness: None,
                            view_range: None,
                            shadow_radius: None,
                            shadow_strength: None,
                            width: None,
                            height: None,
                            glow_color: None,
                            teleport_duration: None,
                            interpolation_delay: None,
                            interpolation_duration: None,
                        };
                        entity::set_display(sl.eid, &spec);
                        sl.last_rendered = expanded;
                    }
                }
            }
        }
    }
}

static RUNTIME: LazyLock<Mutex<Option<Runtime>>> = LazyLock::new(|| Mutex::new(None));

struct HologramsPlugin;

fn to_wit_billboard(b: BillboardMode) -> Billboard {
    match b {
        BillboardMode::Fixed => Billboard::Fixed,
        BillboardMode::Vertical => Billboard::Vertical,
        BillboardMode::Horizontal => Billboard::Horizontal,
        BillboardMode::Center => Billboard::Center,
    }
}

fn to_wit_align(a: TextAlign) -> TextAlignment {
    match a {
        TextAlign::Center => TextAlignment::Center,
        TextAlign::Left => TextAlignment::Left,
        TextAlign::Right => TextAlignment::Right,
    }
}

fn build_transform(scale: f32) -> DisplayTransform {
    let s = scale.clamp(0.05, 16.0) as f64;
    DisplayTransform {
        translation: Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        scale: Vec3 { x: s, y: s, z: s },
        left_rotation: (0.0, 0.0, 0.0, 1.0),
        right_rotation: (0.0, 0.0, 0.0, 1.0),
    }
}

fn build_text_spec(holo: &Hologram, json_text: String) -> DisplaySpec {
    DisplaySpec {
        content: Some(DisplayContent::Text(DisplayText {
            text: json_text,
            line_width: 200,
            background: holo.background,
            text_opacity: holo.text_opacity,
            shadow: holo.shadow,
            see_through: holo.see_through,
            default_background: holo.default_background,
            alignment: to_wit_align(holo.alignment),
        })),
        transform: Some(build_transform(holo.scale)),
        billboard: Some(to_wit_billboard(holo.billboard)),
        brightness: None,
        view_range: Some(holo.view_range.clamp(0.1, 64.0)),
        shadow_radius: None,
        shadow_strength: None,
        width: None,
        height: None,
        glow_color: None,
        teleport_duration: None,
        interpolation_delay: None,
        interpolation_duration: None,
    }
}

fn build_item_spec(holo: &Hologram, stack: Vec<u8>) -> DisplaySpec {
    DisplaySpec {
        content: Some(DisplayContent::Item(DisplayItem {
            stack,
            context: ItemDisplayContext::Fixed,
        })),
        transform: Some(build_transform(holo.scale * 0.5)),
        billboard: Some(to_wit_billboard(holo.billboard)),
        brightness: None,
        view_range: Some(holo.view_range.clamp(0.1, 64.0)),
        shadow_radius: None,
        shadow_strength: None,
        width: None,
        height: None,
        glow_color: None,
        teleport_duration: None,
        interpolation_delay: None,
        interpolation_duration: None,
    }
}

fn send_mm(target: ChatTarget, mm: &str) {
    server::send_chat(&target, &minimessage_to_json(mm));
}

fn reply_mm(sender: &CommandSender, mm: &str) {
    match sender.kind {
        SenderKind::Console => send_mm(ChatTarget::Console, mm),
        SenderKind::Player => {
            if let Some(ref pid) = sender.player {
                send_mm(ChatTarget::Player(pid.clone()), mm);
            }
        }
    }
}

fn has_perm(sender: &CommandSender, node: &str) -> bool {
    match sender.kind {
        SenderKind::Console => true,
        SenderKind::Player => sender.player.as_deref().is_some_and(|p| {
            player::has_permission(p, node)
                || player::has_permission(p, "holograms.*")
                || player::has_permission(p, "holograms.admin")
        }),
    }
}

fn require_player(sender: &CommandSender) -> Option<String> {
    if sender.kind != SenderKind::Player {
        reply_mm(sender, &format!("{PREFIX}<red>This command must be run by a player.</red>"));
        return None;
    }
    sender.player.clone()
}

impl Guest for HologramsPlugin {
    fn on_enable() {
        let mut rt = Runtime::new();
        events::register(EventKind::WorldLoad, Priority::Monitor, false);
        rt.load_and_spawn();
        *RUNTIME.lock() = Some(rt);
        log::log(log::Level::Info, "beichen-holograms enabled.");
    }

    fn on_disable() {
        let mut guard = RUNTIME.lock();
        if let Some(rt) = guard.as_mut() {
            if let Some(tid) = rt.refresh_task.take() {
                scheduler::cancel_task(tid);
            }
            rt.despawn_all();
            if rt.dirty {
                rt.save();
            }
        }
        *guard = None;
    }

    fn on_event(_handler: u32, event: Event) -> Event {
        if let Event::WorldLoad(ref ev) = event {
            let mut guard = RUNTIME.lock();
            if let Some(rt) = guard.as_mut() {
                let names: Vec<String> = rt
                    .manager
                    .all()
                    .values()
                    .filter(|h| h.world == ev.world)
                    .map(|h| h.name.clone())
                    .collect();
                for name in names {
                    rt.respawn_one(&name);
                }
            }
        }
        event
    }

    fn on_command(sender: CommandSender, label: String, args: Vec<String>) -> bool {
        if !COMMANDS.contains(&label.to_ascii_lowercase().as_str()) {
            return false;
        }
        handle_command(&sender, &args);
        true
    }

    fn on_tab_complete(sender: CommandSender, label: String, args: Vec<String>) -> Vec<String> {
        if !COMMANDS.contains(&label.to_ascii_lowercase().as_str()) {
            return Vec::new();
        }
        let cur = args.last().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        if args.len() <= 1 {
            let subs = [
                ("create", "holograms.admin"),
                ("delete", "holograms.admin"),
                ("list", "holograms.list"),
                ("info", "holograms.info"),
                ("movehere", "holograms.admin"),
                ("teleport", "holograms.admin"),
                ("addline", "holograms.admin"),
                ("setline", "holograms.admin"),
                ("insertline", "holograms.admin"),
                ("removeline", "holograms.admin"),
                ("billboard", "holograms.admin"),
                ("scale", "holograms.admin"),
                ("background", "holograms.admin"),
                ("shadow", "holograms.admin"),
                ("seethrough", "holograms.admin"),
                ("spacing", "holograms.admin"),
                ("viewrange", "holograms.admin"),
                ("page", "holograms.admin"),
                ("reload", "holograms.admin"),
                ("help", "holograms.info"),
            ];
            return subs
                .into_iter()
                .filter(|(s, p)| s.starts_with(&cur) && has_perm(&sender, p))
                .map(|(s, _)| s.to_string())
                .collect();
        }

        let sub = args[0].to_ascii_lowercase();
        let guard = RUNTIME.lock();
        let Some(rt) = guard.as_ref() else {
            return Vec::new();
        };
        if args.len() == 2 && !matches!(sub.as_str(), "create" | "list" | "reload" | "help") {
            return rt
                .manager
                .all()
                .keys()
                .filter(|k| k.starts_with(&cur))
                .cloned()
                .collect();
        }
        if args.len() == 3 && sub == "billboard" {
            return ["center", "fixed", "vertical", "horizontal"]
                .into_iter()
                .filter(|b| b.starts_with(&cur))
                .map(str::to_string)
                .collect();
        }
        if args.len() == 3 && matches!(sub.as_str(), "shadow" | "seethrough") {
            return ["true", "false"]
                .into_iter()
                .filter(|b| b.starts_with(&cur))
                .map(str::to_string)
                .collect();
        }
        if args.len() == 3 && sub == "page" {
            return ["add", "remove", "next", "prev", "set"]
                .into_iter()
                .filter(|b| b.starts_with(&cur))
                .map(str::to_string)
                .collect();
        }
        Vec::new()
    }

    fn on_task(task: u32) {
        let mut guard = RUNTIME.lock();
        if let Some(rt) = guard.as_mut() {
            if rt.refresh_task == Some(task) {
                rt.refresh_dynamic_holograms();
            }
        }
    }
}

fn handle_command(sender: &CommandSender, args: &[String]) {
    if args.is_empty() || args[0].eq_ignore_ascii_case("help") {
        for line in format_help() {
            reply_mm(sender, &line);
        }
        return;
    }

    let mut guard = RUNTIME.lock();
    let Some(rt) = guard.as_mut() else {
        return;
    };

    let sub = args[0].to_ascii_lowercase();
    match sub.as_str() {
        "list" => {
            if !has_perm(sender, "holograms.list") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if rt.manager.all().is_empty() {
                reply_mm(sender, &format!("{PREFIX}<gray>No holograms defined.</gray>"));
            } else {
                let items: Vec<String> = rt
                    .manager
                    .all()
                    .values()
                    .map(|h| format!("<white>{}</white><gray>({})</gray>", escape_mm(&h.name), h.current_lines().len()))
                    .collect();
                reply_mm(
                    sender,
                    &format!("{PREFIX}<light_purple>Holograms ({}):</light_purple> {}", items.len(), items.join("<gray>, </gray>")),
                );
            }
        }
        "info" => {
            if !has_perm(sender, "holograms.info") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo info <name></red>"));
                return;
            };
            if let Some(h) = rt.manager.get(name) {
                for line in format_holo_info(h) {
                    reply_mm(sender, &line);
                }
            } else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(name)));
            }
        }
        "create" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(pid) = require_player(sender) else { return };
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo create <name> [first line...]</red>"));
                return;
            };
            let Some(loc) = player::position(&pid) else { return };
            let first_line = if args.len() > 2 {
                Some(args[2..].join(" "))
            } else {
                None
            };
            let holo = Hologram::new(
                name.clone(),
                loc.world,
                loc.pos.x,
                loc.pos.y + 1.8,
                loc.pos.z,
                first_line,
            );
            match rt.manager.create(holo) {
                Ok(norm) => {
                    rt.dirty = true;
                    rt.save();
                    rt.respawn_one(&norm);
                    rt.sync_refresh_task();
                    reply_mm(sender, &format!("{PREFIX}<green>Created hologram <white>{}</white>.</green>", escape_mm(&norm)));
                }
                Err(e) => reply_mm(sender, &format!("{PREFIX}<red>{}</red>", escape_mm(&e))),
            }
        }
        "delete" | "remove" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo delete <name></red>"));
                return;
            };
            let key = name.trim().to_ascii_lowercase();
            rt.despawn_one(&key);
            if rt.manager.delete(&key).is_some() {
                rt.dirty = true;
                rt.save();
                rt.sync_refresh_task();
                reply_mm(sender, &format!("{PREFIX}<green>Deleted hologram <white>{}</white>.</green>", escape_mm(&key)));
            } else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(name)));
            }
        }
        "movehere" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(pid) = require_player(sender) else { return };
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo movehere <name></red>"));
                return;
            };
            let Some(loc) = player::position(&pid) else { return };
            let key = name.trim().to_ascii_lowercase();
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(name)));
                return;
            };
            h.world = loc.world;
            h.x = loc.pos.x;
            h.y = loc.pos.y + 1.8;
            h.z = loc.pos.z;
            h.yaw = loc.yaw;
            h.pitch = loc.pitch;
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            reply_mm(sender, &format!("{PREFIX}<green>Moved hologram <white>{}</white> to your position.</green>", escape_mm(&key)));
        }
        "teleport" | "tp" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            let Some(pid) = require_player(sender) else { return };
            let Some(name) = args.get(1) else {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo teleport <name></red>"));
                return;
            };
            let Some(h) = rt.manager.get(name) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(name)));
                return;
            };
            player::teleport_in(
                &pid,
                &Location {
                    world: h.world.clone(),
                    pos: Vec3 {
                        x: h.x,
                        y: h.y,
                        z: h.z,
                    },
                    yaw: h.yaw,
                    pitch: h.pitch,
                },
            );
            reply_mm(sender, &format!("{PREFIX}<green>Teleported to hologram <white>{}</white>.</green>", escape_mm(&h.name)));
        }
        "addline" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo addline <name> <text...></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let text = args[2..].join(" ");
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            h.current_lines_mut().push(HoloLine::parse(&text));
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            rt.sync_refresh_task();
            reply_mm(sender, &format!("{PREFIX}<green>Added line to <white>{}</white>.</green>", escape_mm(&key)));
        }
        "setline" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 4 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo setline <name> <line#> <text...></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let Ok(line_no) = args[2].parse::<usize>() else {
                reply_mm(sender, &format!("{PREFIX}<red>Line number must be >= 1.</red>"));
                return;
            };
            let text = args[3..].join(" ");
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            let lines = h.current_lines_mut();
            if line_no == 0 || line_no > lines.len() {
                reply_mm(sender, &format!("{PREFIX}<red>Line number out of range (1..={}).</red>", lines.len()));
                return;
            }
            lines[line_no - 1] = HoloLine::parse(&text);
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            rt.sync_refresh_task();
            reply_mm(sender, &format!("{PREFIX}<green>Updated line {line_no} of <white>{}</white>.</green>", escape_mm(&key)));
        }
        "insertline" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 4 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo insertline <name> <line#> <text...></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let Ok(line_no) = args[2].parse::<usize>() else {
                reply_mm(sender, &format!("{PREFIX}<red>Line number must be >= 1.</red>"));
                return;
            };
            let text = args[3..].join(" ");
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            let lines = h.current_lines_mut();
            let idx = line_no.saturating_sub(1).min(lines.len());
            lines.insert(idx, HoloLine::parse(&text));
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            rt.sync_refresh_task();
            reply_mm(sender, &format!("{PREFIX}<green>Inserted line at position {} of <white>{}</white>.</green>", idx + 1, escape_mm(&key)));
        }
        "removeline" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo removeline <name> <line#></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let Ok(line_no) = args[2].parse::<usize>() else {
                reply_mm(sender, &format!("{PREFIX}<red>Line number must be >= 1.</red>"));
                return;
            };
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            let lines = h.current_lines_mut();
            if line_no == 0 || line_no > lines.len() {
                reply_mm(sender, &format!("{PREFIX}<red>Line number out of range (1..={}).</red>", lines.len()));
                return;
            }
            lines.remove(line_no - 1);
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            rt.sync_refresh_task();
            reply_mm(sender, &format!("{PREFIX}<green>Removed line {line_no} of <white>{}</white>.</green>", escape_mm(&key)));
        }
        "billboard" | "scale" | "background" | "shadow" | "seethrough" | "spacing" | "viewrange" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo {sub} <name> <value></red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let val = &args[2];
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            let res: Result<(), String> = match sub.as_str() {
                "billboard" => match BillboardMode::parse(val) {
                    Some(b) => {
                        h.billboard = b;
                        Ok(())
                    }
                    None => Err("Expected center|fixed|vertical|horizontal.".to_string()),
                },
                "scale" => match val.parse::<f32>() {
                    Ok(s) if s.is_finite() && s > 0.0 => {
                        h.scale = s.clamp(0.05, 16.0);
                        Ok(())
                    }
                    _ => Err("Scale must be a positive number.".to_string()),
                },
                "spacing" => match val.parse::<f64>() {
                    Ok(s) if s.is_finite() && s >= 0.05 => {
                        h.line_spacing = s.clamp(0.05, 4.0);
                        Ok(())
                    }
                    _ => Err("Spacing must be >= 0.05.".to_string()),
                },
                "viewrange" => match val.parse::<f32>() {
                    Ok(v) if v.is_finite() && v > 0.0 => {
                        h.view_range = v.clamp(0.1, 64.0);
                        Ok(())
                    }
                    _ => Err("View range must be a positive number.".to_string()),
                },
                "background" => parse_background(val).map(|(bg, def)| {
                    h.background = bg;
                    h.default_background = def;
                }),
                "shadow" => match val.to_ascii_lowercase().as_str() {
                    "true" | "on" | "yes" => {
                        h.shadow = true;
                        Ok(())
                    }
                    "false" | "off" | "no" => {
                        h.shadow = false;
                        Ok(())
                    }
                    _ => Err("Expected true|false.".to_string()),
                },
                "seethrough" => match val.to_ascii_lowercase().as_str() {
                    "true" | "on" | "yes" => {
                        h.see_through = true;
                        Ok(())
                    }
                    "false" | "off" | "no" => {
                        h.see_through = false;
                        Ok(())
                    }
                    _ => Err("Expected true|false.".to_string()),
                },
                _ => Ok(()),
            };
            match res {
                Ok(()) => {
                    rt.dirty = true;
                    rt.save();
                    rt.respawn_one(&key);
                    reply_mm(sender, &format!("{PREFIX}<green>Updated <yellow>{sub}</yellow> on <white>{}</white>.</green>", escape_mm(&key)));
                }
                Err(e) => reply_mm(sender, &format!("{PREFIX}<red>{}</red>", escape_mm(&e))),
            }
        }
        "page" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            if args.len() < 3 {
                reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo page <name> <add|remove|next|prev|set> [idx]</red>"));
                return;
            }
            let key = args[1].trim().to_ascii_lowercase();
            let action = args[2].to_ascii_lowercase();
            let Some(h) = rt.manager.get_mut(&key) else {
                reply_mm(sender, &format!("{PREFIX}<red>Hologram '{}' not found.</red>", escape_mm(&args[1])));
                return;
            };
            match action.as_str() {
                "add" => {
                    h.pages.push(HoloPage {
                        lines: vec![HoloLine::Text {
                            content: format!("<gold>{} (Page {})</gold>", h.name, h.pages.len() + 1),
                        }],
                    });
                    h.active_page = h.pages.len() - 1;
                }
                "remove" => {
                    if h.pages.len() <= 1 {
                        reply_mm(sender, &format!("{PREFIX}<red>Cannot remove the last page.</red>"));
                        return;
                    }
                    h.pages.remove(h.active_page);
                    if h.active_page >= h.pages.len() {
                        h.active_page = h.pages.len() - 1;
                    }
                }
                "next" => {
                    if !h.pages.is_empty() {
                        h.active_page = (h.active_page + 1) % h.pages.len();
                    }
                }
                "prev" => {
                    if !h.pages.is_empty() {
                        h.active_page = if h.active_page == 0 {
                            h.pages.len() - 1
                        } else {
                            h.active_page - 1
                        };
                    }
                }
                "set" => {
                    let Ok(idx) = args.get(3).and_then(|s| s.parse::<usize>().ok()).ok_or(()) else {
                        reply_mm(sender, &format!("{PREFIX}<red>Usage: /holo page <name> set <page#></red>"));
                        return;
                    };
                    if idx == 0 || idx > h.pages.len() {
                        reply_mm(sender, &format!("{PREFIX}<red>Page out of range (1..={}).</red>", h.pages.len()));
                        return;
                    }
                    h.active_page = idx - 1;
                }
                _ => {
                    reply_mm(sender, &format!("{PREFIX}<red>Expected add|remove|next|prev|set.</red>"));
                    return;
                }
            }
            let page_num = h.active_page + 1;
            let total = h.pages.len();
            rt.dirty = true;
            rt.save();
            rt.respawn_one(&key);
            rt.sync_refresh_task();
            reply_mm(sender, &format!("{PREFIX}<green>Switched <white>{}</white> to page {page_num}/{total}.</green>", escape_mm(&key)));
        }
        "reload" => {
            if !has_perm(sender, "holograms.admin") {
                reply_mm(sender, &format!("{PREFIX}<red>No permission.</red>"));
                return;
            }
            rt.load_and_spawn();
            reply_mm(sender, &format!("{PREFIX}<green>Reloaded holograms.yml and respawned holograms.</green>"));
        }
        _ => reply_mm(sender, &format!("{PREFIX}<red>Unknown subcommand. Use /holo help.</red>")),
    }
}

bindings::export!(HologramsPlugin with_types_in bindings);
