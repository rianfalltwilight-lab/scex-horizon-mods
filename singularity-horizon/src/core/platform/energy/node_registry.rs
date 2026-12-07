//! 方块 → 它在电网里是什么。
//! Java: core/api/energy/EnergyNodeRegistry.java（`register`、`freeze`、`admits`、`conductorLoss`）
//!
//! 只搬了引擎的拓扑要的部分：一个方块是不是归引擎管、是导线的话每格损耗多少。Java 的
//! `EnergyNodeProfile` 里别的字段（角色、包大小、保险丝上限、是不是特殊导线……）在这个移植里由端点
//! 在对账时报给引擎（`PortSpec`），或者属于还没搬的功能；准入策略（`registerAdmissionPolicy`）没搬。
//!
//! 登记表在第一个服务器启动时冻结（Java: `IndependentSiEnergy.attach` 调 `freeze()`）。阶段 3 的
//! 方块注册时往里登记；**现在还没有任何方块登记**，所以游戏里引擎是空转的。

use mod_api::BlockKey;

use crate::core::api::energy::cable_insulation;
use crate::core::api::energy::storage::cable_tier::CableTier;
use crate::core::runtime::energy::engine::hash::FastMap;
use crate::core::runtime::energy::independent_si_energy::consts::ENDPOINT_LOSS;
use crate::core::runtime::energy::independent_si_energy::{ConductorLimits, Insulation};

use super::independent::CableKind;
use super::independent::consts::SPECIAL_CABLE_LOSS_MILLI;

/// 一种方块在电网里的角色。Java: `EnergyNodeProfile` 里拓扑用到的部分
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeProfile {
    /// 导线每格的损耗（毫 EU，>= 0）；不是导线是 [`ENDPOINT_LOSS`]。
    /// Java: `EnergyNodeProfile.conductorLossMilliEu()`
    pub conductor_loss: i64,
    /// 既是导线又是端点。Java: `tile instanceof IEnergyConductiveEndpoint`
    pub conductive_endpoint: bool,
    /// 是不是独立变压器 / 特殊导线。Java: `IndependentSubstitutions.transformerFor` / `cableFor`
    pub role: NodeRole,
    /// 普通线缆的等级的额定电压（EU / 包）；不是普通线缆是 0。保护线用它算“线路电压”。
    /// Java: `ICableBlock.getCableTier().getPowerRating()`
    pub cable_rating: i64,
    /// 导线的过压上限（熔断、绝缘击穿、电击）；不是导线、或者没有任何上限是
    /// [`ConductorLimits::NONE`]。Java: `tierFuseLimit(type)` / `EnergyNodeProfile.fuseLimit()` 和
    /// 线缆方块实体的 `IEnergyConductor` 读数（它们只由方块种类决定）
    pub limits: ConductorLimits,
    /// 受电端爆炸时，这种方块不看爆炸抗性、直接算在波及范围里。
    /// Java: `EnergyNodeProfile.measuredBlast()`（BuiltinEnergyProfiles.MEASURED_BLAST_CABLES）
    pub measured_blast: bool,
    /// 普通线缆包着几层绝缘；别的方块是 0。Java: `mio_icif_block_wire.getInsulationLayers()`
    pub insulation_layers: u8,
}

/// 一种方块用哪种独立方块实体。Java: `IndependentSubstitutions` 的两张表
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRole {
    /// 普通的导线或端点。
    Plain,
    /// 独立变压器，低压侧的包是 `low_packet` EU。
    Transformer { low_packet: i64 },
    /// 特殊导线。
    Cable(CableKind),
}

impl NodeProfile {
    /// 端点（机器、发电机、储能）。
    pub const ENDPOINT: Self = Self {
        conductor_loss: ENDPOINT_LOSS,
        conductive_endpoint: false,
        role: NodeRole::Plain,
        cable_rating: 0,
        limits: ConductorLimits::NONE,
        measured_blast: false,
        insulation_layers: 0,
    };

    /// 每格损耗 `loss_milli` 毫 EU 的导线。
    pub const fn conductor(loss_milli: i64) -> Self {
        Self {
            conductor_loss: loss_milli,
            ..Self::ENDPOINT
        }
    }

    /// 这是一根普通线缆，它的等级的额定电压是 `power_rating`。
    pub const fn rated(self, power_rating: i64) -> Self {
        Self {
            cable_rating: power_rating,
            ..self
        }
    }

    /// 一根普通线缆（Java 的 `mio_icif_block_wire` + `mio_icif_wire`）：等级 `tier`、包了 `layers` 层
    /// 绝缘、每格损耗 `loss_milli` 毫 EU。层数超过这个等级允许的层数时给 `None`。
    ///
    /// 上限的来源（都只由等级和层数决定）：
    /// - 导体击穿：`tierFuseLimit(type)` = `ICableBlock.getCableTier().getConductorBreakdownEnergy()`
    /// - 绝缘击穿：`AbstractWireBlockEntity` 构造函数的 `cableTier.insulationBreakdownEnergy`
    /// - 绝缘吸收：`mio_icif_wire` 构造函数的 `CableInsulation.absorption(cableTier, layers)`
    /// - 通电会不会显示：`AbstractWireBlockEntity.showsPower()`
    ///   `electricDamage > 0 || !insulated && cableTier.getElectricDamage() > 0`，其中
    ///   `electricDamage = insulated ? 0 : cableTier.electricDamage`
    pub fn cable(tier: CableTier, layers: u8, loss_milli: i64) -> Option<Self> {
        let absorption = cable_insulation::absorption(tier, layers).ok()?;
        Some(Self {
            cable_rating: tier.power_rating(),
            insulation_layers: layers,
            limits: ConductorLimits {
                fuse: Some(tier.conductor_breakdown_energy()),
                insulation: Some(Insulation {
                    breakdown: tier.insulation_breakdown_energy() as f64,
                    absorption,
                    shows_power: layers == 0 && tier.electric_damage() > 0.0,
                }),
            },
            ..Self::conductor(loss_milli)
        })
    }

    /// 受电端爆炸时不看爆炸抗性就算在波及范围里。Java: `MEASURED_BLAST_CABLES.contains(id)`
    pub const fn measured_blast(self) -> Self {
        Self {
            measured_blast: true,
            ..self
        }
    }

    /// 独立变压器：一个端点。Java: `IndependentSubstitutions.registerTransformer(…, lowTier)`
    pub const fn transformer(low_packet: i64) -> Self {
        Self {
            role: NodeRole::Transformer { low_packet },
            ..Self::ENDPOINT
        }
    }

    /// 特殊导线：导通时是每格 500 毫 EU 的导线。
    /// Java: `IndependentSubstitutions.registerCable` / `registerProtectiveCable` +
    ///       BuiltinEnergyProfiles.CONDUCTORS（`SPECIAL_CABLES.contains(id)`）
    ///
    /// 四种特殊导线的方块都是 IV 等级的线缆方块（`super(properties, CableTier.IV, 1, …)`），所以有
    /// IV 的导体击穿上限；它们的方块实体不是 `IEnergyConductor`，没有绝缘那一面（不剥皮、不电人）。
    pub const fn special_cable(kind: CableKind) -> Self {
        Self {
            role: NodeRole::Cable(kind),
            limits: ConductorLimits {
                fuse: Some(CableTier::Iv.conductor_breakdown_energy()),
                insulation: None,
            },
            ..Self::conductor(SPECIAL_CABLE_LOSS_MILLI)
        }
    }
}

/// Java 抛异常的两种情况。`Display` 是 Java 的异常消息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeRegistryError {
    /// Java: `IllegalStateException("Energy profiles are frozen after server startup")`
    Frozen,
    /// Java: `IllegalArgumentException("Duplicate energy profile: " + blockId)`
    Duplicate(String),
}

impl std::fmt::Display for NodeRegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frozen => f.write_str("Energy profiles are frozen after server startup"),
            Self::Duplicate(id) => write!(f, "Duplicate energy profile: {id}"),
        }
    }
}

impl std::error::Error for NodeRegistryError {}

/// 登记表。Java: `EnergyNodeRegistry`
#[derive(Debug, Default)]
pub struct NodeRegistry {
    by_id: FastMap<String, u32>,
    profiles: Vec<NodeProfile>,
    /// 登记号 → 方块 id。
    names: Vec<String>,
    /// 包着绝缘的线缆 → 少一层的那种线缆。Java: `mio_icif_block_wire.getBareCounterpart()`
    bare: FastMap<u32, u32>,
    /// 游戏的方块编号 → 登记号（`None`：这种方块没登记）。第一次见到一种方块时填，之后不再问名字。
    by_key: FastMap<BlockKey, Option<u32>>,
    frozen: bool,
}

impl NodeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一种方块，返回它的登记号（[`Element::block`](crate::core::runtime::energy::independent_si_energy::Element)）。
    /// Java: `register(blockId, profile)`
    pub fn register(
        &mut self,
        block_id: &str,
        profile: NodeProfile,
    ) -> Result<u32, NodeRegistryError> {
        if self.frozen {
            return Err(NodeRegistryError::Frozen);
        }
        if self.by_id.contains_key(block_id) {
            return Err(NodeRegistryError::Duplicate(block_id.to_owned()));
        }
        let index = self.profiles.len() as u32;
        self.profiles.push(profile);
        self.names.push(block_id.to_owned());
        self.by_id.insert(block_id.to_owned(), index);
        self.by_key.clear();
        Ok(index)
    }

    /// 登记“`block` 烧掉一层绝缘之后变成 `bare`”。两个都要先登记过。
    /// Java: `mio_icif_block_wire.LAYERS`（同一等级、少一层的普通线缆；特殊导线没有）
    pub fn set_bare_counterpart(&mut self, block: u32, bare: u32) -> Result<(), NodeRegistryError> {
        if self.frozen {
            return Err(NodeRegistryError::Frozen);
        }
        self.bare.insert(block, bare);
        Ok(())
    }

    /// `block` 烧掉一层绝缘之后的方块；没有（裸线、特殊导线）是 `None`。
    pub fn bare_counterpart(&self, block: u32) -> Option<u32> {
        self.bare.get(&block).copied()
    }

    /// 登记号对应的方块 id。
    pub fn name(&self, index: u32) -> Option<&str> {
        self.names.get(index as usize).map(String::as_str)
    }

    /// Java: `freeze()`
    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// 一种也没登记。这时所有方块更新都和电网无关，胶水可以直接跳过。
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    /// 按方块 id（`mio_icif:wiring/tin_cable`）查登记号。Java: `snapshot.containsKey(id)`
    pub fn by_name(&self, block_id: &str) -> Option<u32> {
        self.by_id.get(block_id).copied()
    }

    /// 按游戏的方块编号查登记号；这种方块第一次出现时用 `name` 问它的 id（之后记着）。
    pub fn by_key(&mut self, key: BlockKey, name: impl FnOnce() -> Option<String>) -> Option<u32> {
        if let Some(&known) = self.by_key.get(&key) {
            return known;
        }
        let found = name().and_then(|id| self.by_name(&id));
        self.by_key.insert(key, found);
        found
    }

    /// 登记号对应的角色。
    pub fn profile(&self, index: u32) -> Option<NodeProfile> {
        self.profiles.get(index as usize).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: EnergyNodeRegistry.register：同一个方块登记第二次抛 "Duplicate energy profile: <id>"；
    //   freeze() 之后登记抛 "Energy profiles are frozen after server startup"。
    //   conductorLoss(id)：`conductorLossMilliEu() >= 0` 的才是导线。
    #[test]
    fn registration_follows_the_java_registry() {
        let mut nodes = NodeRegistry::new();
        assert!(nodes.is_empty());
        let cable = nodes
            .register("mio_icif:tin_cable", NodeProfile::conductor(200))
            .unwrap();
        let machine = nodes
            .register("mio_icif:macerator", NodeProfile::ENDPOINT)
            .unwrap();
        assert_eq!(nodes.by_name("mio_icif:tin_cable"), Some(cable));
        assert_eq!(nodes.by_name("minecraft:stone"), None);
        assert_eq!(nodes.profile(cable).unwrap().conductor_loss, 200);
        assert_eq!(
            nodes.profile(machine).unwrap().conductor_loss,
            ENDPOINT_LOSS
        );
        let duplicate = nodes.register("mio_icif:tin_cable", NodeProfile::ENDPOINT);
        assert_eq!(
            duplicate.unwrap_err().to_string(),
            "Duplicate energy profile: mio_icif:tin_cable"
        );
        nodes.freeze();
        let late = nodes.register("mio_icif:late", NodeProfile::ENDPOINT);
        assert_eq!(
            late.unwrap_err().to_string(),
            "Energy profiles are frozen after server startup"
        );
    }
}
