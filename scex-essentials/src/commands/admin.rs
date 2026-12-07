//! Moderation, online/offline inventory inspection (`/invsee`, `/endersee`),
//! vanish, freeze, mute/unmute, `/seen`, and live TPS + mob profiler (`/tps`).

use crate::commands::{arg_int, arg_player, arg_string, require_player};
use crate::config::ScexConfig;
use crate::storage::{MobSampleTask, MuteRecord, RuntimeState};
use crate::text_ui::{
    self, COLOR_ACCENT, COLOR_ERROR, COLOR_HIGHLIGHT, COLOR_INFO, COLOR_MUTED, COLOR_SUCCESS,
    COLOR_WARN, dimension_label, format_duration_secs, format_uuid, unix_now_secs,
};
use mod_api::{
    CommandInvocation, CommandSource, MobTickCost, PlayerInventoryKind, PlayerInventoryMove,
    ServerHost, Text,
};

pub fn cmd_invsee(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
    ender: bool,
) {
    let brand = &cfg.general.prefix;
    let Some(target_query) = arg_string(cmd, "target") else {
        return;
    };
    let Some((target_uuid, target_name)) = state.world.resolve_known_player(host, target_query)
    else {
        text_ui::reply(
            host,
            source,
            text_ui::error(
                brand,
                format!(
                    "未找到玩家 `{target_query}` 的在线/缓存/历史进服记录（也可直接输入 UUID）。"
                ),
            ),
        );
        return;
    };

    let kind = if ender {
        PlayerInventoryKind::Ender
    } else {
        PlayerInventoryKind::Player
    };
    let cmd_root = if ender { "endersee" } else { "invsee" };
    let container_title = if ender {
        "末影箱"
    } else {
        "背包与装备"
    };

    match cmd.literals.get(1).map(String::as_str) {
        Some("take") => {
            let Some(caller) = require_player(host, source, cfg, state) else {
                return;
            };
            let Some(slot_raw) = arg_int(cmd, "slot") else {
                return;
            };
            if slot_raw < 0 {
                return;
            }
            let slot = slot_raw as u32;
            let snapshot = match host.server_player_inventory(target_uuid, kind) {
                Ok(s) => s,
                Err(err) => {
                    let _ = caller.player.tell(
                        host,
                        text_ui::error(
                            brand,
                            format!("读取 {target_name} 的{container_title}失败: {err}"),
                        ),
                    );
                    return;
                }
            };
            let Some(Some(expected)) = snapshot.slots.get(slot as usize).cloned() else {
                let _ = caller.player.tell(
                    host,
                    text_ui::warn(brand, format!("槽位 #{slot} 当前为空。")),
                );
                return;
            };
            let item_id = expected.item().id(host);
            let count = expected.count();
            let req = PlayerInventoryMove::new(
                (target_uuid, kind, slot),
                expected,
                (caller.uuid, PlayerInventoryKind::Player),
            );
            match host.server_move_inventory_stack(&req) {
                Ok(()) => {
                    let mode_tag = if snapshot.online {
                        "在线"
                    } else {
                        "离线存档"
                    };
                    let _ = caller.player.tell(
                        host,
                        text_ui::success(
                            brand,
                            format!(
                                "已从 {target_name} ({mode_tag}) 的{container_title} #{slot} 取出 `{item_id}` ×{count}。"
                            ),
                        ),
                    );
                }
                Err(err) => {
                    let _ = caller
                        .player
                        .tell(host, text_ui::error(brand, format!("移动物品失败: {err}")));
                }
            }
        }
        Some("give") => {
            let Some(caller) = require_player(host, source, cfg, state) else {
                return;
            };
            let Some(selected) = caller.player.selected_slot(host) else {
                return;
            };
            let hand_slot = selected as u32;
            let Some((_, expected)) = caller
                .player
                .inventory_slots(host)
                .and_then(|s| s.into_iter().find(|(idx, _)| *idx == hand_slot))
            else {
                let _ = caller.player.tell(
                    host,
                    text_ui::warn(brand, "请先在主手中持有要放入目标玩家容器的物品。"),
                );
                return;
            };
            let item_id = expected.item().id(host);
            let count = expected.count();
            let req = PlayerInventoryMove::new(
                (caller.uuid, PlayerInventoryKind::Player, hand_slot),
                expected,
                (target_uuid, kind),
            );
            match host.server_move_inventory_stack(&req) {
                Ok(()) => {
                    let _ = caller.player.tell(
                        host,
                        text_ui::success(
                            brand,
                            format!("已将主手 `{item_id}` ×{count} 放入 {target_name} 的{container_title}。"),
                        ),
                    );
                }
                Err(err) => {
                    let _ = caller
                        .player
                        .tell(host, text_ui::error(brand, format!("放入物品失败: {err}")));
                }
            }
        }
        Some("clear") => {
            let Some(slot_raw) = arg_int(cmd, "slot") else {
                return;
            };
            if slot_raw < 0 {
                return;
            }
            let slot = slot_raw as u32;
            let Some(online_target) = host.player(target_uuid) else {
                text_ui::reply(
                    host,
                    source,
                    text_ui::warn(
                        brand,
                        format!(
                            "{target_name} 当前离线；为保证存档安全，请先使用 `/{cmd_root} {target_name} take {slot}` 取出后再 `/trash`。"
                        ),
                    ),
                );
                return;
            };
            let res = if ender {
                online_target.set_ender_chest_slot(host, slot, None)
            } else {
                online_target.set_inventory_slot(host, slot, None)
            };
            match res {
                Ok(()) => text_ui::reply(
                    host,
                    source,
                    text_ui::success(
                        brand,
                        format!("已清空在线玩家 {target_name} 的{container_title}槽位 #{slot}。"),
                    ),
                ),
                Err(err) => text_ui::reply(
                    host,
                    source,
                    text_ui::error(brand, format!("清空槽位失败: {err:?}")),
                ),
            }
        }
        _ => {
            let snapshot = match host.server_player_inventory(target_uuid, kind) {
                Ok(s) => s,
                Err(err) => {
                    text_ui::reply(
                        host,
                        source,
                        text_ui::error(
                            brand,
                            format!("无法读取 {target_name} 的{container_title}: {err}"),
                        ),
                    );
                    return;
                }
            };

            let status_badge = if snapshot.online {
                "[在线]"
            } else {
                "[离线存档]"
            };
            let badge_color = if snapshot.online {
                COLOR_SUCCESS
            } else {
                COLOR_WARN
            };

            let non_empty: Vec<(usize, &mod_api::ItemStack)> = snapshot
                .slots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.as_ref().map(|st| (i, st)))
                .collect();

            let header = text_ui::prefix(brand)
                .append(text_ui::bold(
                    format!("{target_name} 的{container_title} "),
                    COLOR_HIGHLIGHT,
                ))
                .append(text_ui::bold(status_badge, badge_color))
                .append(text_ui::colored(
                    format!(" ({}/{} 格非空) ", non_empty.len(), snapshot.slots.len()),
                    COLOR_MUTED,
                ))
                .append(text_ui::run_button(
                    "[⬆ 塞入主手物品]",
                    COLOR_ACCENT,
                    format!("/{cmd_root} {target_name} give"),
                    format!("将你当前主手物品放入 {target_name} 的{container_title}"),
                ));
            text_ui::reply(host, source, header);

            if non_empty.is_empty() {
                text_ui::reply(
                    host,
                    source,
                    text_ui::colored("  （容器为空）", COLOR_MUTED),
                );
                return;
            }

            for (slot, stack) in non_empty {
                let slot_tag = slot_label(ender, slot);
                let item_id = stack.item().id(host);
                let dmg = if stack.is_damaged() {
                    format!(" [损耗:{}]", stack.damage())
                } else {
                    String::new()
                };
                let mut row = Text::literal(format!("  #{slot:02} {slot_tag} "))
                    .with_style(text_ui::style_color(COLOR_MUTED))
                    .append(text_ui::colored(
                        format!("{item_id} ×{}{dmg} ", stack.count()),
                        COLOR_INFO,
                    ))
                    .append(text_ui::run_button(
                        "[取出]",
                        COLOR_SUCCESS,
                        format!("/{cmd_root} {target_name} take {slot}"),
                        format!("将该槽位物品安全转移到你的背包"),
                    ));
                if snapshot.online {
                    row = row
                        .append(Text::literal(" "))
                        .append(text_ui::suggest_button(
                            "[清空]",
                            COLOR_ERROR,
                            format!("/{cmd_root} {target_name} clear {slot}"),
                            "点击在聊天框填入清空该槽位指令",
                        ));
                }
                text_ui::reply(host, source, row);
            }
        }
    }
}

fn slot_label(ender: bool, slot: usize) -> &'static str {
    if ender {
        return "[末影箱]";
    }
    match slot {
        0..=8 => "[快捷栏]",
        9..=35 => "[主背包]",
        36 => "[靴子栏]",
        37 => "[护腿栏]",
        38 => "[胸甲栏]",
        39 => "[头盔栏]",
        40 => "[副手栏]",
        _ => "[扩展栏]",
    }
}

pub fn cmd_vanish(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let target = if let Some(t) = arg_player(cmd, "target") {
        t
    } else if let CommandSource::Player { player, .. } = source {
        *player
    } else {
        text_ui::reply(
            host,
            source,
            text_ui::error(brand, "控制台请指定目标玩家。"),
        );
        return;
    };

    let uuid = target.uuid();
    let name = target.name(host).unwrap_or_else(|| format_uuid(uuid));
    let vanished = if state.vanished_players.remove(&uuid) {
        let _ = target.hide(host, None);
        let _ = target.set_sleep_ignored(host, false);
        false
    } else {
        state.vanished_players.insert(uuid);
        let _ = target.hide(host, Some(2));
        let _ = target.set_sleep_ignored(host, true);
        true
    };

    let status = if vanished {
        "已开启隐身（对非管理员完全隐藏实体与列表）"
    } else {
        "已退出隐身"
    };
    let _ = target.tell(host, text_ui::success(brand, status));
    if !matches!(source, CommandSource::Player { player, .. } if player.uuid() == uuid) {
        text_ui::reply(
            host,
            source,
            text_ui::success(brand, format!("玩家 {name}: {status}")),
        );
    }
}

pub fn cmd_freeze(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let Some(target) = arg_player(cmd, "target") else {
        return;
    };
    let uuid = target.uuid();
    let name = target.name(host).unwrap_or_else(|| format_uuid(uuid));

    if state.frozen_players.remove(&uuid) {
        let _ = target.tell(host, text_ui::success(brand, "管理员已解除你的冻结状态。"));
        text_ui::reply(
            host,
            source,
            text_ui::success(brand, format!("已解除对玩家 {name} 的冻结。")),
        );
    } else {
        state.frozen_players.insert(uuid);
        state.pending_teleports.remove(&uuid);
        let _ = target.entity().stop_riding(host);
        let _ = target.entity().set_velocity(host, [0.0, 0.0, 0.0]);
        let _ = target.tell(
            host,
            text_ui::error(brand, "你已被管理员冻结，请留在原地配合检查！"),
        );
        text_ui::reply(
            host,
            source,
            text_ui::success(brand, format!("已冻结玩家 {name}（移动已被拦截）。")),
        );
    }
}

pub fn cmd_mute(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let Some(target_q) = arg_string(cmd, "target") else {
        return;
    };
    let Some((uuid, display_name)) = state.world.resolve_known_player(host, target_q) else {
        text_ui::reply(
            host,
            source,
            text_ui::error(brand, format!("未找到玩家 `{target_q}`。")),
        );
        return;
    };

    let minutes = arg_int(cmd, "minutes").filter(|m| *m > 0).map(|m| m as u64);
    let reason = arg_string(cmd, "reason")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("违反聊天规范")
        .to_owned();
    let by = match source {
        CommandSource::Player { player, .. } => {
            player.name(host).unwrap_or_else(|| "Admin".to_owned())
        }
        _ => "Console".to_owned(),
    };

    let now = unix_now_secs();
    let until_unix_secs = minutes.map(|m| now.saturating_add(m * 60));
    state.world.mutes.insert(
        format_uuid(uuid),
        MuteRecord {
            until_unix_secs,
            reason: reason.clone(),
            muted_by: by,
            created_unix_secs: now,
        },
    );
    let _ = state.world.save(host);

    let dur_text = minutes
        .map(|m| format_duration_secs(m * 60))
        .unwrap_or_else(|| "永久".to_owned());

    if let Some(online) = host.player(uuid) {
        let _ = online.tell(
            host,
            text_ui::error(
                brand,
                format!("你已被禁言（时长: {dur_text}，原因: {reason}）。"),
            ),
        );
    }
    text_ui::reply(
        host,
        source,
        text_ui::success(
            brand,
            format!("已禁言玩家 {display_name}（时长: {dur_text}，原因: {reason}）。"),
        ),
    );
}

pub fn cmd_unmute(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let Some(target_q) = arg_string(cmd, "target") else {
        return;
    };
    let Some((uuid, display_name)) = state.world.resolve_known_player(host, target_q) else {
        text_ui::reply(
            host,
            source,
            text_ui::error(brand, format!("未找到玩家 `{target_q}`。")),
        );
        return;
    };

    if state.world.mutes.remove(&format_uuid(uuid)).is_some() {
        let _ = state.world.save(host);
        if let Some(online) = host.player(uuid) {
            let _ = online.tell(host, text_ui::success(brand, "你的禁言已解除。"));
        }
        text_ui::reply(
            host,
            source,
            text_ui::success(brand, format!("已解除玩家 {display_name} 的禁言。")),
        );
    } else {
        text_ui::reply(
            host,
            source,
            text_ui::info(brand, format!("玩家 {display_name} 当前未被禁言。")),
        );
    }
}

pub fn cmd_mutelist(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let now = unix_now_secs();
    state.world.mutes.retain(|_, m| m.is_active(now));
    if state.world.mutes.is_empty() {
        text_ui::reply(
            host,
            source,
            text_ui::info(brand, "当前没有生效中的禁言记录。"),
        );
        return;
    }

    text_ui::reply(
        host,
        source,
        text_ui::prefix(brand).append(text_ui::bold(
            format!("生效中的禁言列表 ({})", state.world.mutes.len()),
            COLOR_HIGHLIGHT,
        )),
    );
    for (uuid_str, rec) in &state.world.mutes {
        let who = state
            .world
            .seen_players
            .get(uuid_str)
            .map(|s| s.name.as_str())
            .unwrap_or(uuid_str.as_str());
        let rem = rec
            .remaining_secs(now)
            .map(format_duration_secs)
            .unwrap_or_else(|| "永久".to_owned());
        text_ui::reply(
            host,
            source,
            text_ui::colored(
                format!(
                    "  • {who} — 剩余: {rem} | 原因: {} (操作人: {})",
                    rec.reason, rec.muted_by
                ),
                COLOR_INFO,
            ),
        );
    }
}

pub fn cmd_seen(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &RuntimeState,
) {
    let brand = &cfg.general.prefix;
    let Some(target_q) = arg_string(cmd, "target") else {
        return;
    };
    let caller_is_staff = source.permission().level() >= 2;

    if let Some(online) = host.players().player_by_name(target_q) {
        let uuid = online.uuid();
        if !state.vanished_players.contains(&uuid) || caller_is_staff {
            let name = online.name(host).unwrap_or_else(|| target_q.to_owned());
            let ping = online.latency(host).unwrap_or(0);
            let loc_info = if caller_is_staff {
                crate::storage::SavedLocation::from_player(host, online)
                    .map(|l| {
                        format!(
                            " | 位置: {} {}",
                            dimension_label(&l.dimension),
                            l.format_coords()
                        )
                    })
                    .unwrap_or_default()
            } else {
                String::new()
            };
            text_ui::reply(
                host,
                source,
                text_ui::success(
                    brand,
                    format!("玩家 {name} 当前在线（延迟: {ping}ms{loc_info}）。"),
                ),
            );
            return;
        }
    }

    let Some((uuid, name)) = state.world.resolve_known_player(host, target_q) else {
        text_ui::reply(
            host,
            source,
            text_ui::warn(brand, format!("未找到玩家 `{target_q}` 的进服记录。")),
        );
        return;
    };

    let key = format_uuid(uuid);
    if let Some(seen) = state.world.seen_players.get(&key) {
        let elapsed = unix_now_secs().saturating_sub(seen.last_seen_unix_secs);
        let loc_note = if caller_is_staff {
            seen.last_location
                .as_ref()
                .map(|l| {
                    format!(
                        " | 最后坐标: {} {}",
                        dimension_label(&l.dimension),
                        l.format_coords()
                    )
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        text_ui::reply(
            host,
            source,
            text_ui::info(
                brand,
                format!(
                    "玩家 {} 当前离线，最后活跃于 {} 前{loc_note}。",
                    seen.name,
                    format_duration_secs(elapsed)
                ),
            ),
        );
    } else {
        text_ui::reply(
            host,
            source,
            text_ui::info(brand, format!("玩家 {name} 当前离线（暂无详细时间戳）。")),
        );
    }
}

pub fn cmd_tps(
    host: &mut dyn ServerHost,
    source: &CommandSource,
    cmd: &CommandInvocation,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let brand = &cfg.general.prefix;

    if cmd.literals.get(1).map(String::as_str) == Some("sample") {
        if state.mob_sample.is_some() {
            text_ui::reply(
                host,
                source,
                text_ui::warn(brand, "已有生物耗时采样任务正在进行中，请等待结果返回。"),
            );
            return;
        }
        let secs = arg_int(cmd, "seconds")
            .map(|s| (s as u64).clamp(1, 60))
            .unwrap_or(cfg.diagnostics.default_mob_sample_secs);

        if !host.mob_cost_sampling(true) {
            text_ui::reply(
                host,
                source,
                text_ui::error(brand, "当前环境不支持生物耗时采样。"),
            );
            return;
        }
        let _ = host.take_mob_costs();
        let requester = match source {
            CommandSource::Player { player, .. } => Some(player.uuid()),
            _ => None,
        };
        state.mob_sample = Some(MobSampleTask {
            requester,
            end_tick: state.current_tick.saturating_add(secs * 20),
            duration_secs: secs,
        });
        text_ui::reply(
            host,
            source,
            text_ui::info(
                brand,
                format!("已启动生物 Tick 耗时采样（持续 {secs} 秒），采样结束后将自动汇报…"),
            ),
        );
        return;
    }

    let (target_rate, avg_mspt) = host.tick_stats();
    let live_tps = if avg_mspt > 0.000_1 {
        (1000.0 / avg_mspt).min(target_rate as f64)
    } else {
        target_rate as f64
    };

    let mut samples_ms: Vec<f64> = host
        .tick_times()
        .into_iter()
        .filter(|ns| *ns > 0)
        .map(|ns| ns as f64 / 1_000_000.0)
        .collect();
    samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let (min_ms, p50_ms, p95_ms, max_ms) = if samples_ms.is_empty() {
        (avg_mspt, avg_mspt, avg_mspt, avg_mspt)
    } else {
        let len = samples_ms.len();
        (
            samples_ms[0],
            samples_ms[(len * 50 / 100).min(len - 1)],
            samples_ms[(len * 95 / 100).min(len - 1)],
            samples_ms[len - 1],
        )
    };

    let tps_color = if live_tps >= (target_rate as f64) * 0.95 {
        COLOR_SUCCESS
    } else if live_tps >= (target_rate as f64) * 0.75 {
        COLOR_WARN
    } else {
        COLOR_ERROR
    };

    let online_count = host.players().server_players().len();
    let max_players = host.server_max_players().unwrap_or(0);
    let view_dist = host.server_view_distance().unwrap_or(0);
    let sim_dist = host.server_simulation_distance().unwrap_or(0);

    let mut total_entities = 0usize;
    let mut total_chunks = 0usize;
    for level in host.levels().list_levels() {
        total_entities += level.all_entities(host).map_or(0, |e| e.len());
        total_chunks += level.loaded_chunks(host).map_or(0, |c| c.len());
    }

    text_ui::reply(
        host,
        source,
        text_ui::prefix(brand)
            .append(text_ui::bold("服务器性能诊断 ", COLOR_HIGHLIGHT))
            .append(text_ui::bold(
                format!("TPS: {live_tps:.2}/{target_rate:.0}"),
                tps_color,
            ))
            .append(text_ui::colored(
                format!(" | 平均 MSPT: {avg_mspt:.2}ms"),
                COLOR_INFO,
            )),
    );
    text_ui::reply(
        host,
        source,
        text_ui::colored(
            format!(
                "  • 近100t耗时分布: min {min_ms:.2}ms / p50 {p50_ms:.2}ms / p95 {p95_ms:.2}ms / max {max_ms:.2}ms"
            ),
            COLOR_INFO,
        ),
    );
    text_ui::reply(
        host,
        source,
        text_ui::colored(
            format!(
                "  • 在线: {online_count}/{max_players} | 已加载区块: {total_chunks} | 活跃实体: {total_entities} | 视距/模拟: {view_dist}/{sim_dist}"
            ),
            COLOR_MUTED,
        ),
    );
}

/// Finish an active `/tps sample` task in `server_tick` and deliver the ranked mob profiler output.
pub fn finish_mob_sample_if_due(
    host: &mut dyn ServerHost,
    cfg: &ScexConfig,
    state: &mut RuntimeState,
) {
    let due = state
        .mob_sample
        .as_ref()
        .is_some_and(|task| state.current_tick >= task.end_tick);
    if !due {
        return;
    }
    let Some(task) = state.mob_sample.take() else {
        return;
    };

    let costs: Vec<MobTickCost> = host.take_mob_costs();
    let _ = host.mob_cost_sampling(false);

    let brand = &cfg.general.prefix;
    let ticks = (task.duration_secs * 20).max(1) as f64;
    let mut lines: Vec<Text> = Vec::new();
    lines.push(text_ui::prefix(brand).append(text_ui::bold(
        format!("生物 Tick 耗时采样报告 ({}秒)", task.duration_secs),
        COLOR_HIGHLIGHT,
    )));

    if costs.is_empty() {
        lines.push(text_ui::colored(
            "  （采样期间无生物实体 Tick 记录）",
            COLOR_MUTED,
        ));
    } else {
        for (idx, entry) in costs.iter().take(8).enumerate() {
            let total_ms = entry.nanos as f64 / 1_000_000.0;
            let per_tick_ms = total_ms / ticks;
            lines.push(text_ui::colored(
                format!(
                    "  {}. {} ({}) — {:.3} ms/t (总计 {:.1}ms, {} 次实体tick)",
                    idx + 1,
                    entry.kind,
                    dimension_label(&entry.dimension),
                    per_tick_ms,
                    total_ms,
                    entry.mob_ticks
                ),
                COLOR_INFO,
            ));
        }
    }

    if let Some(uuid) = task.requester {
        if let Some(player) = host.player(uuid) {
            for line in lines {
                let _ = player.tell(host, line);
            }
        }
    } else {
        for line in lines {
            let _ = host.messages().broadcast(line);
        }
    }
}
