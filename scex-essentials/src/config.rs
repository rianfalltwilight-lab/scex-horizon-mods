//! TOML configuration (`config/scex_essentials.toml`) and role/tier resolution.

use crate::text_ui::format_uuid;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CONFIG_FILE_NAME: &str = "scex_essentials.toml";

pub const DEFAULT_CONFIG_TOML: &str = r#"# SCEX Essentials 服务端配置文件
# 支持热重载：修改保存后自动生效，或执行 `/scex reload`

[general]
# 聊天消息前缀品牌名
prefix = "SCEX"
# 新玩家首次进服或玩家重连时，是否强制使用 `/setspawn` 设定的出生点（默认仅在无床/重生锚或执行 `/spawn` 时使用）
force_spawn_on_join = false
# 玩家进服欢迎语（留空则不发送）
welcome_message = "欢迎来到服务器！输入 /scex help 查看实用指令。"
# 登录时自动恢复玩家通过 /nick 设置的昵称
restore_nickname_on_join = true

[teleport]
# /tpa 与 /tpahere 请求超时秒数
tpa_expire_secs = 60
# 传送读条期间移动是否打断传送
cancel_warmup_on_move = true
# 传送读条期间受到伤害是否打断传送
cancel_warmup_on_damage = true
# 传送前是否自动记录 /back 返回点
record_back_on_teleport = true
# 玩家死亡时是否自动记录死亡点到 /back
record_back_on_death = true
# /rtp 随机传送最小与最大半径（以世界边界中心或出生点为基准）
rtp_min_radius = 256
rtp_max_radius = 4096
# /rtp 最大安全落点搜索次数（仅在已加载区块或实体随机落点范围内安全搜索，避免卡服）
rtp_max_attempts = 24
# 允许执行 /rtp 的维度列表
rtp_allowed_dimensions = ["minecraft:overworld"]

[afk]
# 是否启用挂机检测与 /afk
enabled = true
# 无操作自动进入挂机状态的秒数（0 表示关闭自动挂机）
auto_afk_secs = 300
# 进入/退出挂机时是否全服广播
broadcast_afk = true
# 挂机玩家是否不计入跳过夜晚睡眠人数统计
ignore_sleeping = true

[diagnostics]
# /near 默认搜索半径与最大允许半径（格）
default_near_radius = 128.0
max_near_radius = 512.0
# /tps sample 默认生物耗时采样时长（秒）
default_mob_sample_secs = 5

# 权限组配置：按玩家显式绑定（player_roles）或 OP 等级（min_op_level）匹配最高优先级组
# 不写 min_op_level 的组不会按 OP 等级自动匹配，只能通过 player_roles 或 /scex setrole 显式绑定
[roles.default]
priority = 10
min_op_level = 0
max_homes = 3
warmup_secs = 3
home_cooldown_secs = 5
warp_cooldown_secs = 5
spawn_cooldown_secs = 5
tpa_cooldown_secs = 5
back_cooldown_secs = 10
rtp_cooldown_secs = 60
heal_cooldown_secs = 60
feed_cooldown_secs = 30
repair_cooldown_secs = 120
allow_back = true
allow_rtp = true
allow_top = false
allow_fly = false
allow_god = false
allow_heal = false
allow_feed = false
allow_repair = false
allow_repair_all = false
allow_hat = true
allow_trash = true
allow_ec = true
allow_stations = true
allow_near = true
allow_ext = false
allow_nick = true
bypass_cooldowns = false

[roles.vip]
priority = 30
min_op_level = 1
max_homes = 8
warmup_secs = 1
home_cooldown_secs = 2
warp_cooldown_secs = 2
spawn_cooldown_secs = 2
tpa_cooldown_secs = 2
back_cooldown_secs = 5
rtp_cooldown_secs = 30
heal_cooldown_secs = 30
feed_cooldown_secs = 15
repair_cooldown_secs = 60
allow_back = true
allow_rtp = true
allow_top = true
allow_fly = false
allow_god = false
allow_heal = false
allow_feed = true
allow_repair = true
allow_repair_all = false
allow_hat = true
allow_trash = true
allow_ec = true
allow_stations = true
allow_near = true
allow_ext = true
allow_nick = true
bypass_cooldowns = false

[roles.mod]
priority = 60
min_op_level = 2
max_homes = 20
warmup_secs = 0
home_cooldown_secs = 0
warp_cooldown_secs = 0
spawn_cooldown_secs = 0
tpa_cooldown_secs = 0
back_cooldown_secs = 0
rtp_cooldown_secs = 5
heal_cooldown_secs = 0
feed_cooldown_secs = 0
repair_cooldown_secs = 0
allow_back = true
allow_rtp = true
allow_top = true
allow_fly = true
allow_god = true
allow_heal = true
allow_feed = true
allow_repair = true
allow_repair_all = true
allow_hat = true
allow_trash = true
allow_ec = true
allow_stations = true
allow_near = true
allow_ext = true
allow_nick = true
bypass_cooldowns = true

[roles.admin]
priority = 100
min_op_level = 4
max_homes = 100
warmup_secs = 0
home_cooldown_secs = 0
warp_cooldown_secs = 0
spawn_cooldown_secs = 0
tpa_cooldown_secs = 0
back_cooldown_secs = 0
rtp_cooldown_secs = 0
heal_cooldown_secs = 0
feed_cooldown_secs = 0
repair_cooldown_secs = 0
allow_back = true
allow_rtp = true
allow_top = true
allow_fly = true
allow_god = true
allow_heal = true
allow_feed = true
allow_repair = true
allow_repair_all = true
allow_hat = true
allow_trash = true
allow_ec = true
allow_stations = true
allow_near = true
allow_ext = true
allow_nick = true
bypass_cooldowns = true

# 显式指定玩家身份组（键可为带连字符 UUID 或小写玩家名，值为 roles 下的组名）
# UUID 优先于玩家名；离线模式服务器上任何人都能用同名登录，请尽量写 UUID
[player_roles]
"#;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScexConfig {
    pub general: GeneralConfig,
    pub teleport: TeleportConfig,
    pub afk: AfkConfig,
    pub diagnostics: DiagnosticsConfig,
    pub roles: BTreeMap<String, RoleSpec>,
    pub player_roles: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub prefix: String,
    pub force_spawn_on_join: bool,
    pub welcome_message: String,
    pub restore_nickname_on_join: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TeleportConfig {
    pub tpa_expire_secs: u64,
    pub cancel_warmup_on_move: bool,
    pub cancel_warmup_on_damage: bool,
    pub record_back_on_teleport: bool,
    pub record_back_on_death: bool,
    pub rtp_min_radius: i32,
    pub rtp_max_radius: i32,
    pub rtp_max_attempts: u32,
    pub rtp_allowed_dimensions: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AfkConfig {
    pub enabled: bool,
    pub auto_afk_secs: u64,
    pub broadcast_afk: bool,
    pub ignore_sleeping: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DiagnosticsConfig {
    pub default_near_radius: f64,
    pub max_near_radius: f64,
    pub default_mob_sample_secs: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleSpec {
    pub priority: i32,
    /// Left out, the role is never matched by OP level, only bound explicitly.
    #[serde(default)]
    pub min_op_level: Option<u8>,
    pub max_homes: usize,
    pub warmup_secs: u64,
    pub home_cooldown_secs: u64,
    pub warp_cooldown_secs: u64,
    pub spawn_cooldown_secs: u64,
    pub tpa_cooldown_secs: u64,
    pub back_cooldown_secs: u64,
    pub rtp_cooldown_secs: u64,
    pub heal_cooldown_secs: u64,
    pub feed_cooldown_secs: u64,
    pub repair_cooldown_secs: u64,
    pub allow_back: bool,
    pub allow_rtp: bool,
    pub allow_top: bool,
    pub allow_fly: bool,
    pub allow_god: bool,
    pub allow_heal: bool,
    pub allow_feed: bool,
    pub allow_repair: bool,
    pub allow_repair_all: bool,
    pub allow_hat: bool,
    pub allow_trash: bool,
    pub allow_ec: bool,
    pub allow_stations: bool,
    pub allow_near: bool,
    pub allow_ext: bool,
    pub allow_nick: bool,
    pub bypass_cooldowns: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            prefix: "SCEX".to_owned(),
            force_spawn_on_join: false,
            welcome_message: "欢迎来到服务器！输入 /scex help 查看实用指令。".to_owned(),
            restore_nickname_on_join: true,
        }
    }
}

impl Default for TeleportConfig {
    fn default() -> Self {
        Self {
            tpa_expire_secs: 60,
            cancel_warmup_on_move: true,
            cancel_warmup_on_damage: true,
            record_back_on_teleport: true,
            record_back_on_death: true,
            rtp_min_radius: 256,
            rtp_max_radius: 4096,
            rtp_max_attempts: 24,
            rtp_allowed_dimensions: vec!["minecraft:overworld".to_owned()],
        }
    }
}

impl Default for AfkConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_afk_secs: 300,
            broadcast_afk: true,
            ignore_sleeping: true,
        }
    }
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            default_near_radius: 128.0,
            max_near_radius: 512.0,
            default_mob_sample_secs: 5,
        }
    }
}

impl Default for RoleSpec {
    fn default() -> Self {
        Self {
            priority: 10,
            min_op_level: Some(0),
            max_homes: 3,
            warmup_secs: 3,
            home_cooldown_secs: 5,
            warp_cooldown_secs: 5,
            spawn_cooldown_secs: 5,
            tpa_cooldown_secs: 5,
            back_cooldown_secs: 10,
            rtp_cooldown_secs: 60,
            heal_cooldown_secs: 60,
            feed_cooldown_secs: 30,
            repair_cooldown_secs: 120,
            allow_back: true,
            allow_rtp: true,
            allow_top: false,
            allow_fly: false,
            allow_god: false,
            allow_heal: false,
            allow_feed: false,
            allow_repair: false,
            allow_repair_all: false,
            allow_hat: true,
            allow_trash: true,
            allow_ec: true,
            allow_stations: true,
            allow_near: true,
            allow_ext: false,
            allow_nick: true,
            bypass_cooldowns: false,
        }
    }
}

impl Default for ScexConfig {
    fn default() -> Self {
        let default_role = RoleSpec::default();
        let vip_role = RoleSpec {
            priority: 30,
            min_op_level: Some(1),
            max_homes: 8,
            warmup_secs: 1,
            home_cooldown_secs: 2,
            warp_cooldown_secs: 2,
            spawn_cooldown_secs: 2,
            tpa_cooldown_secs: 2,
            back_cooldown_secs: 5,
            rtp_cooldown_secs: 30,
            heal_cooldown_secs: 30,
            feed_cooldown_secs: 15,
            repair_cooldown_secs: 60,
            allow_top: true,
            allow_feed: true,
            allow_repair: true,
            allow_ext: true,
            ..default_role.clone()
        };
        let mod_role = RoleSpec {
            priority: 60,
            min_op_level: Some(2),
            max_homes: 20,
            warmup_secs: 0,
            home_cooldown_secs: 0,
            warp_cooldown_secs: 0,
            spawn_cooldown_secs: 0,
            tpa_cooldown_secs: 0,
            back_cooldown_secs: 0,
            rtp_cooldown_secs: 5,
            heal_cooldown_secs: 0,
            feed_cooldown_secs: 0,
            repair_cooldown_secs: 0,
            allow_top: true,
            allow_fly: true,
            allow_god: true,
            allow_heal: true,
            allow_feed: true,
            allow_repair: true,
            allow_repair_all: true,
            allow_ext: true,
            bypass_cooldowns: true,
            ..default_role.clone()
        };
        let admin_role = RoleSpec {
            priority: 100,
            min_op_level: Some(4),
            max_homes: 100,
            rtp_cooldown_secs: 0,
            ..mod_role.clone()
        };

        let mut roles = BTreeMap::new();
        roles.insert("default".to_owned(), default_role);
        roles.insert("vip".to_owned(), vip_role);
        roles.insert("mod".to_owned(), mod_role);
        roles.insert("admin".to_owned(), admin_role);

        Self {
            general: GeneralConfig::default(),
            teleport: TeleportConfig::default(),
            afk: AfkConfig::default(),
            diagnostics: DiagnosticsConfig::default(),
            roles,
            player_roles: BTreeMap::new(),
        }
    }
}

impl ScexConfig {
    /// Parse a TOML config string, normalizing bounds to safe values.
    pub fn parse_toml(text: &str) -> Result<Self, String> {
        let mut cfg: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        cfg.normalize();
        Ok(cfg)
    }

    pub fn normalize(&mut self) {
        if self.general.prefix.trim().is_empty() {
            self.general.prefix = "SCEX".to_owned();
        }
        if self.teleport.rtp_min_radius < 0 {
            self.teleport.rtp_min_radius = 0;
        }
        if self.teleport.rtp_max_radius <= self.teleport.rtp_min_radius {
            self.teleport.rtp_max_radius = self.teleport.rtp_min_radius + 256;
        }
        self.teleport.rtp_max_attempts = self.teleport.rtp_max_attempts.clamp(1, 64);
        self.diagnostics.max_near_radius = self.diagnostics.max_near_radius.clamp(16.0, 2048.0);
        self.diagnostics.default_near_radius = self
            .diagnostics
            .default_near_radius
            .clamp(8.0, self.diagnostics.max_near_radius);
        self.diagnostics.default_mob_sample_secs =
            self.diagnostics.default_mob_sample_secs.clamp(1, 60);
        if self.roles.is_empty() {
            self.roles.insert("default".to_owned(), RoleSpec::default());
        }
    }

    /// Resolve a player's effective `(role_name, RoleSpec)`, checking explicit overrides first
    /// (config `player_roles` and world persistent overrides), then matching `min_op_level` with highest `priority`.
    pub fn resolve_role<'a>(
        &'a self,
        uuid: u128,
        username: &str,
        op_level: u8,
        world_role_overrides: &BTreeMap<String, String>,
    ) -> (String, RoleSpec) {
        let uuid_hyphen = format_uuid(uuid);
        let uuid_bare = format!("{uuid:032x}");
        let lower_name = username.to_ascii_lowercase();

        // UUID bindings first, from either map; a name binding only from the config file, where
        // the server owner wrote it. `/scex setrole` stores UUIDs only, so a name never carries a
        // role over to whoever holds that name later.
        let bindings = [
            (world_role_overrides, &uuid_hyphen),
            (world_role_overrides, &uuid_bare),
            (&self.player_roles, &uuid_hyphen),
            (&self.player_roles, &uuid_bare),
            (&self.player_roles, &lower_name),
        ];
        for (map, key) in bindings {
            if let Some(role_name) = map.get(key)
                && let Some(spec) = self.roles.get(role_name)
            {
                return (role_name.clone(), spec.clone());
            }
        }

        let mut best: Option<(&String, &RoleSpec)> = None;
        for (name, spec) in &self.roles {
            if let Some(req_op) = spec.min_op_level
                && op_level >= req_op
                && best.is_none_or(|(_, prev)| spec.priority > prev.priority)
            {
                best = Some((name, spec));
            }
        }

        if let Some((name, spec)) = best {
            (name.clone(), spec.clone())
        } else if let Some(spec) = self.roles.get("default") {
            ("default".to_owned(), spec.clone())
        } else {
            ("default".to_owned(), RoleSpec::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_toml_parses_and_resolves_roles() {
        let cfg = ScexConfig::parse_toml(DEFAULT_CONFIG_TOML).expect("valid default toml");
        let empty = BTreeMap::new();

        let (r0, s0) = cfg.resolve_role(1, "Steve", 0, &empty);
        assert_eq!(r0, "default");
        assert_eq!(s0.max_homes, 3);
        assert_eq!(s0.warmup_secs, 3);

        let (r2, s2) = cfg.resolve_role(2, "Alex", 2, &empty);
        assert_eq!(r2, "mod");
        assert!(s2.allow_fly);
        assert!(s2.bypass_cooldowns);

        let (r4, s4) = cfg.resolve_role(3, "Owner", 4, &empty);
        assert_eq!(r4, "admin");
        assert_eq!(s4.max_homes, 100);

        let mut overrides = BTreeMap::new();
        overrides.insert(format_uuid(1), "vip".to_owned());
        let (rv, sv) = cfg.resolve_role(1, "Steve", 0, &overrides);
        assert_eq!(rv, "vip");
        assert_eq!(sv.max_homes, 8);
    }

    #[test]
    fn world_binding_by_name_does_not_pass_to_a_new_holder() {
        let cfg = ScexConfig::parse_toml(DEFAULT_CONFIG_TOML).expect("valid default toml");
        let mut overrides = BTreeMap::new();
        overrides.insert("steve".to_owned(), "admin".to_owned());
        let (role, _) = cfg.resolve_role(7, "Steve", 0, &overrides);
        assert_eq!(role, "default");
    }

    #[test]
    fn role_without_min_op_level_is_only_bound_explicitly() {
        let text = format!("{DEFAULT_CONFIG_TOML}\n[roles.builder]\nallow_fly = true\n");
        let cfg = ScexConfig::parse_toml(&text).expect("valid toml");
        let empty = BTreeMap::new();
        let (role, spec) = cfg.resolve_role(1, "Steve", 0, &empty);
        assert_eq!(role, "default");
        assert!(!spec.allow_fly);

        let mut overrides = BTreeMap::new();
        overrides.insert(format_uuid(1), "builder".to_owned());
        let (role, spec) = cfg.resolve_role(1, "Steve", 0, &overrides);
        assert_eq!(role, "builder");
        assert!(spec.allow_fly);
    }
}
