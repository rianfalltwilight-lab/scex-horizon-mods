//! Persistent world storage (`horizon-mod-data/scex_essentials/world_state.json`) and live session state.

use crate::text_ui::{format_uuid, parse_uuid, unix_now_secs};
use mod_api::{
    ConfigFileError, ConfigPath, Host, LevelDimension, PlayerRef, ServerHost, WorldEpoch,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const WORLD_STATE_FILE: &str = "world_state.json";

/// Saved 3D coordinates, orientation, and dimension id (`minecraft:overworld`, etc.).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedLocation {
    pub dimension: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl SavedLocation {
    pub fn new(dimension: impl Into<String>, pos: [f64; 3], rotation: [f32; 2]) -> Self {
        Self {
            dimension: dimension.into(),
            x: pos[0],
            y: pos[1],
            z: pos[2],
            yaw: rotation[0],
            pitch: rotation[1],
        }
    }

    /// Capture an online player's current location and rotation.
    pub fn from_player(host: &dyn Host, player: PlayerRef) -> Option<Self> {
        let dimension = player.dimension(host)?.to_string();
        let entity = player.entity();
        let pos = entity.position(host)?;
        let rot = entity.rotation(host).unwrap_or([0.0, 0.0]);
        Some(Self::new(dimension, pos, rot))
    }

    /// Teleport `player` to this location (across dimensions when needed) and clear fall damage.
    pub fn teleport_player(&self, host: &mut dyn ServerHost, player: PlayerRef) -> bool {
        let entity = player.entity();
        let _ = entity.stop_riding(host);
        let _ = entity.reset_fall_distance(host);
        let current_dim = player.dimension(host).map(|d| d.to_string());
        let moved = if current_dim.as_deref() == Some(self.dimension.as_str()) {
            entity.teleport_to(host, [self.x, self.y, self.z], Some([self.yaw, self.pitch]))
        } else {
            entity.teleport_to_level(
                host,
                &self.dimension,
                [self.x, self.y, self.z],
                Some([self.yaw, self.pitch]),
            )
        };
        if moved {
            let _ = entity.reset_fall_distance(host);
        }
        moved
    }

    /// Convert to `LevelDimension` for `PlayerSpawnLocationEvent`.
    pub fn to_level_dimension(&self) -> Option<LevelDimension> {
        match self.dimension.as_str() {
            "minecraft:overworld" => Some(LevelDimension::Overworld),
            "minecraft:the_nether" => Some(LevelDimension::Nether),
            "minecraft:the_end" => Some(LevelDimension::End),
            other => mod_api::LevelKey::try_from(other.to_owned())
                .ok()
                .map(LevelDimension::Custom),
        }
    }

    pub fn format_coords(&self) -> String {
        format!("({:.1}, {:.1}, {:.1})", self.x, self.y, self.z)
    }
}

/// Active or timed mute record stored per player UUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MuteRecord {
    pub until_unix_secs: Option<u64>,
    pub reason: String,
    pub muted_by: String,
    pub created_unix_secs: u64,
}

impl MuteRecord {
    /// Whether this mute is still active at `now_unix_secs`.
    pub fn is_active(&self, now_unix_secs: u64) -> bool {
        match self.until_unix_secs {
            Some(until) => now_unix_secs < until,
            None => true,
        }
    }

    /// Remaining seconds, or `None` for permanent mute.
    pub fn remaining_secs(&self, now_unix_secs: u64) -> Option<u64> {
        self.until_unix_secs
            .map(|until| until.saturating_sub(now_unix_secs))
    }
}

/// Player profile & last-seen snapshot for `/seen` and offline `/invsee` & `/endersee` lookups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeenRecord {
    pub uuid: String,
    pub name: String,
    pub last_seen_unix_secs: u64,
    pub last_location: Option<SavedLocation>,
}

/// Persistent world data stored in `<world>/horizon-mod-data/scex_essentials/world_state.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldData {
    pub spawn: Option<SavedLocation>,
    pub warps: BTreeMap<String, SavedLocation>,
    pub homes: BTreeMap<String, BTreeMap<String, SavedLocation>>,
    pub back_locations: BTreeMap<String, SavedLocation>,
    pub nicknames: BTreeMap<String, String>,
    pub mutes: BTreeMap<String, MuteRecord>,
    pub role_overrides: BTreeMap<String, String>,
    pub seen_players: BTreeMap<String, SeenRecord>,
    /// Set when `world_state.json` exists but could not be read or parsed: saving is refused so
    /// the in-memory empty state never overwrites the real file. `/scex reload` clears it once
    /// the file reads again.
    #[serde(skip)]
    pub load_error: Option<String>,
}

impl WorldData {
    pub fn load(host: &dyn ServerHost) -> Self {
        let Ok(path) = ConfigPath::new(WORLD_STATE_FILE) else {
            return Self::default();
        };
        let failure = match host.world_data_files().read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(data) => return data,
                Err(e) => {
                    // Keep a copy of what was there before anything can touch it.
                    let backup = format!("{WORLD_STATE_FILE}.corrupt-{}", unix_now_secs());
                    if let Ok(backup_path) = ConfigPath::new(&backup) {
                        let _ = host.world_data_files().write(&backup_path, &bytes);
                    }
                    format!("{WORLD_STATE_FILE} 解析失败（{e}），已备份为 {backup}")
                }
            },
            Err(ConfigFileError::NotFound | ConfigFileError::NoWorld) => return Self::default(),
            Err(e) => format!("{WORLD_STATE_FILE} 读取失败（{e}）"),
        };
        let _ = host.messages().console_log(
            crate::MOD_ID,
            mod_api::ConsoleLevel::Error,
            &format!("{failure}；在修好文件并执行 /scex reload 之前不会写入世界数据。"),
        );
        Self {
            load_error: Some(failure),
            ..Self::default()
        }
    }

    pub fn save(&self, host: &dyn ServerHost) -> Result<(), String> {
        if let Some(err) = &self.load_error {
            return Err(err.clone());
        }
        let path = ConfigPath::new(WORLD_STATE_FILE).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        host.world_data_files()
            .write(&path, &bytes)
            .map_err(|e| e.to_string())
    }

    /// Record or update a player's known UUID/name and optional location.
    pub fn touch_player(&mut self, uuid: u128, name: &str, location: Option<SavedLocation>) {
        let key = format_uuid(uuid);
        let entry = self
            .seen_players
            .entry(key.clone())
            .or_insert_with(|| SeenRecord {
                uuid: key,
                name: name.to_owned(),
                last_seen_unix_secs: unix_now_secs(),
                last_location: None,
            });
        entry.name = name.to_owned();
        entry.last_seen_unix_secs = unix_now_secs();
        if location.is_some() {
            entry.last_location = location;
        }
    }

    /// Resolve a player UUID + display name from online players, server usercache, or SCEX `seen_players`.
    pub fn resolve_known_player(
        &self,
        host: &dyn ServerHost,
        query: &str,
    ) -> Option<(u128, String)> {
        if let Some(uuid) = parse_uuid(query) {
            if let Some(profile) = host.profile_by_uuid(uuid) {
                return Some((uuid, profile.name));
            }
            let key = format_uuid(uuid);
            if let Some(seen) = self.seen_players.get(&key) {
                return Some((uuid, seen.name.clone()));
            }
            return Some((uuid, key));
        }

        if let Some(online) = host.players().player_by_name(query) {
            let uuid = online.uuid();
            let name = online.name(host).unwrap_or_else(|| query.to_owned());
            return Some((uuid, name));
        }

        if let Some(profile) = host.profile_by_name(query) {
            return Some((profile.uuid, profile.name));
        }

        self.seen_players
            .values()
            .find(|rec| rec.name.eq_ignore_ascii_case(query))
            .and_then(|rec| parse_uuid(&rec.uuid).map(|id| (id, rec.name.clone())))
    }
}

/// Cooldown buckets per command category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CooldownKind {
    Home,
    Warp,
    Spawn,
    Tpa,
    Back,
    Rtp,
    Heal,
    Feed,
    Repair,
}

/// Direction of a `/tpa` or `/tpahere` request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpaKind {
    /// Sender wants to teleport to target (`/tpa`).
    ToTarget,
    /// Sender wants target to teleport to sender (`/tpahere`).
    TargetHere,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TpaRequest {
    pub sender_uuid: u128,
    pub sender_name: String,
    pub target_uuid: u128,
    pub target_name: String,
    pub kind: TpaKind,
    pub expires_tick: u64,
}

/// Destination of a scheduled warmup teleport.
#[derive(Clone, Debug)]
pub enum TeleportGoal {
    Fixed(SavedLocation),
    FollowPlayer {
        target_uuid: u128,
        target_name: String,
    },
}

#[derive(Clone, Debug)]
pub struct PendingTeleport {
    pub goal: TeleportGoal,
    pub label: String,
    pub origin_pos: [f64; 3],
    pub execute_tick: u64,
    pub cooldown: Option<(CooldownKind, u64)>,
    pub record_back: bool,
    pub last_shown_secs: u64,
}

#[derive(Clone, Debug)]
pub struct AfkState {
    pub last_active_tick: u64,
    pub is_afk: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct MobSampleTask {
    pub requester: Option<u128>,
    pub end_tick: u64,
    pub duration_secs: u64,
}

/// Live server runtime state, scoped to the currently open `WorldEpoch`.
#[derive(Default)]
pub struct RuntimeState {
    pub epoch: Option<WorldEpoch>,
    pub world_loaded: bool,
    pub current_tick: u64,
    pub world: WorldData,
    pub tpa_requests: Vec<TpaRequest>,
    pub pending_teleports: BTreeMap<u128, PendingTeleport>,
    pub cooldowns: BTreeMap<(u128, CooldownKind), u64>,
    pub god_players: BTreeSet<u128>,
    pub entity_id_to_uuid: BTreeMap<i32, u128>,
    pub vanished_players: BTreeSet<u128>,
    pub frozen_players: BTreeSet<u128>,
    pub afk: BTreeMap<u128, AfkState>,
    pub mob_sample: Option<MobSampleTask>,
    /// `/trash` prompts awaiting confirmation: the slot and the exact stack shown, until a tick.
    pub pending_trash: BTreeMap<u128, PendingTrash>,
}

#[derive(Clone, Debug)]
pub struct PendingTrash {
    pub slot: u32,
    pub stack: mod_api::ItemStack,
    pub expires_tick: u64,
}

impl RuntimeState {
    /// Ensure persistent data for `epoch` is loaded; resets session state if a new world opened.
    pub fn ensure_world(&mut self, host: &dyn ServerHost, epoch: Option<WorldEpoch>) {
        let changed = match (self.epoch, epoch) {
            (Some(old), Some(now)) => old != now,
            (None, Some(_)) => true,
            _ => false,
        };
        if changed || !self.world_loaded {
            self.epoch = epoch;
            self.world = WorldData::load(host);
            self.world_loaded = true;
            self.current_tick = 0;
            self.tpa_requests.clear();
            self.pending_teleports.clear();
            self.cooldowns.clear();
            self.god_players.clear();
            self.entity_id_to_uuid.clear();
            self.vanished_players.clear();
            self.frozen_players.clear();
            self.afk.clear();
            self.mob_sample = None;
            self.pending_trash.clear();
        }
    }

    /// Check if a player's cooldown is still active; returns remaining seconds (`>= 1`) when on cooldown.
    pub fn check_cooldown(&self, uuid: u128, kind: CooldownKind) -> Option<u64> {
        let ready_tick = *self.cooldowns.get(&(uuid, kind))?;
        if self.current_tick < ready_tick {
            let rem_ticks = ready_tick - self.current_tick;
            Some(rem_ticks.div_ceil(20))
        } else {
            None
        }
    }

    pub fn set_cooldown(&mut self, uuid: u128, kind: CooldownKind, secs: u64) {
        if secs > 0 {
            self.cooldowns
                .insert((uuid, kind), self.current_tick.saturating_add(secs * 20));
        }
    }

    pub fn purge_expired_tpa(&mut self) {
        let now = self.current_tick;
        self.tpa_requests.retain(|req| req.expires_tick > now);
    }

    pub fn record_activity(&mut self, uuid: u128) -> Option<AfkState> {
        let tick = self.current_tick;
        let state = self.afk.entry(uuid).or_insert(AfkState {
            last_active_tick: tick,
            is_afk: false,
            reason: None,
        });
        state.last_active_tick = tick;
        if state.is_afk {
            let old = state.clone();
            state.is_afk = false;
            state.reason = None;
            Some(old)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_and_tpa_expiry_behave_accurately() {
        let mut rt = RuntimeState::default();
        rt.current_tick = 100;
        rt.set_cooldown(42, CooldownKind::Home, 5);
        assert_eq!(rt.check_cooldown(42, CooldownKind::Home), Some(5));
        rt.current_tick = 181;
        assert_eq!(rt.check_cooldown(42, CooldownKind::Home), Some(1));
        rt.current_tick = 200;
        assert_eq!(rt.check_cooldown(42, CooldownKind::Home), None);

        rt.tpa_requests.push(TpaRequest {
            sender_uuid: 1,
            sender_name: "A".into(),
            target_uuid: 2,
            target_name: "B".into(),
            kind: TpaKind::ToTarget,
            expires_tick: 250,
        });
        rt.purge_expired_tpa();
        assert_eq!(rt.tpa_requests.len(), 1);
        rt.current_tick = 250;
        rt.purge_expired_tpa();
        assert!(rt.tpa_requests.is_empty());
    }

    #[test]
    fn mute_expiry_and_world_data_json_roundtrip() {
        let mute = MuteRecord {
            until_unix_secs: Some(1_000),
            reason: "刷屏".into(),
            muted_by: "Admin".into(),
            created_unix_secs: 900,
        };
        assert!(mute.is_active(950));
        assert_eq!(mute.remaining_secs(950), Some(50));
        assert!(!mute.is_active(1_000));

        let mut data = WorldData::default();
        data.spawn = Some(SavedLocation::new(
            "minecraft:overworld",
            [0.5, 64.0, 0.5],
            [0.0, 0.0],
        ));
        let json = serde_json::to_string(&data).expect("serialize world data");
        let restored: WorldData = serde_json::from_str(&json).expect("deserialize world data");
        assert_eq!(restored.spawn, data.spawn);
    }
}
