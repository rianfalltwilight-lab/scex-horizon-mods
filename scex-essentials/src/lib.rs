//! **SCEX Essentials** — Pure-Rust server essentials mod for Horizon (Minecraft: Java Edition 26.3).
//!
//! Benchmarked on FTB Essentials with CMI-inspired administration, online/offline inventory
//! inspection, portable workstations, role-based cooldowns/warmups, and live tick/mob diagnostics.

pub mod commands;
pub mod config;
pub mod storage;
pub mod text_ui;

use config::{CONFIG_FILE_NAME, DEFAULT_CONFIG_TOML, ScexConfig};
use mod_api::{
    self, CommandSource, Config, ConfigKind, ConfigLoadingEvent, ConfigReloadingEvent, Flow, Hooks,
    HostSide, LevelRandomHost, LivingIncomingDamageEvent, PlayerCommandEvent, PlayerDiedEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerMoveEvent, PlayerSpawnLocationEvent,
    RegisterCommandsEvent, RegisterConfigsEvent, RunModCommandEvent, ServerChatEvent, ServerHost,
    ServerTickEvent, ServerTickPhase, TabCompleteEvent,
};
use std::sync::Mutex;
use storage::{AfkState, RuntimeState, SavedLocation};
use text_ui::{
    COLOR_ACCENT, COLOR_ERROR, COLOR_SUCCESS, dimension_label, format_duration_secs, format_uuid,
    unix_now_secs,
};

pub const MOD_ID: &str = "scex_essentials";

/// Commands that move the player, refused while frozen.
const FREEZE_BLOCKED: &[&str] = &[
    "home", "spawn", "warp", "back", "rtp", "top", "tpa", "tpahere", "tpaccept", "tp", "teleport",
];

/// Commands that send a message to other players, refused while muted.
const MUTE_BLOCKED: &[&str] = &["msg", "tell", "w", "me", "teammsg", "tm", "say"];

pub struct ScexEssentials {
    config: Mutex<ScexConfig>,
    state: Mutex<RuntimeState>,
}

impl Default for ScexEssentials {
    fn default() -> Self {
        Self {
            config: Mutex::new(ScexConfig::default()),
            state: Mutex::new(RuntimeState::default()),
        }
    }
}

impl ScexEssentials {
    fn lock_config(&self) -> std::sync::MutexGuard<'_, ScexConfig> {
        self.config.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, RuntimeState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn apply_config_text(&self, mod_id: &str, text: &str) {
        if mod_id != MOD_ID {
            return;
        }
        if let Ok(parsed) = ScexConfig::parse_toml(text) {
            *self.lock_config() = parsed;
        }
    }

    fn notify_afk_return(
        host: &mut dyn ServerHost,
        brand: &str,
        uuid: u128,
        name: &str,
        ignore_sleeping: bool,
        broadcast: bool,
        vanished: bool,
    ) {
        if let Some(player) = host.player(uuid) {
            if ignore_sleeping && !vanished {
                let _ = player.set_sleep_ignored(host, false);
            }
            if broadcast && !vanished {
                let _ = host
                    .messages()
                    .broadcast(text_ui::info(brand, format!("* {name} 回到了游戏。")));
            } else {
                let _ = player.tell(host, text_ui::info(brand, "欢迎回来，已退出挂机状态。"));
            }
        }
    }
}

#[mod_api::horizon_mod]
impl Hooks for ScexEssentials {
    fn register_configs(&self, _host: HostSide, event: &mut RegisterConfigsEvent<'_>) {
        event.configs.push(
            Config::new(MOD_ID, ConfigKind::Server, DEFAULT_CONFIG_TOML).file(CONFIG_FILE_NAME),
        );
    }

    fn config_loading(&self, _host: HostSide, event: &mut ConfigLoadingEvent<'_>) {
        self.apply_config_text(&event.config.mod_id, &event.config.text);
    }

    fn config_reloading(&self, _host: HostSide, event: &mut ConfigReloadingEvent<'_>) {
        self.apply_config_text(&event.config.mod_id, &event.config.text);
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.extend(commands::build_commands());
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        if !host.on(MOD_ID) {
            return Flow::Continue;
        }
        let mut cfg = self.lock_config();
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        // Any non-/afk command counts as player activity
        let is_afk_cmd = event.command.literals.first().map(String::as_str) == Some("afk");
        if !is_afk_cmd && let CommandSource::Player { player, .. } = event.source {
            let uuid = player.uuid();
            if state.record_activity(uuid).is_some() {
                let name = player.name(host).unwrap_or_else(|| format_uuid(uuid));
                let vanished = state.vanished_players.contains(&uuid);
                Self::notify_afk_return(
                    host,
                    &cfg.general.prefix,
                    uuid,
                    &name,
                    cfg.afk.ignore_sleeping,
                    cfg.afk.broadcast_afk,
                    vanished,
                );
            }
        }

        commands::dispatch(host, event.source, event.command, &mut cfg, &mut state)
    }

    fn tab_complete(&self, host: &mut dyn ServerHost, event: &mut TabCompleteEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let cfg = self.lock_config();
        let mut state = self.lock_state();
        state.ensure_world(host, None);
        commands::handle_tab_complete(host, event, &cfg, &state);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        let ServerTickPhase::ServerTickEnd {
            world_running: true,
        } = event.phase
        else {
            return;
        };
        if !host.on(MOD_ID) {
            return;
        }

        let cfg = self.lock_config().clone();
        let mut state = self.lock_state();
        state.ensure_world(host, Some(event.context.epoch));
        state.current_tick = state.current_tick.saturating_add(1);

        commands::teleport::tick_pending_teleports(host, &cfg, &mut state);
        commands::admin::finish_mob_sample_if_due(host, &cfg, &mut state);

        // Once per second (20 ticks): refresh entity_id -> uuid map & evaluate auto-AFK
        if state.current_tick.is_multiple_of(20) {
            let players = host.players().server_players();
            // `player_move` is not heard while riding, so a frozen player is kept off mounts here.
            for p in &players {
                if state.frozen_players.contains(&p.uuid()) {
                    let _ = p.entity().stop_riding(host);
                }
            }
            state.entity_id_to_uuid.clear();
            for p in &players {
                state
                    .entity_id_to_uuid
                    .insert(p.entity().id() as i32, p.uuid());
            }

            if cfg.afk.enabled && cfg.afk.auto_afk_secs > 0 && host.server_has_time() {
                let threshold_ticks = cfg.afk.auto_afk_secs.saturating_mul(20);
                let now_tick = state.current_tick;
                for p in players {
                    let uuid = p.uuid();
                    let entry = state.afk.entry(uuid).or_insert(AfkState {
                        last_active_tick: now_tick,
                        is_afk: false,
                        reason: None,
                    });
                    if !entry.is_afk
                        && now_tick.saturating_sub(entry.last_active_tick) >= threshold_ticks
                    {
                        entry.is_afk = true;
                        entry.reason = None;
                        let vanished = state.vanished_players.contains(&uuid);
                        if cfg.afk.ignore_sleeping && !vanished {
                            let _ = p.set_sleep_ignored(host, true);
                        }
                        let name = p.name(host).unwrap_or_else(|| format_uuid(uuid));
                        if cfg.afk.broadcast_afk && !vanished {
                            let _ = host.messages().broadcast(text_ui::info(
                                &cfg.general.prefix,
                                format!("* {name} 暂时挂机了。"),
                            ));
                        } else {
                            let _ = p.tell(
                                host,
                                text_ui::info(
                                    &cfg.general.prefix,
                                    "你因长时间未操作已进入挂机状态。",
                                ),
                            );
                        }
                    }
                }
            }
        }
    }

    fn player_spawn_location(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerSpawnLocationEvent<'_>,
    ) {
        if !host.on(MOD_ID) {
            return;
        }
        let cfg = self.lock_config();
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        let uuid_key = format_uuid(event.player);
        let first_join = !state.world.seen_players.contains_key(&uuid_key);
        if (cfg.general.force_spawn_on_join || first_join)
            && let Some(spawn) = state.world.spawn.as_ref()
            && let Some(dim) = spawn.to_level_dimension()
        {
            *event.level = dim;
            *event.position = [spawn.x, spawn.y, spawn.z];
            event.yaw = spawn.yaw;
            event.pitch = spawn.pitch;
        }
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let cfg = self.lock_config().clone();
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        let uuid = event.player;
        let uuid_key = format_uuid(uuid);
        let tick = state.current_tick;
        state.afk.insert(
            uuid,
            AfkState {
                last_active_tick: tick,
                is_afk: false,
                reason: None,
            },
        );

        if let Some(player) = host.player(uuid) {
            state
                .entity_id_to_uuid
                .insert(player.entity().id() as i32, uuid);
            // The host keeps `hide` and `set_sleep_ignored` across a rejoin, but this mod's
            // session state starts fresh: read the vanish back and drop a leftover AFK exemption.
            if matches!(player.hidden(host), Some(Some(_))) {
                state.vanished_players.insert(uuid);
            } else {
                state.vanished_players.remove(&uuid);
                if cfg.afk.ignore_sleeping {
                    let _ = player.set_sleep_ignored(host, false);
                }
            }
            if let Some(err) = state.world.load_error.clone()
                && player.permission_level(host).unwrap_or(0) >= 2
            {
                let _ = player.tell(
                    host,
                    text_ui::error(
                        &cfg.general.prefix,
                        format!(
                            "世界数据读取失败，写入已暂停: {err}。修好文件后执行 /scex reload。"
                        ),
                    ),
                );
            }
            let loc = SavedLocation::from_player(host, player);
            state.world.touch_player(uuid, event.name, loc);
            let _ = state.world.save(host);

            if cfg.general.restore_nickname_on_join
                && let Some(nick) = state.world.nicknames.get(&uuid_key)
            {
                let _ = player.set_nickname(host, Some(nick.as_str()));
                let _ = player.set_list_name(
                    host,
                    Some(text_ui::colored(format!("~{nick}"), COLOR_ACCENT)),
                );
            }

            let welcome = cfg.general.welcome_message.trim();
            if !welcome.is_empty() {
                let _ = player.tell(host, text_ui::info(&cfg.general.prefix, welcome));
            }
        } else {
            state.world.touch_player(uuid, event.name, None);
            let _ = state.world.save(host);
        }
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        let uuid = event.player;
        let loc = host
            .player(uuid)
            .and_then(|p| SavedLocation::from_player(host, p));
        state.world.touch_player(uuid, event.name, loc);
        state.pending_teleports.remove(&uuid);
        state.afk.remove(&uuid);
        state.vanished_players.remove(&uuid);
        state.entity_id_to_uuid.retain(|_, v| *v != uuid);
        let _ = state.world.save(host);
    }

    fn player_died(&self, host: &mut dyn ServerHost, event: &mut PlayerDiedEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let cfg = self.lock_config().clone();
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        let uuid = event.player;
        state.pending_teleports.remove(&uuid);
        if !cfg.teleport.record_back_on_death {
            return;
        }
        let Some(player) = host.player(uuid) else {
            return;
        };
        let Some(death_loc) = SavedLocation::from_player(host, player) else {
            return;
        };

        state
            .world
            .back_locations
            .insert(format_uuid(uuid), death_loc.clone());
        let _ = state.world.save(host);

        let msg = text_ui::prefix(&cfg.general.prefix)
            .append(text_ui::colored(
                format!(
                    "已记录死亡坐标 {} {}，重生后可 ",
                    dimension_label(&death_loc.dimension),
                    death_loc.format_coords()
                ),
                text_ui::COLOR_INFO,
            ))
            .append(text_ui::run_button(
                "[↩ 点击 /back 返回]",
                COLOR_SUCCESS,
                "/back",
                "点击执行 /back 返回死亡地点",
            ));
        let _ = player.tell(host, msg);
    }

    fn player_move(&self, host: &mut dyn ServerHost, event: &mut PlayerMoveEvent) -> Flow {
        if !host.on(MOD_ID) {
            return Flow::Continue;
        }
        let cfg = self.lock_config().clone();
        let mut state = self.lock_state();

        let dx = event.to[0] - event.from[0];
        let dy = event.to[1] - event.from[1];
        let dz = event.to[2] - event.from[2];
        let dist_sq = dx * dx + dy * dy + dz * dz;

        if state.frozen_players.contains(&event.player) && dist_sq > 0.000_1 {
            if let Some(player) = host.player(event.player) {
                let _ = player.action_bar(
                    host,
                    text_ui::colored("❄ 你当前处于冻结状态，无法移动", COLOR_ERROR),
                );
            }
            return Flow::Cancel;
        }

        if dist_sq > 0.0225
            && state.record_activity(event.player).is_some()
            && let Some(player) = host.player(event.player)
        {
            let name = player
                .name(host)
                .unwrap_or_else(|| format_uuid(event.player));
            let vanished = state.vanished_players.contains(&event.player);
            Self::notify_afk_return(
                host,
                &cfg.general.prefix,
                event.player,
                &name,
                cfg.afk.ignore_sleeping,
                cfg.afk.broadcast_afk,
                vanished,
            );
        }

        Flow::Continue
    }

    fn living_incoming_damage(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut LivingIncomingDamageEvent<'_>,
    ) -> Flow {
        if event.kind != "minecraft:player" {
            return Flow::Continue;
        }

        let cfg = self.lock_config();
        let mut state = self.lock_state();
        let Some(&uuid) = state.entity_id_to_uuid.get(&event.entity) else {
            return Flow::Continue;
        };

        if state.god_players.contains(&uuid)
            && !matches!(
                event.source.damage_type,
                "minecraft:generic_kill" | "minecraft:out_of_world"
            )
        {
            return Flow::Cancel;
        }

        if cfg.teleport.cancel_warmup_on_damage {
            state.pending_teleports.remove(&uuid);
        }

        Flow::Continue
    }

    fn player_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerCommandEvent<'_>,
    ) -> Flow {
        if !host.on(MOD_ID) {
            return Flow::Continue;
        }
        let cfg = self.lock_config().clone();
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        let root = event
            .command
            .split_whitespace()
            .next()
            .unwrap_or("")
            .rsplit(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        // A frozen player may not leave through a teleport command either.
        if state.frozen_players.contains(&event.player) && FREEZE_BLOCKED.contains(&root.as_str()) {
            event.replies.push(text_ui::error(
                &cfg.general.prefix,
                "你当前处于冻结状态，无法传送。",
            ));
            return Flow::Cancel;
        }

        // A mute covers every way a player speaks to others, not only public chat.
        if MUTE_BLOCKED.contains(&root.as_str()) {
            let uuid_key = format_uuid(event.player);
            let now = unix_now_secs();
            if let Some(mute) = state.world.mutes.get(&uuid_key)
                && mute.is_active(now)
            {
                let rem = mute
                    .remaining_secs(now)
                    .map(format_duration_secs)
                    .unwrap_or_else(|| "永久".to_owned());
                let reason = mute.reason.clone();
                event.replies.push(text_ui::error(
                    &cfg.general.prefix,
                    format!("你已被禁言，暂时无法发言（剩余: {rem}，原因: {reason}）。"),
                ));
                return Flow::Cancel;
            }
        }

        Flow::Continue
    }

    fn server_chat(&self, host: &mut dyn ServerHost, event: &mut ServerChatEvent<'_>) -> Flow {
        if !host.on(MOD_ID) {
            return Flow::Continue;
        }
        let cfg = self.lock_config().clone();
        let mut state = self.lock_state();
        state.ensure_world(host, None);

        let uuid_key = format_uuid(event.player);
        let now = unix_now_secs();
        if let Some(mute) = state.world.mutes.get(&uuid_key).cloned() {
            if mute.is_active(now) {
                if let Some(player) = host.player(event.player) {
                    let rem = mute
                        .remaining_secs(now)
                        .map(format_duration_secs)
                        .unwrap_or_else(|| "永久".to_owned());
                    let _ = player.tell(
                        host,
                        text_ui::error(
                            &cfg.general.prefix,
                            format!(
                                "你已被禁言，暂时无法发言（剩余: {rem}，原因: {}）。",
                                mute.reason
                            ),
                        ),
                    );
                }
                return Flow::Cancel;
            }
            state.world.mutes.remove(&uuid_key);
            let _ = state.world.save(host);
        }

        if state.record_activity(event.player).is_some() {
            let vanished = state.vanished_players.contains(&event.player);
            Self::notify_afk_return(
                host,
                &cfg.general.prefix,
                event.player,
                event.username,
                cfg.afk.ignore_sleeping,
                cfg.afk.broadcast_afk,
                vanished,
            );
        }

        Flow::Continue
    }
}
