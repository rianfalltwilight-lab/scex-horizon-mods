//! `processing` 的常量。每个常量注明 Java 来源。

/// 没有材料条目时用的功指数（kWh/t）：赤铁矿，也就是老的固定 600 EU 那一步的铁矿。
// Java: common/processing/SiMaterials.java DEFAULT_WORK_INDEX
pub const DEFAULT_WORK_INDEX: f64 = 12.7;

/// 每单位功指数的 EU：赤铁矿（12.7）在打粉机里是 600 EU，和改版前每次操作一样。
// Java: common/processing/Comminution.java EU_PER_WORK_INDEX = `600.0 / 12.7`
pub const EU_PER_WORK_INDEX: f64 = 600.0 / 12.7;

/// 材料表的数据目录：`data/<命名空间>/si_materials/*.json`。
// Java: common/processing/SiMaterials.java DIRECTORY
pub const SI_MATERIALS_DIRECTORY: &str = "si_materials";

/// 材料表的读取器在 Horizon 的 reload 监听表里的名字（本移植自己起的，Java 的监听器没有名字）。
pub const SI_MATERIALS_LISTENER: &str = "mio_icif:si_materials";
