//! Teleportation suite: Homes, Warps, Spawn, TPA/TPAHere, Back, RTP, Top, and Warmup/Cooldown engine.

use crate::commands::{CallerPlayer, arg_player, arg_string, is_safe_point_name, require_player};
use crate::config::ScexConfig;
use crate::storage::{
    CooldownKind, PendingTeleport, RuntimeState, SavedLocation, TeleportGoal, TpaKind, TpaRequest,
};
use crate::text_ui::{
    self, COLOR_ACCENT, COLOR_ERROR, COLOR_HIGHLIGHT, COLOR_INFO, COLOR_MUTED, COLOR_SUCCESS,
    dimension_label, format_duration_secs, format_uuid, unix_now_secs,
};
use mod_api::{CommandInvocation, CommandSource, Host, LevelRef, PlayerRef, ServerHost, Text};

/// Initiate a teleport (either immediate or after warmup) with optional cooldown and `/back` recording.
pub fn initiate_teleport(
    host: &mut dyn ServerHost,
    caller: &CallerPlayer,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
    goal: TeleportGoal,
    label: String,
    cooldown: Option<(CooldownKind, u64)>,
    record_back: bool,
) {
    let brand = &cfg.general.prefix;
    if !caller.role.bypass_cooldowns
        && let Some((kind, _)) = cooldown
        && let Some(rem) = state.check_cooldown(caller.uuid, kind)
    {
        let _ = caller.player.tell(
            host,
            text_ui::warn(
                brand,
                format!("传送冷却中，请等待 {} 后再试。", format_duration_secs(rem)),
            ),
        );
        return;
    }

    let warmup_secs = if caller.role.bypass_cooldowns {
        0
    } else {
        caller.role.warmup_secs
    };

    if warmup_secs == 0 {
        execute_teleport_goal(
            host,
            caller.player,
            caller.uuid,
            cfg,
            state,
            &goal,
            &label,
            cooldown.filter(|_| !caller.role.bypass_cooldowns),
            record_back,
        );
        return;
    }

    let origin_pos = caller
        .player
        .entity()
        .position(host)
        .unwrap_or([0.0, 0.0, 0.0]);
    let execute_tick = state.current_tick.saturating_add(warmup_secs * 20);
    state.pending_teleports.insert(
        caller.uuid,
        PendingTeleport {
            goal,
            label: label.clone(),
            origin_pos,
            execute_tick,
            cooldown: cooldown.filter(|_| !caller.role.bypass_cooldowns),
            record_back,
            last_shown_secs: warmup_secs,
        },
    );

    let hint = if cfg.teleport.cancel_warmup_on_move {
        "期间请勿移动"
    } else {
        "请稍候"
    };
    let _ = caller.player.tell(
        host,
        text_ui::info(
            brand,
            format!("正在前往 {label}，将在 {warmup_secs} 秒后传送（{hint}）…"),
        ),
    );
    let _ = caller.player.action_bar(
        host,
        text_ui::colored(
            format!("⏳ 前往 {label} 倒计时: {warmup_secs} 秒"),
            COLOR_HIGHLIGHT,
        ),
    );
}

#[allow(clippy::too_many_arguments)]
fn execute_teleport_goal(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    uuid: u128,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
    goal: &TeleportGoal,
    label: &str,
    cooldown: Option<(CooldownKind, u64)>,
    record_back: bool,
) {
    let brand = &cfg.general.prefix;
    let destination = match goal {
        TeleportGoal::Fixed(loc) => loc.clone(),
        TeleportGoal::FollowPlayer {
            target_uuid,
            target_name,
        } => {
            let Some(target) = host.player(*target_uuid) else {
                let _ = player.tell(
                    host,
                    text_ui::error(brand, format!("目标玩家 {target_name} 已离线，传送取消。")),
                );
                return;
            };
            let Some(loc) = SavedLocation::from_player(host, target) else {
                let _ = player.tell(
                    host,
                    text_ui::error(brand, format!("无法读取玩家 {target_name} 的当前位置。")),
                );
                return;
            };
            loc
        }
    };

    let previous = SavedLocation::from_player(host, player);
    if !destination.teleport_player(host, player) {
        let _ = player.tell(
            host,
            text_ui::error(
                brand,
                format!("传送至 {label} 失败（目标维度未加载或不可达）。"),
            ),
        );
        return;
    }

    if cfg.teleport.record_back_on_teleport
        && record_back
        && let Some(prev) = previous
    {
        state.world.back_locations.insert(format_uuid(uuid), prev);
        let _ = state.world.save(host);
    }

    if let Some((kind, secs)) = cooldown {
        state.set_cooldown(uuid, kind, secs);
    }

    let _ = player.tell(host, text_ui::success(brand, format!("已传送至 {label}。")));
    let _ = player.action_bar(
        host,
        text_ui::colored(format!("✔ 已抵达 {label}"), COLOR_SUCCESS),
    );
}

/// Process pending warmup countdowns and due teleports once per server tick.
pub fn tick_pending_teleports(
    host: &mut dyn ServerHost,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    if state.pending_teleports.is_empty() {
        return;
    }
    let now = state.current_tick;
    let uuids: Vec<u128> = state.pending_teleports.keys().copied().collect();

    for uuid in uuids {
        let Some(player) = host.player(uuid) else {
            state.pending_teleports.remove(&uuid);
            continue;
        };

        // Checked against the start point every tick: `player_move` misses slow steps
        // (sneaking, cobwebs) and is not heard at all while riding.
        if cfg.teleport.cancel_warmup_on_move
            && let Some(pending) = state.pending_teleports.get(&uuid)
            && let Some(pos) = player.entity().position(host)
        {
            let d = [
                pos[0] - pending.origin_pos[0],
                pos[1] - pending.origin_pos[1],
                pos[2] - pending.origin_pos[2],
            ];
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > 0.09 {
                let label = pending.label.clone();
                state.pending_teleports.remove(&uuid);
                let _ = player.tell(
                    host,
                    text_ui::warn(
                        &cfg.general.prefix,
                        format!("检测到移动，前往 {label} 的传送已取消。"),
                    ),
                );
                let _ =
                    player.action_bar(host, text_ui::colored("✖ 传送因移动已取消", COLOR_ERROR));
                continue;
            }
        }

        let due = state
            .pending_teleports
            .get(&uuid)
            .is_some_and(|p| now >= p.execute_tick);

        if due {
            if let Some(pending) = state.pending_teleports.remove(&uuid) {
                execute_teleport_goal(
                    host,
                    player,
                    uuid,
                    cfg,
                    state,
                    &pending.goal,
                    &pending.label,
                    pending.cooldown,
                    pending.record_back,
                );
            }
        } else if let Some(pending) = state.pending_teleports.get_mut(&uuid) {
            let rem_secs = (pending.execute_tick - now).div_ceil(20);
            if rem_secs != pending.last_shown_secs {
                pending.last_shown_secs = rem_secs;
                let _ = player.action_bar(
                    host,
                    text_ui::colored(
                        format!("⏳ 前往 {} 倒计时: {} 秒", pending.label, rem_secs),
                        COLOR_HIGHLIGHT,
                    ),
                );
            }
        }
    }
}

pub fn cmd_sethome(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let name = arg_string(cmd, "name")
        .unwrap_or("home")
        .to_ascii_lowercase();
    if !is_safe_point_name(&name) {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                "家名称仅支持 1~24 位英文字母、数字、下划线或连字符。",
            ),
        );
        return;
    }
    let Some(loc) = SavedLocation::from_player(host, caller.player) else {
        let _ = caller
            .player
            .tell(host, text_ui::error(brand, "无法读取当前坐标。"));
        return;
    };

    let uuid_key = format_uuid(caller.uuid);
    let homes = state.world.homes.entry(uuid_key).or_default();
    if !homes.contains_key(&name) && homes.len() >= caller.role.max_homes {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                format!(
                    "已达到身份组 `{}` 的家数量上限（{}/{}）。请先执行 /delhome 删除旧家。",
                    caller.role_name,
                    homes.len(),
                    caller.role.max_homes
                ),
            ),
        );
        return;
    }

    let existed = homes.insert(name.clone(), loc.clone()).is_some();
    let total = homes.len();
    let _ = state.world.save(host);

    let verb = if existed { "已更新" } else { "已设置" };
    let _ = caller.player.tell(
        host,
        text_ui::success(
            brand,
            format!(
                "{verb}家 `{name}` 于 {} {}（当前 {total}/{}）。",
                dimension_label(&loc.dimension),
                loc.format_coords(),
                caller.role.max_homes
            ),
        ),
    );
}

pub fn cmd_home(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let uuid_key = format_uuid(caller.uuid);
    let Some(homes) = state.world.homes.get(&uuid_key) else {
        let _ = caller.player.tell(
            host,
            text_ui::warn(
                brand,
                "你还没有设置任何家，使用 /sethome [名称] 创建一个吧。",
            ),
        );
        return;
    };
    if homes.is_empty() {
        let _ = caller.player.tell(
            host,
            text_ui::warn(
                brand,
                "你还没有设置任何家，使用 /sethome [名称] 创建一个吧。",
            ),
        );
        return;
    }

    let target_name = if let Some(explicit) = arg_string(cmd, "name") {
        explicit.to_ascii_lowercase()
    } else if homes.contains_key("home") {
        "home".to_owned()
    } else if homes.len() == 1 {
        homes.keys().next().cloned().unwrap_or_default()
    } else {
        cmd_homes(host, source, cfg, state);
        return;
    };

    let Some(loc) = homes.get(&target_name).cloned() else {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                format!("未找到名为 `{target_name}` 的家，输入 /homes 查看列表。"),
            ),
        );
        return;
    };

    initiate_teleport(
        host,
        &caller,
        cfg,
        state,
        TeleportGoal::Fixed(loc),
        format!("家 `{target_name}`"),
        Some((CooldownKind::Home, caller.role.home_cooldown_secs)),
        true,
    );
}

pub fn cmd_delhome(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let Some(raw_name) = arg_string(cmd, "name") else {
        return;
    };
    let name = raw_name.to_ascii_lowercase();
    let uuid_key = format_uuid(caller.uuid);
    let removed = state
        .world
        .homes
        .get_mut(&uuid_key)
        .and_then(|h| h.remove(&name))
        .is_some();

    if removed {
        let _ = state.world.save(host);
        let _ = caller.player.tell(
            host,
            text_ui::success(brand, format!("已删除家 `{name}`。")),
        );
    } else {
        let _ = caller.player.tell(
            host,
            text_ui::error(brand, format!("未找到名为 `{name}` 的家。")),
        );
    }
}

pub fn cmd_homes(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let uuid_key = format_uuid(caller.uuid);
    let Some(homes) = state.world.homes.get(&uuid_key).filter(|h| !h.is_empty()) else {
        let _ = caller.player.tell(
            host,
            text_ui::info(brand, "你当前没有保存的家，使用 /sethome [名称] 设置。"),
        );
        return;
    };

    let _ = caller.player.tell(
        host,
        text_ui::prefix(brand).append(text_ui::bold(
            format!("我的家列表 ({}/{})", homes.len(), caller.role.max_homes),
            COLOR_HIGHLIGHT,
        )),
    );
    for (name, loc) in homes {
        let row = Text::literal("  • ")
            .with_style(text_ui::style_color(COLOR_MUTED))
            .append(text_ui::bold(name, COLOR_ACCENT))
            .append(text_ui::colored(
                format!(
                    " — {} {} ",
                    dimension_label(&loc.dimension),
                    loc.format_coords()
                ),
                COLOR_INFO,
            ))
            .append(text_ui::run_button(
                "[传送]",
                COLOR_SUCCESS,
                format!("/home {name}"),
                format!("点击传送至家 {name}"),
            ))
            .append(Text::literal(" "))
            .append(text_ui::suggest_button(
                "[删除]",
                COLOR_ERROR,
                format!("/delhome {name}"),
                format!("点击填入删除指令 /delhome {name}"),
            ));
        let _ = caller.player.tell(host, row);
    }
}

pub fn cmd_setwarp(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let Some(raw) = arg_string(cmd, "name") else {
        return;
    };
    let name = raw.to_ascii_lowercase();
    if !is_safe_point_name(&name) {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                "地标名称仅支持 1~24 位英文字母、数字、下划线或连字符。",
            ),
        );
        return;
    }
    let Some(loc) = SavedLocation::from_player(host, caller.player) else {
        return;
    };
    state.world.warps.insert(name.clone(), loc.clone());
    let _ = state.world.save(host);
    let _ = caller.player.tell(
        host,
        text_ui::success(
            brand,
            format!(
                "已设置公共地标 `{name}` 于 {} {}。",
                dimension_label(&loc.dimension),
                loc.format_coords()
            ),
        ),
    );
}

pub fn cmd_delwarp(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let Some(raw) = arg_string(cmd, "name") else {
        return;
    };
    let name = raw.to_ascii_lowercase();
    if state.world.warps.remove(&name).is_some() {
        let _ = state.world.save(host);
        text_ui::reply(
            host,
            source,
            text_ui::success(brand, format!("已删除公共地标 `{name}`。")),
        );
    } else {
        text_ui::reply(
            host,
            source,
            text_ui::error(brand, format!("未找到名为 `{name}` 的地标。")),
        );
    }
}

pub fn cmd_warp(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(raw) = arg_string(cmd, "name") else {
        cmd_warps(host, source, cfg, state);
        return;
    };
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let name = raw.to_ascii_lowercase();
    let Some(loc) = state.world.warps.get(&name).cloned() else {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                format!("未找到地标 `{name}`，输入 /warps 查看可用地标。"),
            ),
        );
        return;
    };
    initiate_teleport(
        host,
        &caller,
        cfg,
        state,
        TeleportGoal::Fixed(loc),
        format!("地标 `{name}`"),
        Some((CooldownKind::Warp, caller.role.warp_cooldown_secs)),
        true,
    );
}

pub fn cmd_warps(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &RuntimeState,
) {
    let brand = &cfg.general.prefix;
    if state.world.warps.is_empty() {
        text_ui::reply(
            host,
            source,
            text_ui::info(brand, "服务器暂未设置任何公共地标。"),
        );
        return;
    }
    text_ui::reply(
        host,
        source,
        text_ui::prefix(brand).append(text_ui::bold(
            format!("公共地标列表 ({})", state.world.warps.len()),
            COLOR_HIGHLIGHT,
        )),
    );
    for (name, loc) in &state.world.warps {
        let row = Text::literal("  • ")
            .with_style(text_ui::style_color(COLOR_MUTED))
            .append(text_ui::bold(name, COLOR_ACCENT))
            .append(text_ui::colored(
                format!(
                    " — {} {} ",
                    dimension_label(&loc.dimension),
                    loc.format_coords()
                ),
                COLOR_INFO,
            ))
            .append(text_ui::run_button(
                "[传送]",
                COLOR_SUCCESS,
                format!("/warp {name}"),
                format!("点击前往地标 {name}"),
            ));
        text_ui::reply(host, source, row);
    }
}

pub fn cmd_setspawn(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let Some(loc) = SavedLocation::from_player(host, caller.player) else {
        return;
    };
    if loc.dimension == "minecraft:overworld"
        && let Some(overworld) = host.level("minecraft:overworld")
    {
        let bx = loc.x.floor() as i32;
        let by = loc.y.floor() as i32;
        let bz = loc.z.floor() as i32;
        let _ = overworld.set_respawn_data(host, [bx, by, bz], loc.yaw, loc.pitch);
    }
    state.world.spawn = Some(loc.clone());
    let _ = state.world.save(host);
    let _ = caller.player.tell(
        host,
        text_ui::success(
            brand,
            format!(
                "已设置主城出生点于 {} {}。",
                dimension_label(&loc.dimension),
                loc.format_coords()
            ),
        ),
    );
}

pub fn cmd_spawn(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let spawn_loc = state.world.spawn.clone().or_else(|| {
        let overworld = host.level("minecraft:overworld")?;
        let data = overworld.respawn_data(host)?;
        Some(SavedLocation::new(
            "minecraft:overworld",
            [
                data.pos[0] as f64 + 0.5,
                data.pos[1] as f64,
                data.pos[2] as f64 + 0.5,
            ],
            [data.yaw, data.pitch],
        ))
    });

    let Some(loc) = spawn_loc else {
        let _ = caller
            .player
            .tell(host, text_ui::error(brand, "当前无法解析主世界出生点。"));
        return;
    };

    initiate_teleport(
        host,
        &caller,
        cfg,
        state,
        TeleportGoal::Fixed(loc),
        "主城出生点".to_owned(),
        Some((CooldownKind::Spawn, caller.role.spawn_cooldown_secs)),
        true,
    );
}

pub fn cmd_tpa(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
    here: bool,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let Some(target) = arg_player(cmd, "target") else {
        return;
    };
    let target_uuid = target.uuid();
    if target_uuid == caller.uuid {
        let _ = caller
            .player
            .tell(host, text_ui::warn(brand, "不能向自己发送传送请求。"));
        return;
    }

    if !caller.role.bypass_cooldowns
        && let Some(rem) = state.check_cooldown(caller.uuid, CooldownKind::Tpa)
    {
        let _ = caller.player.tell(
            host,
            text_ui::warn(
                brand,
                format!("TPA 请求冷却中，请等待 {}。", format_duration_secs(rem)),
            ),
        );
        return;
    }

    state.purge_expired_tpa();
    let target_name = target
        .name(host)
        .unwrap_or_else(|| format_uuid(target_uuid));
    state
        .tpa_requests
        .retain(|r| !(r.sender_uuid == caller.uuid && r.target_uuid == target_uuid));

    let kind = if here {
        TpaKind::TargetHere
    } else {
        TpaKind::ToTarget
    };
    let expire_secs = cfg.teleport.tpa_expire_secs.max(10);
    state.tpa_requests.push(TpaRequest {
        sender_uuid: caller.uuid,
        sender_name: caller.name.clone(),
        target_uuid,
        target_name: target_name.clone(),
        kind,
        expires_tick: state.current_tick.saturating_add(expire_secs * 20),
    });

    if !caller.role.bypass_cooldowns {
        state.set_cooldown(
            caller.uuid,
            CooldownKind::Tpa,
            caller.role.tpa_cooldown_secs,
        );
    }

    let action_desc = if here {
        "邀请你传送到 TA 身边"
    } else {
        "请求传送到你身边"
    };

    let _ = caller.player.tell(
        host,
        text_ui::success(
            brand,
            format!(
                "已向 {target_name} 发送传送请求（{expire_secs} 秒内有效，/tpcancel 可撤回）。"
            ),
        ),
    );

    let prompt = text_ui::prefix(brand)
        .append(text_ui::bold(&caller.name, COLOR_HIGHLIGHT))
        .append(text_ui::colored(format!(" {action_desc}："), COLOR_INFO))
        .append(text_ui::run_button(
            "[✔ 接受]",
            COLOR_SUCCESS,
            format!("/tpaccept {}", caller.name),
            format!("接受 {} 的传送请求", caller.name),
        ))
        .append(Text::literal(" "))
        .append(text_ui::run_button(
            "[✖ 拒绝]",
            COLOR_ERROR,
            format!("/tpdeny {}", caller.name),
            format!("拒绝 {} 的传送请求", caller.name),
        ))
        .append(text_ui::colored(
            format!(" ({expire_secs}秒有效)"),
            COLOR_MUTED,
        ));
    let _ = target.tell(host, prompt);
}

pub fn cmd_tpaccept(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    state.purge_expired_tpa();

    let sender_filter = arg_string(cmd, "sender");
    let idx = state.tpa_requests.iter().rposition(|r| {
        r.target_uuid == caller.uuid
            && sender_filter.is_none_or(|f| r.sender_name.eq_ignore_ascii_case(f))
    });

    let Some(idx) = idx else {
        let _ = caller
            .player
            .tell(host, text_ui::warn(brand, "当前没有待处理的传送请求。"));
        return;
    };

    let req = state.tpa_requests.remove(idx);
    let Some(sender_player) = host.player(req.sender_uuid) else {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                format!("玩家 {} 已离线，请求已失效。", req.sender_name),
            ),
        );
        return;
    };

    let _ = caller.player.tell(
        host,
        text_ui::success(brand, format!("已接受 {} 的传送请求。", req.sender_name)),
    );
    let _ = sender_player.tell(
        host,
        text_ui::success(brand, format!("{} 接受了你的传送请求！", caller.name)),
    );

    match req.kind {
        TpaKind::ToTarget => {
            let sender_op = sender_player.permission_level(host).unwrap_or(0);
            let (role_name, role) = cfg.resolve_role(
                req.sender_uuid,
                &req.sender_name,
                sender_op,
                &state.world.role_overrides,
            );
            let mover = CallerPlayer {
                player: sender_player,
                uuid: req.sender_uuid,
                name: req.sender_name,
                op_level: sender_op,
                role_name,
                role,
            };
            initiate_teleport(
                host,
                &mover,
                cfg,
                state,
                TeleportGoal::FollowPlayer {
                    target_uuid: caller.uuid,
                    target_name: caller.name.clone(),
                },
                format!("玩家 {}", caller.name),
                None,
                true,
            );
        }
        TpaKind::TargetHere => {
            initiate_teleport(
                host,
                &caller,
                cfg,
                state,
                TeleportGoal::FollowPlayer {
                    target_uuid: req.sender_uuid,
                    target_name: req.sender_name.clone(),
                },
                format!("玩家 {}", req.sender_name),
                None,
                true,
            );
        }
    }
}

pub fn cmd_tpdeny(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    state.purge_expired_tpa();

    let sender_filter = arg_string(cmd, "sender");
    let idx = state.tpa_requests.iter().rposition(|r| {
        r.target_uuid == caller.uuid
            && sender_filter.is_none_or(|f| r.sender_name.eq_ignore_ascii_case(f))
    });

    let Some(idx) = idx else {
        let _ = caller
            .player
            .tell(host, text_ui::warn(brand, "当前没有待处理的传送请求。"));
        return;
    };

    let req = state.tpa_requests.remove(idx);
    let _ = caller.player.tell(
        host,
        text_ui::info(brand, format!("已拒绝 {} 的传送请求。", req.sender_name)),
    );
    if let Some(sender) = host.player(req.sender_uuid) {
        let _ = sender.tell(
            host,
            text_ui::warn(brand, format!("{} 拒绝了你的传送请求。", caller.name)),
        );
    }
}

pub fn cmd_tpcancel(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    let before = state.tpa_requests.len();
    state.tpa_requests.retain(|r| r.sender_uuid != caller.uuid);
    let cancelled_warmup = state.pending_teleports.remove(&caller.uuid).is_some();

    if state.tpa_requests.len() < before || cancelled_warmup {
        let _ = caller
            .player
            .tell(host, text_ui::info(brand, "已取消待处理的传送请求与读条。"));
    } else {
        let _ = caller
            .player
            .tell(host, text_ui::warn(brand, "你当前没有发出中的传送请求。"));
    }
}

pub fn cmd_back(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    if !caller.role.allow_back {
        let _ = caller.player.tell(
            host,
            text_ui::error(brand, "你所在的身份组未开启 /back 权限。"),
        );
        return;
    }

    let key = format_uuid(caller.uuid);
    let Some(loc) = state.world.back_locations.get(&key).cloned() else {
        let _ = caller.player.tell(
            host,
            text_ui::warn(brand, "暂无可返回的上一次位置或死亡点。"),
        );
        return;
    };

    initiate_teleport(
        host,
        &caller,
        cfg,
        state,
        TeleportGoal::Fixed(loc.clone()),
        format!("上一位置 ({})", dimension_label(&loc.dimension)),
        Some((CooldownKind::Back, caller.role.back_cooldown_secs)),
        true,
    );
}

pub fn cmd_rtp(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    if !caller.role.allow_rtp {
        let _ = caller.player.tell(
            host,
            text_ui::error(brand, "你所在的身份组未开启 /rtp 权限。"),
        );
        return;
    }

    if !caller.role.bypass_cooldowns
        && let Some(rem) = state.check_cooldown(caller.uuid, CooldownKind::Rtp)
    {
        let _ = caller.player.tell(
            host,
            text_ui::warn(
                brand,
                format!("随机传送冷却中，请等待 {}。", format_duration_secs(rem)),
            ),
        );
        return;
    }

    let dim = caller
        .player
        .dimension(host)
        .map(|d| d.to_string())
        .unwrap_or_else(|| "minecraft:overworld".to_owned());

    if !cfg.teleport.rtp_allowed_dimensions.is_empty()
        && !cfg
            .teleport
            .rtp_allowed_dimensions
            .iter()
            .any(|d| d == &dim)
    {
        let _ = caller.player.tell(
            host,
            text_ui::error(
                brand,
                format!("当前维度 ({}) 不允许使用 /rtp。", dimension_label(&dim)),
            ),
        );
        return;
    }

    let Some(level) = host.level(&dim) else {
        let _ = caller
            .player
            .tell(host, text_ui::error(brand, "当前维度句柄不可用。"));
        return;
    };

    let border = level.world_border(host).unwrap_or([
        -29_999_984.0,
        -29_999_984.0,
        29_999_984.0,
        29_999_984.0,
    ]);
    let center_x = ((border[0] + border[2]) * 0.5).clamp(-1_000_000.0, 1_000_000.0);
    let center_z = ((border[1] + border[3]) * 0.5).clamp(-1_000_000.0, 1_000_000.0);
    let player_pos = caller
        .player
        .entity()
        .position(host)
        .unwrap_or([center_x, 64.0, center_z]);

    let mut rng = SplitMix64::new(
        unix_now_secs()
            ^ state.current_tick.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (caller.uuid as u64)
            ^ ((caller.uuid >> 64) as u64),
    );

    let min_r = cfg.teleport.rtp_min_radius as f64;
    let max_r = cfg.teleport.rtp_max_radius as f64;
    let attempts = cfg.teleport.rtp_max_attempts;

    let mut found: Option<SavedLocation> = None;

    // Pass 1: full configured radius around border/spawn center on loaded columns
    for _ in 0..attempts {
        let angle = rng.next_f64() * std::f64::consts::TAU;
        let dist = min_r + rng.next_f64() * (max_r - min_r);
        let x = inside_border(center_x + angle.cos() * dist, border[0], border[2]).floor() as i32;
        let z = inside_border(center_z + angle.sin() * dist, border[1], border[3]).floor() as i32;
        if let Some(y) = find_safe_surface_y(host, level, x, z) {
            found = Some(SavedLocation::new(
                dim.clone(),
                [x as f64 + 0.5, y, z as f64 + 0.5],
                [0.0, 0.0],
            ));
            break;
        }
    }

    // Pass 2: fallback within currently loaded chunks near player (64..=224 blocks) so fresh worlds still succeed without synchronous chunk generation stalls
    if found.is_none() {
        for _ in 0..attempts {
            let angle = rng.next_f64() * std::f64::consts::TAU;
            let dist = 48.0 + rng.next_f64() * 144.0;
            let x = inside_border(player_pos[0] + angle.cos() * dist, border[0], border[2]).floor()
                as i32;
            let z = inside_border(player_pos[2] + angle.sin() * dist, border[1], border[3]).floor()
                as i32;
            if let Some(y) = find_safe_surface_y(host, level, x, z) {
                found = Some(SavedLocation::new(
                    dim.clone(),
                    [x as f64 + 0.5, y, z as f64 + 0.5],
                    [0.0, 0.0],
                ));
                break;
            }
        }
    }

    let Some(dest) = found else {
        let _ = caller.player.tell(
            host,
            text_ui::warn(
                brand,
                "未能在已加载区块内找到安全落点（已避免水/岩浆与未加载区块卡服），请稍后再试。",
            ),
        );
        return;
    };

    let coords_label = format!("随机安全点 {}", dest.format_coords());
    initiate_teleport(
        host,
        &caller,
        cfg,
        state,
        TeleportGoal::Fixed(dest),
        coords_label,
        Some((CooldownKind::Rtp, caller.role.rtp_cooldown_secs)),
        true,
    );
}

pub fn cmd_top(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let Some(caller) = require_player(host, source, cfg, state) else {
        return;
    };
    let brand = &cfg.general.prefix;
    if !caller.role.allow_top {
        let _ = caller.player.tell(
            host,
            text_ui::error(brand, "你所在的身份组未开启 /top 权限。"),
        );
        return;
    }

    let Some(dim) = caller.player.dimension(host).map(|d| d.to_string()) else {
        return;
    };
    let Some(level) = host.level(&dim) else {
        return;
    };
    let Some(pos) = caller.player.entity().position(host) else {
        return;
    };
    let rot = caller.player.entity().rotation(host).unwrap_or([0.0, 0.0]);
    let bx = pos[0].floor() as i32;
    let bz = pos[2].floor() as i32;

    let Some(top_y) = find_safe_surface_y(host, level, bx, bz) else {
        let _ = caller.player.tell(
            host,
            text_ui::warn(brand, "当前位置上方未找到安全落脚方块。"),
        );
        return;
    };

    let dest = SavedLocation::new(dim, [bx as f64 + 0.5, top_y, bz as f64 + 0.5], rot);
    initiate_teleport(
        host,
        &caller,
        cfg,
        state,
        TeleportGoal::Fixed(dest),
        "顶部地表".to_owned(),
        None,
        true,
    );
}

/// Scan a loaded column `(x, z)` from top to bottom for a dry, solid-floored, 2-block-tall clear spot.
pub fn find_safe_surface_y(host: &dyn Host, level: LevelRef, x: i32, z: i32) -> Option<f64> {
    let shape = level.dimension_shape(host)?;
    let min_y = shape.min_y + 1;
    let top_cap = if shape.has_ceiling {
        shape.min_y + shape.logical_height.min(shape.height) - 3
    } else {
        shape.min_y + shape.height - 3
    };
    if !level.is_loaded(host, [x, min_y, z]) {
        return None;
    }

    let mut y = top_cap;
    while y >= min_y {
        let floor_pos = [x, y - 1, z];
        let feet_pos = [x, y, z];
        let head_pos = [x, y + 1, z];

        let floor_dry = level
            .fluid_state(host, floor_pos)
            .is_some_and(|f| f.is_empty());
        let floor_solid = level
            .block_floor_height(host, floor_pos)
            .is_some_and(|h| h.is_finite() && h > 0.5);

        if floor_dry && floor_solid {
            let feet_dry = level
                .fluid_state(host, feet_pos)
                .is_some_and(|f| f.is_empty());
            let head_dry = level
                .fluid_state(host, head_pos)
                .is_some_and(|f| f.is_empty());
            let box_clear = level
                .has_collisions(
                    host,
                    [
                        x as f64 + 0.2,
                        y as f64 + 0.01,
                        z as f64 + 0.2,
                        x as f64 + 0.8,
                        y as f64 + 1.8,
                        z as f64 + 0.8,
                    ],
                )
                .is_some_and(|collides| !collides);

            if feet_dry && head_dry && box_clear {
                return Some(y as f64);
            }
        }
        y -= 1;
    }
    None
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0xCAFE_BABE_DEAD_BEEF
            } else {
                seed
            },
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

/// Keeps `v` at least 4 blocks inside the border `[lo, hi]`, or at its middle when the border is
/// too narrow for that (`f64::clamp` panics when its bounds cross).
fn inside_border(v: f64, lo: f64, hi: f64) -> f64 {
    let (min, max) = (lo + 4.0, hi - 4.0);
    if min <= max {
        v.clamp(min, max)
    } else {
        (lo + hi) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::inside_border;

    #[test]
    fn rtp_point_stays_inside_a_border_narrower_than_its_margin() {
        // `/worldborder set 6` centred on 0: the 4-block margin crosses, which used to panic.
        assert_eq!(inside_border(100.0, -3.0, 3.0), 0.0);
        assert_eq!(inside_border(100.0, -50.0, 50.0), 46.0);
        assert_eq!(inside_border(-100.0, -50.0, 50.0), -46.0);
    }
}
