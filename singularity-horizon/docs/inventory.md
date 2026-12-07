# 系统清单（PORTING.md 阶段 0.1）

Java 源：`/Users/shadow22/code/Singularity-Iteration`，`mio_icif` 0.1.11.354（NeoForge 21.1.218 / MC 1.21.1）。
Horizon SDK：f1bb66f（`horizon-mod.toml` 的 `[native] horizon`）。

## 怎么读这份文件

- 每个 Java 包一节，固定五项：**注册内容**、**核心机制**、**外部模组依赖**、**对应的 Horizon API**、**API 缺口**。
- 路径缩写：`J/` = `src/main/java/com/miophas/singularity_iteration/`（Java 仓库内）。ID 一律省略 `mio_icif:` 前缀。
- 数量来自注册表 grep / glob 计数。grep 工具单次最多返回 100 条，超过的部分是分段手数，标“约”的误差约 ±3。
- “对应的 Horizon API”里出现的名字都在 SDK f1bb66f 里核对过：
  - `hook:xxx`：`cargo horizon-mod hooks <词>` 能查到的 hook（`Hooks` 方法或 Part 方法）；
  - `capability:horizon:xxx`：`cargo horizon-mod hooks --all capability:` 列出的内置 capability；
  - 其他类型和方法（`CapabilityKey`、`AttachmentType`、`PayloadRegistrar::play_to_client` 等）来自 `cargo horizon-mod hooks --all <词>` 或 `.horizon/sdk/api/crates/horizon-mod-api/src/`、horizon `docs/modding/src/`。
- “API 缺口”是 f1bb66f 里**查不到**对应物的东西，最后一节汇总，也同步进 PORTING.md。

## 全局数字

| 类别 | 数量 | 来源 |
|---|---:|---|
| 方块 | 约 292（其中约 6 个无物品）+ 各包自带注册（armory 5、builder 3、suit 1、logistics 1、流体方块） | `common/registry/mio_icif_blocks.java` 等 |
| 方块实体类型 | 约 182 + armory 3、builder 3、suit 1、logistics 1 | `mio_icif_block_entities.java` 等 |
| 菜单类型 | 114 + 工具菜单 5 + armory/builder/suit 各 1 | `mio_icif_menus.java`、`menu/tool/mio_icif_tool_menus.java` |
| 物品 | 方块物品约 286 + 独立物品数百（工具 43、护甲 30、反应堆约 55、升级 10、电池约 15、套装模块约 33×(1~2)、资源、单元……） | `common/item/**/mio_icif_*.java`、`mio_icif_items.java` |
| 实体类型 | 12（`entity/`）+ 2（armory） | `entity/mio_icif_entities.java`、`armory/ArmoryRegistry.java` |
| 配方类型 / 序列化器 | 35 / 35（+ suit 的 `legacy_armor_conversion` 序列化器） | `recipe/**` |
| 自定义配料类型 | 4 | `recipe/mio_icif_IngredientTypes.java` |
| 数据组件 | 13 + `battery_energy`（core）+ `armory_link`/`armory_target` | `mio_icif_data_components.java` 等 |
| 声音事件 | 约 160 + core 3 | `mio_icif_sounds.java`、`core/platform/neoforge/CoreSounds.java` |
| 网络包 | 100+（`mio_icif_Network` 直接注册 76 个：38 C2S / 38 S2C，其余分散在各包） | `common/network/mio_icif_Network.java` |
| 自定义 capability | 约 25（EU、long 能量、HU、KU、机器/发电机/变压器/管道……） | `core/api/capability/IMioIcifCapabilities.java` 等 |
| SavedData | 至少 10（见各节） | |
| 玩家/方块实体附件 | 5（`armory_origin`、`nano_core`、`quantum_core`、`wingman_command`、`clean_generator_owner`） | |
| 命令 | 根 `/mio_icif`，12 个子命令组 | `common/command/` |
| Mixin | 20 类（通用 10、客户端 8、可选 compat 2） | `*.mixins.json` |
| 配置 | `ModConfigSpec` COMMON 约 105–110 项 + 自写 `core.ini` + 客户端 `FcsClientConfig` | |

---

## core/api（约 270 文件，公开接口）

**注册内容**
- 不用 DeferredRegister，只在静态字段里创建 capability（由 `common` 注册提供者）：
  - `J/core/api/capability/IMioIcifCapabilities.java` 15 个：方块 `eu_storage`、`machine`、`generator`、`api_heat_storage`、`api_kinetic_storage`、`transformer`、`pipe`、`energy_converter`；物品 `eu_storage_item`、`electric_item`、`upgrade_item`、`reactor_component`、`weapon`、`solar_helmet`、`jetpack`、`fluid_cell`。
  - `api/energy/storage/EUApi.java`：`sided_eu_energy_storage`（方块，分面）、`eu_energy_storage`（物品）。
  - `api/energy/storage/ILongEnergyStorage.java`：`long_energy_storage`（方块 / 实体 / 物品，可和 FE 互转）。
  - `api/heat/HUCapabilities.java`、`api/kinetic/KUCapabilities.java`：`heat_storage/heat_source/heat_conductor`、`kinetic_storage/kinetic_source/kinetic_conductor`（方块 / 实体 / 物品）。
- 子包：`energy`（grid/storage/tile/event）、`item`、`machine`（含 builder）、`upgrade`、`suit`、`exchange`、`reactor`、`event`、`kinetic`、`heat`、`network`、`crop`、`multiblock`……
- 关键类：`MioIcifAPI`（总入口）、`energy/storage/CableTier`（14 级：LV 32 / MV 128 / HV 512 / EV 2048 / IV 8192 … MAX、UNLIMITED，每级带包大小、击穿能量、线损）、`energy/grid/IEnergySource|Sink|Conductor|Emitter|Acceptor`、`EnergyPacketPolicy`、`machine/MachineStatus`、`IComparatorSource`、`api/event/*`（MachineWorkStart/Complete、Generator Start/Stop、MultiblockFormed/Broken……）、静态注册表 `ReactorLayoutRegistry`、`StructureBlueprintRegistry`、`SuitModuleRegistry`。

**核心机制**
IC2 式 EU 语义：能量以“包”传输，包大小由电压等级决定，超压会击穿导线、炸毁受电端。`MioIcifAPI` 用服务定位器把 `common` 的实现（EnergyNet、Recipe、Heat、Kinetic、Reactor、Crop……）暴露给附属模组。公开事件发在 NeoForge 总线上。

**外部模组依赖**：无（架构检查禁止 core 引用外部模组）。

**对应的 Horizon API**
- 自定义 capability：`CapabilityKey::new("mio_icif:sided_eu_energy_storage")` 等（docs `concepts/capabilities.md`“Declare your own capability”），实体 / 物品用 `EntityCapabilityKey`、`ItemCapabilityKey`；注册提供者用 `r.block_entity_capability(...)` / `r.block_capability(...)`。
- FE 对外：`capability:horizon:energy`、`capability:horizon:item_energy`、`capability:horizon:entity_energy`（trait `EnergyHandler`，`fn:move_energy`）。
- 公开 API 给其他 Horizon 模组：模组间依赖见 docs `concepts/dependencies.md`；可选调用用 `macro:if_installed`。
- 自定义事件：Horizon 没有“模组自建事件总线”，改为 Rust trait / 回调注册表（纯 Rust，不需要 API）。

**API 缺口**
- **能量单位宽度**：`EnergyHandler` 的 `amount/capacity/insert` 都是 `u32`（`parts/energy.rs`），SI 的储能是 `long`。SI 内部 EU 走自定义 capability，数量用 `i64`（阶段 2.2 定的，见 PORTING.md“EU 的数值类型”；这里原来写的是 `u64`）；对外 FE 端口和 Java 一样在 `Integer.MAX_VALUE` 饱和。不算 hook 缺口，记为设计约束。
- **附属模组 API 的跨模组暴露**：Java 附属通过 `mio_icif-api` JAR 调用；Horizon 侧需要确认 native 模组之间能否直接链接 Rust API（docs `concepts/dependencies.md` 待细读），暂列待确认。

## core/runtime（约 150 文件，引擎实现）

**注册内容**
- 无注册表项。SavedData 3 个：`scex_wind_sim`（`runtime/world/WindSim`）、`scex_radiation`（`runtime/radiation/RadiationState`）、`si_nuclear_fallout`（`runtime/radiation/NuclearFalloutState`）。
- 子包：`energy`（约 58，含 `engine/` 22、`grid/` 3）、`processing` 27、`reactor` 13、`crop` 7、`uu` 6、`machine`、`multiblock`、`radiation`、`world`、`upgrade`、`heat`、`kinetic`、`sync`、`diagnostics`；根目录 `CoreConfig`、`PerfCounters`、`TickMarks`、`ComparatorSignals`、`NeighbourCaps`。

**核心机制**
- 能量网络引擎 `runtime/energy/IndependentSiEnergy.java`（5333 行），每维度一个 `WorldGrid`。**拓扑增量更新**：`PlatformTopology` 监听区块加载/卸载、方块变化和 mixin 回调，把改动排队；`engine/ConductorRegistry` 按连通分量（island）维护图，编辑只重建被触及的分量，未触及的保留顶点 ID 和路径缓存（LRU）；`ConductorGraph` 把度为 2 的链压成带权边。
- 每 tick：`LevelTickEvent.Pre` 补结算暂停端点 → 方块实体 tick → `LevelTickEvent.Post`（低优先级）发布拓扑并结算（`engine/FairShareDistributor` 做 max-min 水位分配，四阶段，窗口上限 32 源 / 128 汇，跨 tick 续算）→ `ServerTickEvent.Post` 计数。
- 线损 `LOSSLESS | PROPORTIONAL`（默认 `proportional`，0.1.11.279 起；`CableTier` 注释说的“默认 lossless”已过时，GameTest 由 `build.gradle` 固定成 lossless。阶段 2.1 读代码确认，见 PORTING.md“线损默认值”）；FE 换算 4 FE = 1 EU（`FeLedger`）；外来 FE 方块包装成 `ForeignEndpoint`。过压效果：熔线、绝缘脱落、1.5 格电击、受电端爆炸。
- 机器休眠 `processing/MachineSleep`：空闲 20 tick 后休眠。配置 `CoreConfig` 是自写 ini 解析器，读 `assets/mio_icif/config/core.ini`。

**外部模组依赖**：无。

**对应的 Horizon API**
- tick 编排：`hook:level_tick_pre`、`hook:level_tick_post`、`hook:server_tick`（含 Pre/Post 两相）、`hook:block_entity_tick`。
- 拓扑增量：`hook:chunk_load`、`hook:chunk_unload`、`hook:chunk_ticket_level_updated`、`hook:neighbor_notify`、`hook:block_changed`（全局 setBlock 已提交）、`BlockPart` 的 `hook:on_block_state_change`。
- 右键拦截：`hook:right_click_block`。
- SavedData → 维度级附件：`AttachmentType` + `Holder::Level`（docs `concepts/attachments.md`）。
- 配置：`hook:register_configs`、`Config::new`（`config/<mod_id>-<kind>.toml`）、`hook:config_loading` / `hook:config_reloading`。`core.ini` 作为资源时走 `hook:add_server_reload_listeners`。
- 爆炸：`hook:explosion_start`、`hook:explosion_detonate`。
- 性能计数：`/modprofile`、`profiler`（SDK `src/profiler.rs`）。

**API 缺口**
- **SavedData 文件名兼容**：Horizon 的维度级附件存在 `data/horizon/attachments.dat`，不是 Java 的 `data/scex_wind_sim.dat` 等独立文件。旧存档的 SI SavedData 不会被自动读到 → 需要“读取任意 `data/<name>.dat`”的迁移入口（hook request），或一次性迁移工具。
- `hook:level_tick_post` 没有监听优先级参数（Java 用 `EventPriority.LOW` 确保在其他模组之后结算）。docs `start/writing-hooks.md` 有“listener order”，待确认能否声明顺序。

## core/prefab（44 文件，可继承基类）

**注册内容**：无，只提供基类。

**核心机制**
- 继承树：`AbstractEnergyBlockEntity`（实现 `IEnergySource/IEnergySink/IUpgradableBlock/IWrenchable/IRemoteSwitchable/ILoadPriority`，内含 `CustomEUEnergyStorage`，经 `FeMachineBridge` 暴露 FE）→ `AbstractProcessingMachineBlockEntity`（`WorldlyContainer`）→ `AbstractStandardMachineBlockEntity` / `GenericMachineBlockEntity`；`AbstractGeneratorBlockEntity`；`AbstractEnergyStorageBlockEntity`；`AbstractWireBlockEntity`；`MultiblockEnergyCore/Part`；热能、动能各一套；`AbstractTankBlockEntity`。
- 加工模型：超频每个 ×0.7 时间、×1.6 功率；工序短于 1 tick 后并行，最多 64 次/tick；储能升级 +10000 EU（`core/runtime/upgrade/MachineUpgradeStats`）。
- 物品：`AbstractBattery`（电量存数据组件 `battery_energy{energy,maxEnergy}`）、`AbstractElectricTool`、`AbstractElectricArmor`；物品栏 `MachineItemHandler`、`SlotLayout`；飞行 `flight/JetpackFlightController`。
- **NBT 键（存档兼容必须原样保留）**：`energy`(long，兼容 int)、`scex_energy_fraction`、`scex_fe_uncertain_output`、`cable_tier`、`is_power_source`、`power_output`、`remote_disabled`、`load_priority`；加工机 `inventory`、`progress`、`is_working`、`scex_oc_throttle`、`scex_work_cycle{duration,energy}`、`scex_item_output_pending`、`scex_item_input_pending`、`scex_operation_ticks`；发电机 `Items`、`BurnTime`、`BurnDuration`；储能 `Items`、`RedstoneMode`(byte)；热/动能 `heat`、`kinetic`；储罐 `FluidTank`；多方块 `structureCompleted`、`coreX/Y/Z`、`structureComplete`。

**外部模组依赖**：无。

**对应的 Horizon API**
- 行为：`BlockEntityPart`（`hook:block_entity_tick`、`hook:block_entity`、`hook:stateful_block_entity`）+ `BlockPart`（比较器 `has_analog_output`/`analog_output`，见 docs `concepts/parts.md`）。
- 物品栏：`DefaultCapabilitiesRegistrar` 的 `block_container`（`ModContainer`）/ `block_fluids`（`ModFluidTanks`）/ `block_energy`（`ModEnergyBuffer`）；内部槽 `item_slot` / `set_item_slot`（docs `how-to/world/machine-menu-data.md`）；外部访问 `capability:horizon:items`、`capability:horizon:fluids`。
- NBT：方块实体保存的 compound 由 mod 自己写，键名可原样沿用。`BlockEntityTypeBuilder::transform` / `BlockEntitiesRegistrar::set_block_entity_transform`（trait `BlockEntityTransform`）**不是**旧格式迁移：它只在结构模板放置和世界生成时调用，用来让存档数据跟着旋转、镜像（horizon `docs/modding/src/concepts/parts/block-entity-types.md`“Transform saved data with a structure”）。这里原来写成了迁移入口，阶段 2.2 更正。旧格式要在 Part 里自己读（见 PORTING.md“储能和物品栏”）。
- 物品电量：`hook:component_types` 注册 `battery_energy`，`ItemComponentHandler` 读写；FE 对外 `capability:horizon:item_energy`（`ItemComponentEnergy` 只支持 int 组件，SI 的 compound 组件需要自写 handler）。
- 事务：`host.transaction`（docs `concepts/transactions.md`）。

**API 缺口**：无硬缺口。注意 Horizon 物品槽 `set_max_stack_size` 上限 99（见 `common/mixin`）。

## core/platform（11 文件，NeoForge 胶水）

**注册内容**
- 数据组件 `battery_energy`（`CoreDataComponents`，持久化 + 同步）；声音 `machine.work`、`cable.break`、`machine.complete`（`CoreSounds`）。
- `CoreCapabilityRegistration`：给方块实体注册 `EUApi.SIDED`、`ILongEnergyStorage.BLOCK`、FE、`FluidHandler.BLOCK`。

**核心机制**
- `energy/PlatformTopology.java`（1095 行）只维护导线位置索引和改动队列，订阅 `BlockEvent.NeighborNotifyEvent`、`ChunkEvent.Load/Unload`、`ChunkTicketLevelUpdatedEvent`、`LevelEvent.Unload`、`ServerTickEvent.Post`、`LevelTickEvent.Post`、`ServerStoppedEvent`。
- `IndependentSubstitutions` / `IndependentCableFactory` / `IndependentTransformerFactory`：按方块状态把变压器和特殊导线（检测线、断路线、保险丝、分流线）的方块实体换成“独立”实现，并去掉 ticker（由引擎统一结算）。变压器 NBT：`buffer`、`buffer_long`、`buffer_fraction`、`scex_energy_fraction`、`mode`、`active`、`redstone_signal`；特殊导线：`active`、`scex_poll_age`、`RedstoneLevel`、`protection`(long[])。

**外部模组依赖**：无。

**对应的 Horizon API**
- 组件 `hook:component_types`；声音由 `assets/mio_icif/sounds.json` 声明，播放用 `SoundPlay::at` / `LevelRef::play_sound`。
- 事件对照：`hook:neighbor_notify`、`hook:chunk_load`、`hook:chunk_unload`、`hook:chunk_ticket_level_updated`、`hook:server_tick`、`hook:level_tick_post`。
- 方块实体替换：`hook:stateful_block_entity` + `hook:block_entity`（按放置时的方块状态决定初始数据）——可以替代 mixin 的 `newBlockEntity` 包装；“不注册 ticker”= 该 Part 不实现 `block_entity_tick`。

**API 缺口**
- `LevelEvent.Unload`、`ServerStoppedEvent`、`ServerAboutToStart`：本次用 `hooks` 只查了 tick/chunk 相关，未逐个核对，阶段 2.2 开工前确认（列为待确认，不算确定缺口）。

## core/mixin（1 文件）

**注册内容**：`scex-independent-platform.mixins.json`（required）只有 `IndependentChunkMixin`，目标 `LevelChunk`。

**核心机制**
1. `setBlockState` RETURN：方块类型变化且新旧状态带方块实体时 `TopologyClock.bump`，并 `PlatformTopology.physicalBlockChanged`。
2. `@WrapOperation EntityBlock.newBlockEntity`（setBlockState / createBlockEntity / promotePendingBlockEntity 三处）：变压器、特殊导线换成独立实现。
3. `updateBlockEntityTicker` HEAD：独立实现不挂 ticker。

**外部模组依赖**：无。

**对应的 Horizon API**
- 1 → `hook:block_changed`（全局，服务端已提交的 setBlock）或 `BlockPart` 的 `hook:on_block_state_change`。
- 2 → `hook:stateful_block_entity` + `hook:block_entity`。
- 3 → Part 不实现 `hook:block_entity_tick` 即无 tick。

**API 缺口**：预计无需 native route。`block_changed` **不覆盖**区块加载（阶段 2.2 第五段查 SDK 源码和文档确认：它只在 `Level.setBlock` 提交时触发）；区块加载用 `hook:chunk_load` + `LevelRef::block_entities` 扫描。Java 在 `promotePendingBlockEntity` 上的包装只是为了替换方块实体的类，Horizon 上不需要。第 3 条有一个反过来的问题：Horizon 没有方块实体的存档钩子，变压器要挂一个 tick 才能把余额写进存档数据（PORTING.md API 缺口 13）。

**落实情况（阶段 2.2 第七段）**：方块实体那一半已经用 Rust 写了（`src/core/platform/energy/independent/`），没有用 native route。和上面的对照有两处不同：第 2 条没用 `hook:stateful_block_entity`（Java 的工厂不看方块状态，`hook:block_entity` 给的初始数据对每个状态都一样）；第 3 条两种方块实体都 tick（特殊导线的开关状态、继电器状态同样要靠 tick 写进存档数据）。Part 还没注册，等这些方块在阶段 3.1 声明。细节见 PORTING.md“独立变压器和特殊导线”。

---

## common/registry（7 文件）+ 入口类

**注册内容**
| 文件 | 写法 | 数量 / 代表 ID |
|---|---|---|
| `mio_icif_blocks.java`（1184 行） | `registerBlock("…")`（同时注册 `MachineBlockItem`）、`registerBlockNoItem`、`BLOCKS.register` | 约 292 方块。ID 带路径：`generator/block_thermal_generator`、`producer/block_powder_elc`、`wiring/block_bat_box`、`wiring/cable/block_tin_cable`、`fusion/block_fusion_controller`、`pipe/fluid_pipe_bronze`、`build/rubber_planks`、`crop/stick`；alias `wiring/block_tesu_electrode` → `wiring/block_tesu_casing` |
| `mio_icif_items.java` | `ITEMS.register` | 本文件 9 个（青铜剑、7 个 `rotors/item_*_rotor`、`normal/item_recovered_parts`），另含方块物品、`pipe/fluid_pipe_<grade>_<size>` |
| `mio_icif_block_entities.java`（1174 行） | `BLOCK_ENTITIES.register("…", Builder.of(…))` | 约 182，ID 扁平：`batbox`、`powder_elc`、`fusion_controller`、`gesu_core`、`pipe_water` |
| `mio_icif_menus.java` | `MENU_TYPES.register` | 114：`powder_elc_menu`、`bat_box_menu`、`storage_box_menu_27/45/63/84/126`、`energy_terminal_menu`；约 12 个带 buf（`IContainerFactory`） |
| `mio_icif_data_components.java` | `registerComponentType` | 13：`fuel_rod_durability`、`reactor_component_data`、`reactor_layout`、`id_card`、`suit_modules`、`suit_lattice`、`suit_mk2`、`suit_bays`、`suit_living_lining`、`suit_links`、`suit_core`、`suit_palette`、`blade_core`（全部 persistent + 网络同步） |
| `mio_icif_sounds.java` | `sound("…")` | 约 160（`machine.demolish` 等） |
| `mio_icif_capacities.java`（3354 行） | `RegisterCapabilitiesEvent` 监听器 | FE（所有 `mio_icif` 方块实体）、ItemHandler / FluidHandler（逐机器、分面）、`FluidHandler.ITEM`（单元、喷雾器）、`EnergyStorage.ITEM`（所有 `IBatteryItem`），以及 core 的全部自定义 capability；能量转换器 EU/long 只在 SI 面、FE 只在正面 |

方块分类（数量）：矿石和金属块 25、机器外壳 2、发电机约 39、其他发电/蒸汽 13、储能 26（BatBox→EESU + 充电座、GESU、TESU）、电缆 13、电网配件 13（6 个变压器、检测/断路/保险丝/分流线、能量终端、无线节点）、加工机器约 50、反应堆和炸药 8、核聚变 16、石油钻机 7、管道 6、建筑约 40（储物箱 6、储罐 5、橡胶木 13……）、自然约 9、作物 9。

其他 DeferredRegister（分散在各包）：流体（`block/environment/fluid/mio_icif_fluids.java`，FLUID_TYPES + FLUID + 方块 + 桶）、物品（`item/**` 各注册类、`integration/CuriosIntegration`）、`armory/ArmoryRegistry`、`builder/BuilderRegistry`、`suit/SuitRegistry`、`logistics/LogisticsRegistry`、`recipe/**`（RECIPE_TYPE + SERIALIZER）、`recipe/mio_icif_IngredientTypes`、`item/mio_icif_creativeTabs`、`entity/mio_icif_entities`、`entity/villager/mio_icif_villagers`（POI + 职业）、`particle/mio_icif_Particles`、`effect/mio_icif_effects`、`advancement/CleanEnergy`（附件）、`world/feature/mio_icif_foliage_placers`、`mio_icif_tree_decorators`、`armory/ArmoryComponents`、`menu/tool/mio_icif_tool_menus`、`compat/slashblade/SiSlashBladeContent`。

入口 `common/Singularity_Iteration.java`：mod 总线 `FMLCommonSetupEvent`、`ModConfigEvent`、`BlockEntityTypeAddBlocksEvent`、`RegisterCapabilitiesEvent`；NeoForge 总线 `ServerStartingEvent`、`ServerStoppingEvent`、`RegisterCommandsEvent`、`TagsUpdatedEvent`、附魔等级事件、盾牌格挡事件；按 `ModList.isLoaded("curios"|"enderio")` 条件注册联动。

配置 `Singularity_Iteration_Config.java`（819 行）：`ModConfigSpec` COMMON，约 105–110 项，10 段（`FutureMarket` 约 70、`NuclearExplosion`、`Weapons`、`TerraELC`、`Scanner`、`EnergyNet`、`MinerRange`、`SteamRepressurizer`、`ScannerPricing`、`BlueprintBuilder`）。例：`EnergyNet.lineLossModel="proportional"`、`dispatchMode="merit"`、`wirelessNodeTransferPerTick=524288`、`NuclearExplosion.reactorExplosionPowerLimit=45`、`TerraELC.blocksPerTick=100`。

**核心机制**：注册集中在这里；capability 注册遍历所有 `mio_icif` 方块实体类型挂 FE，再按机器挂物品/流体。

**外部模组依赖**：无直接 import（Mekanism 桥 `MekanismStrictEnergyBridge` 是反射）。

**对应的 Horizon API**
- 方块 / 物品：数据驱动（manifest `capabilities = ["registries"]`：“New blocks, items and mob effects from the mod's `data/`”），代码声明用 `hook:blocks`、`hook:items`；行为挂 `BlocksRegistrar::attach_block_part`（`r.block_part`）、`ItemPart`。
- 方块实体：`BlockEntitiesRegistrar::declare_block_entity_type` / `Registrar::block_entity_type`（`BlockEntityTypeBuilder::blocks`），`hook:block_entity_type_add_blocks`。
- 菜单：`MenuPart`、`MenusRegistrar`、`player.open_menu(host, entity)`（docs `how-to/world/machine-menu-data.md`）。
- 数据组件：`hook:component_types`、`hook:modify_default_components`。
- 声音：`assets/mio_icif/sounds.json`（数据），播放 `SoundPlay`。
- Capability：`r.block_entity_capability(&ITEMS, …)`、`r.block_capability`、`BlocksRegistrar::provide_block_capability`、`DefaultCapabilitiesRegistrar`；FE `capability:horizon:energy` / `item_energy`；流体 `capability:horizon:fluids` / `item_fluids`。
- 配置：`hook:register_configs`、`Config::new`、`hook:config_loading`、`hook:config_reloading`；玩家可调设置 `hook:setting_changed`（docs `how-to/mod-settings.md`）。
- 入口事件：`hook:server_starting`、`hook:world_lifecycle`、`hook:server_stopped`、`hook:register_commands`、`hook:tags_updated`、`hook:get_enchantment_level`、`hook:living_shield_block`；`FMLCommonSetupEvent` 的工作放进 `Hooks::register`。
- 条件联动：`macro:if_installed`。

**API 缺口**
- **注册 alias**（`wiring/block_tesu_electrode` → `block_tesu_casing`、armory 的 `normal/item_armory_connector` → air）：`hooks --all alias` 无结果。需要 ID 重映射（类似 NeoForge `RegistryAliases`）的 hook request；临时方案：保留旧 ID 作为隐藏方块/物品，`block_entity_tick` 或加载时替换。
- `FMLCommonSetupEvent` 没有同名 hook（`hooks FMLCommonSetup` 无结果）；用 `Hooks::register` 替代，不算缺口。

## common/block（约 253 文件）

**注册内容**（注册本身在 registry）：子目录 `build` 26、`checker` 1、`crop` 10、`energy_converter` 1、`energycontainer` 24、`environment` 6（含流体）、`fusion` 2、`generator` 37、`hugenerator` 5、`kugenerator` 6、`oilrig` 8、`ore` 2、`pipe` 4、`producer` 65、`reactor` 10、`transformer` 7、`wire` 3、`wiring` 6、根目录 8（`mio_icif_entity_block` 基类、`MachineBlockItem`/`MachineContents`/`MachineItemData`/`MachineSalvage`）。

**核心机制**
- 机器方块水平 `FACING` + `LIT`；比较器 = 已占用槽数 × 15 / 总槽数（`mio_icif_block_powder_elc` 101–115 行）。机器被扳手拆下时物品带着库存（`MachineBlockItem`）。
- 电缆六向 Boolean + `WATERLOGGED` + `CASING`（`EnumProperty<WireCasing>`，旧存档靠 mixin 补属性）；管道六向；橡胶木 `has_harz`/`has_spot`；建筑泡沫随机刻硬化；脚手架悬空强度；储罐 16000/32000/64000/128000/1024000 mB；储物箱 27/45/45/63/126/84 格。
- 多方块：GESU、TESU（7×7×13，`data/mio_icif/multiblock/tesu.json`）、大型制造机、油井、蒸汽隧道、核聚变、流体反应堆。

**外部模组依赖**：无。

**对应的 Horizon API**
- `BlockPart`：`has_analog_output`/`analog_output`、`hook:use_item_on`、`hook:use_without_item`、`hook:neighbor_changed`、`hook:on_block_state_change`、`hook:fall_on`、`hook:sound_type`、`hook:piston_push_reaction`、`hook:on_destroyed_by_player`、`hook:clone_item_stack`、`hook:tool_modified_state`、`hook:rotate`。
- 掉落带库存：`hook:loot_drops`、`block_container_keeps_contents`（docs `concepts/capabilities.md`）。
- 方块状态 / 属性：数据声明（`assets/.../blockstates`、方块 JSON），读取 `BlockStates::definition`、`BlockState::with`。
- 流体方块：`FluidPart`、`hook:register_fluid_models`。

**API 缺口**
- **旧方块状态补属性**（电缆 `casing`）：Java 用 mixin 改 `ChunkSerializer.read` / `NbtUtils.readBlockState`。Horizon 有 `BlockEntityTransform`（只管方块实体 NBT）和 `upgrade_block_entity_nbt`，没有查到“方块状态 DataFixer”入口 → hook request（模组方块状态升级）。临时方案：缺属性时用方块默认值（`casing` 默认 none 即可，行为一致）。

## common/blockentity（约 222 文件）

**注册内容**（注册在 registry）：子目录 `batbox` 27、`build` 7、`fusion` 4、`generator` 40、`huentity` 5、`kuentity` 10（含 `WindPhysics`、`WaterPhysics`）、`oilrig` 6、`pipe` 6、`producer` 68（含 `tower/`、`PumpSurvey`、`DistillerGroup`）、`reactor` 11（核爆、辐射落尘调度）、`transformer` 1、`wiring` 4（`terminal/NetworkWalker`）、其余各 1。

**核心机制**
- 基类全来自 `core/prefab`。tick：方块 `getTicker()` 客户端返回 null，服务端调静态 `tick(level,pos,state,be)` 再转发到基类。
- NBT 例：地热 `LavaTank`、`CurrentLavaBurning`；发酵机 `biomassTank`、`biogasTank`、`scex_work_credit`；高炉 `airTank`、`scex_blast{…}`；电炉 `RecipesUsed`、`furnace_temperature`；离心机 `heat_storage`、`centrifuge_speed`。
- 旧存档迁移：`createLegacyPipeEntity`（旧版所有管道都存成 `pipe_water`）。

**外部模组依赖**：无（`MultiblockEnergyPart` 实现的 `IJadeDisplayDelegate` 是 SI 自己的接口）。

**对应的 Horizon API**
- `BlockEntityPart`：`hook:block_entity_tick`、`hook:block_entity_client_tick`、`hook:block_entity`、`hook:stateful_block_entity`（旧管道按状态选类型）。
- 菜单数据：`BlockEntityRef::set_data_slots` / `set_data_slot`（上限 256 个）。
- 内部槽：`item_slot` / `set_item_slot`；外部 `capability:horizon:items`、`capability:horizon:fluids`。
- NBT 迁移：`BlockEntityTransform`。
- 邻居 capability：`level.capability(host, &KEY, pos, side)`。

**API 缺口**：无硬缺口。

## common/bootstrap（3 文件）

**注册内容**：无。`CommonCoreBootstrap.install()` 组装 API 服务、能量配置档、多方块控制器、反应堆布局、结构蓝图、TESU 无线、`ExchangeApi`、core 组件和声音；`CommonApiServices` 懒加载单例；`IndependentPlatformMod` 是空的 `@Mod("scex_energy_platform")`。

**核心机制**：启动时把 `common` 实现装进 `core/api` 的服务定位器。

**外部模组依赖**：无。

**对应的 Horizon API**：`Hooks::register`（一次性初始化）；静态服务用 Rust `OnceLock` 等，不需要 API。

**API 缺口**：第二个 mod id `scex_energy_platform`——Horizon 一个包一个 id，不需要保留（它没有内容）。无缺口。

## common/event（9 文件）

**注册内容**：无；伤害类型键 `mio_icif_DamageTypes`（数据驱动）。

**核心机制**：全局事件监听：护甲/喷气背包 tick、摔落、伤害减免（电力护甲）、辐射方块管理、扳手采集、扳手拆其他模组机器、工具箱合成保护、纳米箭寿命、作物注册。

| Java 事件 | Horizon hook |
|---|---|
| `PlayerTickEvent.Post` | `hook:player_tick_post` |
| `LivingEquipmentChangeEvent` | `hook:living_equipment_change` |
| `LevelTickEvent.Pre/Post` | `hook:level_tick_pre` / `hook:level_tick_post` |
| `LivingFallEvent` | `hook:living_fall` |
| `LivingDamageEvent.Pre/Post` | `hook:living_damage_pre` / `hook:living_damage_post` |
| `BlockEvent.NeighborNotifyEvent` | `hook:neighbor_notify` |
| `PlayerLoggedOutEvent` | `hook:player_logged_out` |
| `LevelEvent.Unload` | `hook:level_unload` |
| `PlayerChangedDimensionEvent` | `hook:player_changed_dimension` |
| `PlayerRespawnEvent` | `hook:player_respawned` |
| `PlayerEvent.HarvestCheck` / `BreakSpeed` | `hook:player_harvest_check` / `hook:player_break_speed` |
| `PlayerEvent.ItemCraftedEvent` | `hook:item_crafted` |
| `EntityTickEvent.Post` | `hook:entity_tick_post` |
| `PlayerInteractEvent.RightClickBlock` | `hook:right_click_block` |
| `FMLCommonSetupEvent` | `Hooks::register` |

**外部模组依赖**：无。

**API 缺口**：监听优先级（Java 用 `HIGHEST`/`HIGH`/`LOWEST`）需按 docs `start/writing-hooks.md` 的 listener order 确认；其余全部有对应 hook。

## common/util（10 文件）

**注册内容**：标签键 `mio_icif_tags`（数据驱动）。

**核心机制**：辐射防护判定（`RadiationProtectionUtil`、`RadiationShielding`、`NuclearRadiationHandler`）、领地权限 `BlockEditPermission`、流体容器槽、配方结果、网络包限流 `PacketRateLimit`/`PacketLimits`、GUI 全局变量。

**外部模组依赖**：无。

**对应的 Horizon API**：标签 `ItemsHost::entity_type_in_tag` 等标签查询、`BlockStates::matches`；权限检查 `PlayerRef::may_use_item_at`、`hook:entity_place`；包限流：`PayloadRegistrar` 有 `PayloadBusy` 诊断，限流逻辑仍由 mod 自写。

**API 缺口**：无。

---

## common/energy（22 文件）

> 电网引擎本体在 `core/runtime/energy`，这里是发电机物理和工具。

**注册内容**：网络包 1 个（S2C `grid_rules`，登录时告诉客户端线损模型）；`MekanismStrictEnergyBridge` 用反射给 Mekanism 注册 strict-energy 包装；SavedData `ChunkLoaderPolicy` 的 “Parking”。

**核心机制**
- 发电机物理（纯静态）：`SolarPhysics`（`CLIP=700.0`、`DIFFUSE=0.15`）、`StirlingPhysics`、`SteamPhysics`（`TURBINE_EFFICIENCY=0.75`）、`GeoPhysics`、`GeomagPhysics`、`RtgPhysics`、`IncineratorPhysics`、`ElectricMotorKinetics`、`EngineGovernor`。
- `GeneratorOutput`：每台发电机的基准 EU/t 和配置倍率（太阳能 1、量子太阳能板 7168、地热 20、动能 1 EU / 4 KU）。
- `PowerDiagnosis`：沿导线解释“为什么没电”（缓存 20 tick，最多 16384 导体）；`Recorder` 采样；`ChunkLoaderPolicy` / `OwnedChunkTickets` 区块加载。

**外部模组依赖**：Mekanism（仅反射字符串类名，无编译期 import）。

**对应的 Horizon API**
- 纯 Rust 函数，无需 API。
- 网络包：`PayloadRegistrar::play_to_client_typed`；登录时发：`hook:player_logged_in`。
- 区块加载：`TicketsRegistrar::register_ticket_controller`、`hook:validate_tickets`、`ChunkRef::set_mod_forced`。
- SavedData：`Holder::Level` 附件。

**API 缺口**：Mekanism strict-energy 桥——Horizon 上没有 Mekanism，跳过（见“外部模组”汇总）。

## common/machine（9 文件）

**注册内容**：网络包 2 个（S2C `MachineStatusPacket`：每 10 tick 按区块发状态灯变化，`MAX_ENTRIES=4096`；S2C `MinerFxPacket`）。

**核心机制**：机器状态灯跟踪（`MachineStatusTracker`：`INTERVAL=10`、`HOLD=30`），客户端运行状态驱动循环音效；高级矿机重做（`MinerState`、`MinerMeter`、`MinerRange` `FREE=12`/`MORE=6`、`MinerRig` 井架动画 NONE/IRON/DIAMOND/IRIDIUM/LASER）。加工逻辑本身在 `core/prefab` + `core/runtime/upgrade`。

**外部模组依赖**：无（Jade provider 在 `integration/jade`）。

**对应的 Horizon API**：`PayloadRegistrar::play_to_client_typed`；按区块订阅 `hook:chunk_watch` / `hook:chunk_unwatch` / `hook:chunk_sent`；`hook:level_tick_post`。也可考虑把状态写进方块状态或 `sync: true` 的 `Holder::Chunk` 附件，省掉自定义包。

**API 缺口**：无。

## common/processing（29 文件）

**注册内容**：reload 监听器 `SiMaterials`（`data/<ns>/si_materials/*.json`，S2C 同步包 `SiMaterials.Sync`）；SavedData `ScannedPrices`（`VERSION=5`）；命令 `PipeRecoveryCommand`。

**核心机制**
- 打粉能耗按 Bond 粉碎功：`Comminution.EU_PER_WORK_INDEX = 600.0/12.7`，赤铁矿（Wi 12.7）600 EU；配方写了 `processingtime` 就覆盖。`Pressing`：`STOCK_TICKS=300`、`ACCUMULATOR_ENERGY=20000`。
- UU 物质定价与复制：`ScannerPricing` 从 RecipeManager 建价格图（配方世代变化时重建），`ReplicationQueue`（`SIZE=8`、`MAX_BATCH=64`）、`UuCopyCost`（`STEP_EU=512`）、`ReplicatorNetwork`（AE2 接口后面）。
- `ProcessStatus` 状态码：RUNNING、NO_INPUT、NO_RECIPE、OUTPUT_FULL、NO_POWER、REDSTONE_OFF……

**外部模组依赖**：无直接 import（AE2 走接口）。

**对应的 Horizon API**
- 数据：`hook:add_server_reload_listeners`（每次 reload 读一次）、`hook:datapack_sync` / 自定义 S2C 包、`hook:tags_updated`。
- 配方图：`RecipesHost::recipes_of_type`、`recipe_ingredient`、`recipe_result`、`known_recipes`；`LevelRef::recipe_for`。
- 物品流体 capability：`capability:horizon:item_fluids`。
- 命令：`hook:register_commands` / `hook:run_mod_command`；SavedData → `Holder::Level` 附件。

**API 缺口**：无硬缺口（`RecipesHost` 能否枚举**所有**类型的全部配方用于价格图，阶段 3.3 确认）。

## common/recipe（113 文件）

**注册内容**
- 35 个配方类型 + 35 个序列化器（ID 相同）：`powder`、`extractor`、`condensator_repair`、`washer`、`centrifuge`、`compressor`、`canning`、`dynamic_canning`、`mix`、`block_cutter`、`metal_former_rolling|cutting|extruding`、`blast_furnace`、`molecular_transformer`、`neutron_polymerizer`、`fluid_refining`、`fermenter`、`charge_carrying`、`charge_carrying_shapeless`、`gradual_charge`、`electric_furnace`、`recycler`、`blender`、`electrolyzer`、`lathe`、`welder`、`laser_engraver`、`precision_assembler`、`vacuum_freezer`、`plasma_furnace`、`mass_fabricator`、`replicator`、`scanner`、`fusion_reactor`。
- 4 个配料类型：`fluid_cell`、`crop_seed`、`lathe_state`、`electric`。

**核心机制**
- 原版 `Recipe<I>` + `MapCodec` + `StreamCodec`，从 `data/<ns>/recipe/*.json` 读。匹配是对 `getAllRecipesFor(type)` 线性 `matches()`；`CannerRecipeCache` 按 RecipeManager 世代缓存列表。
- JSON：通用 `{ingredient, result, processingtime?(200), energyPerTick?(10)}`；打粉 `processingtime` 默认 -1（按功指数）、`energypertick`（**小写**，和通用的驼峰不同）；高炉 `duration`(2400)、`air_cost`(1)、`secondary_result`。默认 EU/t：提取 15、离心 40、切割 4、混合 15，其余 10。
- `charge_carrying*`：合成时继承电量的有序/无序合成。

**外部模组依赖**：无。

**对应的 Horizon API**
- `RecipeSerializersRegistrar::register_recipe_type`、`Registrar::register_raw_recipe_serializer`（mod 自读 JSON 的机器配方，trait `RecipeSerializer`）。
- 自定义配料：`hook:ingredient`（NeoForge `ICustomIngredient`）。
- 合成表（有序/无序）：SDK `parts/crafting_recipes.rs`；继承电量：`hook:crafting_remainder`、`ItemComponentHandler`（结果组件需在合成时写入，见缺口）。
- 配方书：`RecipeBooksRegistrar::recipe_book_type`、`MenusRegistrar::menu_recipe_book`、`hook:recipe_book_categories`。
- 查询：`RecipesHost::recipes_of_type`、`LevelRef::recipe_for`。

**API 缺口**
- `charge_carrying` 系列是**改写合成结果**的特殊合成配方（原版 `CustomRecipe`）。本次没在 `crafting_recipes.rs` 里查到“合成结果按输入动态计算”的扩展点 → 阶段 3.3 再确认，查不到就提 hook request（临时：`hook:item_crafted` 里补写电量，但合成预览会不一致）。

## common/menu（约 140 文件）

**注册内容**：菜单类型在 `registry/mio_icif_menus.java`（114）；`menu/tool/mio_icif_tool_menus.java` 再注册 5 个（`od_scanner`、`eu_meter`、`crop_analyzer`、`portable_futures_trader`、`toolbox`，物品打开）；工具包里还有 S2C `MeterHudPacket`、`MeterNetworkPacket`、`PowerReasonPacket`、`CropScannerPacket`。

**核心机制**
- 基类 `menu/base/mio_icif_base_menu`（`AbstractContainerMenu`）→ `mio_icif_machine_menu` / `mio_icif_generator_menu`。
- 数据同步：重写 `addDataSlots`，每个 int 拆成两个 16 位 `DataSlot`（`WideDataSlots`），否则能量 > 32767 在客户端溢出；机器菜单依次加：机器 `ContainerData`（默认 5 个）、`MachineBinding`（同步方块坐标）、2 个并行模式槽。
- 槽位约定：机器槽在前，玩家背包 y=84、快捷栏 y=142；升级槽画在 GUI 左侧 dock（`DOCK_SLOT_X=-21`）；例：打粉机 输入 0、电池 1、输出 2、升级 3–6（`SLOT_COUNT=7`）。shift 点击用 `SlotMoveRule`。超频滑条 `applyOverclockThrottle`。

**外部模组依赖**：无。

**对应的 Horizon API**
- `MenuPart`、`hook:menu_slot_rules`（放置规则和堆叠上限）、`MenuRef::slot_kinds` / `slot_boxes`（客户端）、`player.open_menu(host, entity)`。
- 数据槽：`BlockEntityRef::set_data_slots` / `set_data_slot`（≤256 个，值宽度待确认，Java 的“拆两个 16 位”可能不再需要）。
- 物品打开的菜单（工具菜单、交易箱带 buf）：需要确认 Horizon 是否支持“非方块实体菜单 + 打开时附带数据”（见缺口）。
- 屏幕：`hook:screen`（按方块声明屏幕）。

**API 缺口**
- **物品打开的菜单 / 带额外打开数据的菜单**：Java 用 `IMenuTypeExtension.create` + `RegistryFriendlyByteBuf`。f1bb66f 的文档只写了方块实体菜单（`open_menu(host, entity)`）和方块屏幕（`hook:screen` “for block”）。需要确认/请求“物品或纯服务端状态打开的 mod 菜单”和 open-data。临时方案：打开后用自定义 S2C 包补数据。

## common/network（44 文件）

**注册内容**：`mio_icif_Network.java` 直接注册 76 个 play 阶段包（38 C2S / 38 S2C），`GridPackets` 2 个，另由 `SuitPackets`、`ExchangePackets`、`TerminalPackets`、`TradeBoxPackets`、`CardPackets`、armory、blade、split、builder 各自注册，合计 100+。代表：C2S `machine_overclock`、`metal_former_mode`、`fluid_regulator_flow_rate`、`sorter_default_dir`、`chunk_loader_area`、`miner_filter`、`JetpackKeyStatePacket`；S2C `tile_entity_event`、`TileEntityFieldUpdatePacket`、`nuclear_explosion_animation`、`od_scanner_result`、`EnergyTerminalSyncPacket`、`LaserTowerSyncPacket`。

**核心机制**：每个包是 `CustomPacketPayload` record（`TYPE` + `StreamCodec` + `handle` 里 `enqueueWork`）；协议版本 = 模组版本，不匹配拒绝登录；全部必需（非 optional）。C2S 处理器复核 `containerId`、钳制数值；S2C 发送前查 `hasChannel`，常带距离裁剪。`mio_icif_KeyboardManager` 记客户端按键状态。

**外部模组依赖**：无。

**对应的 Horizon API**：`PayloadRegistrar::play_to_server_typed` / `play_to_client_typed` / `play_bidirectional_typed`（`encode_payload`/`decode_payload`、`PayloadReader` 有长度/深度上限）、`PayloadRegistrar::versioned`（版本协商）、`PayloadRegistrar::optional`。发送给追踪者：`hook:player_start_tracking`、`hook:chunk_watch`。按键：`KeyMappingsRegistrar::register_key_mapping` + `hook:key_mapping_pre`。

**API 缺口**：无。很多“方块实体字段同步”包（`TileEntityFieldUpdatePacket`、`tile_entity_event`）可改用菜单数据槽或 `sync: true` 附件，减少包数量。

---

## common/reactor（13 文件）

> 循环模型在 `core/runtime/reactor`（`ReactorCycle`、`SteamReactorCycle`、`FluidReactorCycle`、`FairExplosionQueue`、`NuclearBlastProfile`），方块实体在 `common/blockentity/reactor` 和 `blockentity/generator/mio_icif_nuclear_reactor_generator`。

**注册内容**
- 方块 13：`generator/block_nuclear_reactor_generator`、`generator/block_steam_reactor`、`reactor/block_reactor_chamber`、`block_steam_reactor_chamber`、`block_reactor_vessel`、`block_reactor_redstone_port`、`block_reactor_fluid_port`、`block_reactor_access_hatch`、`block_ic_tnt`、`block_reactor_nuke`、2 个冷却液注入器。
- 方块实体 8、菜单 5（`nuclear_reactor_generator_menu`、`reactor_fluid_port_menu`、`fluid_reactor_menu`、2 个注入器菜单）。
- 物品约 55（`item/reactor/mio_icif_reactors.java`，`reactor/item_reactor_*`：铀/MOX/质子燃料棒 single/dual/quad/octuple 及枯竭版、各种散热片、热交换器、冷却单元、冷凝器、隔热板、反射板、锂单元、同位素棒、`item_reactor_blackbox`、`item_reactor_config_card`）。
- 数据组件 `reactor_component_data`、`reactor_layout`；SavedData `mio_icif_reactor_incidents`（最多 64 条）；命令 `/mio_icif reactor audit`。

**核心机制**
IC2 反应堆：9×6 组件网格，列数 = 3 + 反应堆仓数（3..9）；每 20 tick 跑一次 `ReactorCycle`（燃料脉冲、组件间和外壳传热、过热熔毁，外壳上限 10000 + 隔热加成）；蒸汽反应堆的蒸汽散热片产蒸汽不产 EU。`ChamberTopology`：反应堆仓必须恰好贴一个核心。爆炸走分帧公平队列（`ExplosionWorkScheduler.MAX_STEPS_PER_TICK=4096`、`MAX_NANOS_PER_TICK=2_000_000`），地形改动按区块段延迟（`NuclearTerrainUpdates.MAX_SECTIONS_PER_TICK=16`）。`ReactorSimulation`（`CYCLES=100`、`FULL_CYCLES=20000`）是不依赖 MC 的模拟器，给手册和 JEI 用。

**外部模组依赖**：无。

**对应的 Horizon API**
- 纯 Rust：`ReactorCycle`、`ReactorSimulation`（优先移植、单测）。
- `BlockEntityPart`（`hook:block_entity_tick`）、`MenuPart`、数据槽；组件数据 `hook:component_types`。
- 爆炸：`LevelRef::explode`（`ExplosionSettings`、`ExplosionCalculator`）、`LevelRef::explosion_destroy_blocks`、`BlockPart::on_block_exploded`、`hook:can_drop_from_explosion`、`hook:explosion_start`；分帧队列由 `hook:server_tick` 驱动。
- 大范围地形改写：`WorldEditServerHost`（`hooks --all` 可见其 `structure_template`、`upgrade_block_entity_nbt`、`terrain_surface` 等方法，批量写方块接口阶段 4 再细查）。
- 核爆动画包：`PayloadRegistrar::play_to_client_typed`；SavedData → `Holder::Level` 附件；命令 `hook:register_commands`。

**API 缺口**：无确定缺口。需要验证分帧爆炸的批量方块写入在 Horizon 上的性能（性能目标，非 API）。

## common/fusion（4 文件）

**注册内容**：方块 16（`fusion/block_fusion_controller`、`central_solenoid`、`toroidal_coil`、`poloidal_coil`、`vacuum_vessel`、`viewport`、`blanket`、`divertor`、`cryostat`、`nbi_port`、`ecrh_port`、`fuel_port`、`exhaust_port`、`cryo_port`、`power_port`、`mitigation_port`）；方块实体 3（`fusion_controller`、`fusion_power_port`、`fusion_item_port`）；菜单 3；结构文件 `data/mio_icif/multiblock/fusion_tokamak.json`。

**核心机制**
零维托卡马克功率平衡（`FusionPlasma`，510 行，纯模型）：ITER 参数（V=830 m³、B=5.3 T、I_p=15 MA），Bosch-Hale ⟨σv⟩、IPB98 约束时间、轫致辐射、L/H 模、ELM、Greenwald / Troyon 极限（超限有破裂概率）；磁体维护费（`MAGNET_UPKEEP = FULL_POWER/100`）、`STARTUP_ENERGY=300_000_000`、燃耗 3%、氦灰。包层复用裂变 `ReactorCycle`，中子按列 ×0.6 衰减。`FusionStructure` 支持旋转。

**外部模组依赖**：无。

**对应的 Horizon API**：纯 Rust（`FusionPlasma`、`FusionBlanket` 可直接单测）；结构 JSON 走 `hook:add_server_reload_listeners`；端口 capability 转发到控制器：`r.block_capability`（docs 举例“forward a multiblock port to its controller”）+ `r.set_capability_proxyable`；方块实体渲染等离子体 `hook:block_entity_submit`。

**API 缺口**：无。注意随机数：Java 用可注入随机源，Rust 版需要保证 GameTest 可复现。

## common/multiblock（14 文件）

**注册内容**（在 registry）：方块约 24、方块实体约 21（GESU 5、TESU 6、大型制造机 4、油井 5、维度油井 1）、菜单 6；结构文件 `multiblock/tesu.json`。

**核心机制**
控制器为原点、世界轴、不旋转。形状：GESU / 大型制造机 3×3×3 十字 7 块；油井 3×6×3 22 块；维度油井 7×8×7 51 块；流体反应堆 5×5×5。方块放置/移除时 `notifyBlockChanged`：在已成型控制器 2 格内做全量校验，否则在 5×5×5 找控制器尝试成型。周期快速检查间隔 GESU 20、制造机 15、油井 25、维度油井 30 tick。成型状态不存盘，读档第一 tick 重新 `tryForm`。发 `MultiblockFormedEvent` / `MultiblockBrokenEvent`。

**外部模组依赖**：无。

**对应的 Horizon API**：`BlockPart` 的 `hook:on_block_state_change` 或全局 `hook:block_changed`（替代 `onPlace`/`onRemove` 通知）、`hook:block_entity_tick`（周期检查）、`hook:neighbor_changed`；端口转发 `r.block_capability`。

**API 缺口**：无。

## common/logistics（3 文件）

**注册内容**（`LogisticsRegistry`）：方块 + 物品 `pipe/block_pipe_ejector`，方块实体 `pipe_ejector`，ItemHandler + FluidHandler capability。

**核心机制**：弹射管：除正面外都能输入，1 格物品缓冲 + 1 桶流体；空时从背面 capability 拉取；每 8 tick 向前射出物品实体（16 个，速度 0.55）；每 20 tick 攒满一桶就在前方放流体源方块（下界按蒸发处理）；红石停机；tick 相位 `pos.asLong() & 7` 打散。

**外部模组依赖**：无。

**对应的 Horizon API**：`capability:horizon:items` / `capability:horizon:fluids`（`level.capability(...)`、`move_resources`）、`LevelRef::spawn_item_with_motion`、`LevelRef::pickup_fluid` / 放置流体方块、`BlockPart` 红石读取（SDK 有 `signal_reader` 测试夹具）、`hook:block_entity_tick`。

**API 缺口**：`FluidType.isVaporizedOnPlacement`（维度是否蒸发水）未查到对应读取方法，待确认；临时用维度属性 `ultrawarm` 判断。

## common/exchange（73 文件，最大的逻辑包）

**注册内容**
- 方块 4（`producer/block_future_elc`、`block_trade_terminal`、`block_trade_box`、`block_trade_box_advanced`）、方块实体 3、菜单 5（含物品打开的 `portable_futures_trader`）。
- 物品 4（`normal/item_coin`、`item_portable_futures_trader`、`item_id_card`、`item_trade_box_upgrade`）；数据组件 `id_card`；村民 POI `future_elc_poi` + 职业 `future_trader`。
- 网络包 12（4 组 × Request/Action C2S + View S2C）；SavedData `mio_icif_exchange`（`ExchangeData`，823 行）；命令 `/mio_icif market …`、`/mio_icif bounty`；数据目录 `data/mio_icif/si_exchange/{bounties,rewards,commodities}/`。

**核心机制**
服务器级经济：金币 + UU 物质两种货币。每个商品一个限价订单簿（托管、自成交保护，手续费 `COMMISSION_FEE=0.02` 销毁）；国库只卖从玩家收来的货 + 少量每日进口；另有委托、玩家挂牌、悬赏、债券基金、商店、财富排行、邮箱。所有集合有上限（`MAX_ORDERS_PER_PLAYER=32`、`MAX_QUANTITY=100000`）。`ServerTickEvent.Post` 每 200 tick 补货并推动市场日。硬币堆叠上限 9999（依赖 mixin）。

**外部模组依赖**：无。

**对应的 Horizon API**
- 纯 Rust：订单簿、结算、估值（可单测）。
- 状态：`Holder::Level` 附件（主世界）或 `ConfigServerHost::world_data_files`（存档内 mod 文件）。
- `hook:server_tick`、`hook:player_logged_in` / `hook:player_logged_out`、`hook:server_starting`；包 `PayloadRegistrar`；物品容器读写 `capability:horizon:item_items`；数据 `hook:add_server_reload_listeners`；村民 `hook:register_villager_professions`、`hook:extend_poi_types`；统计 `parts/custom_stats.rs`。

**API 缺口**
- **堆叠上限 > 99**：硬币 9999 堆叠（Java 靠 4 个 mixin 放宽 codec 和槽位）。Horizon `ResourceHandler::set_max_stack_size` 明确只接受 1..=99，物品 `max_stack_size` 也按原版范围 → hook request；临时方案：硬币改为账户余额 + 面额物品，**但会改变玩家可见行为，需要用户决定**。
- **新建 POI 类型**：只查到 `hook:extend_poi_types`（给已有 POI 加方块）和 `hook:register_villager_professions`；新 POI `future_elc_poi` 能否在职业声明里一并定义，待确认。
- SavedData 文件名兼容（同 core/runtime）。

## common/builder（21 文件）

**注册内容**（`BuilderRegistry`）：方块 + 物品 3（`producer/block_blueprint_builder`、`block_material_interface`、`block_infinite_material_interface`）、方块实体 3、菜单 1（`blueprint_builder`）、EU + ItemHandler capability；网络包约 8（上传分块 Begin/Piece/Status、Plan Request/Part、Action、Adjust、Structure）。

**核心机制**：蓝图来源：游戏目录 `schematics/` 的 `.nbt`/`.litematic`、Create 蓝图物品（只读文件）、玩家分块上传（每块 24 KB，文件上限 256 MB）。4 架虚拟无人机（服务端模拟、存盘，客户端插值），从 16 格内材料接口取料，每次 8 个，每放一块 40 EU（`CAPACITY=200000`、`MAX_RECEIVE=512`）。永不破坏方块；以属主 FakePlayer 触发放置事件，被取消就跳过。可选 RTS Building 联动。

**外部模组依赖**：无编译依赖；按字符串检测 `rtsbuilding`、读 Create 蓝图文件格式。

**对应的 Horizon API**：`PlayersServerHost::fake_player`、`PlayerRef::place_block`、`hook:entity_place`（尊重保护）；`WorldEditServerHost::structure_template`；文件 `ConfigHost::data_files`、`ConfigServerHost::world_data_files`（`ConfigFiles::read/list`）；包 `PayloadRegistrar`（`PayloadReader::bytes` 有长度上限）；邻居 capability `level.capability`。

**API 缺口**
- **读取游戏目录 `schematics/`**：Horizon 的文件访问限定在 mod 自己的 config / data 根目录（`ConfigPath::owned_by`），读不到 `.minecraft/schematics/` 和 Create 的蓝图目录 → hook request（只读共享目录），临时方案：让玩家把文件放到 `config/mio_icif/schematics/` 或用上传功能。
- `.litematic` 解析是纯 Rust，无缺口。

## common/split（2 文件）

**注册内容**：S2C 包 2（`entity_split`：切割平面 + 实体 id 列表，`MAX=32`；`entity_shatter`：实体 id + 颜色）。

**核心机制**：纯视觉，SlashBlade 联动刀发出；客户端在 `client/split` 把实体模型沿平面切开或碎成发光块。

**外部模组依赖**：间接依赖 SlashBlade（发送方在 `compat/slashblade`）。

**对应的 Horizon API**：`PayloadRegistrar::play_to_client_typed`；客户端绘制 `hook:render_level_stage`、`hook:render_living_pre`（隐藏本体）。

**API 缺口**：随 SlashBlade 联动一起跳过（Horizon 无 SlashBlade）。

## common/area（3 文件）

**注册内容**：无（包 `AreaPreviewPacket` 在 network）；12 个方块实体实现 `WorkAreaProvider`（矿机、泵、收割机、地形机、特斯拉、激光塔、区块加载器……）。

**核心机制**：记住玩家最后右键的工作范围方块；GUI 按钮请求时校验容器仍开、距离 ≤12 格，再发预览框（`DEFAULT_TICKS=600`）；扫描仪空中使用时列 32 格内已加载方块实体的范围。

**外部模组依赖**：无。

**对应的 Horizon API**：`hook:right_click_block`、`hook:player_logged_out`、`PayloadRegistrar`；客户端框线 `hook:render_level_stage`。

**API 缺口**：无。

## common/fcs（9 文件，纯数学）

**注册内容**：无。

**核心机制**：火控：目标跟踪（三步均值 + IMM 转弯检测，`TURN_WINDOW=6`）、比例导引（`NAV=4.0`）、拦截解算（`MAX_TICKS=240`）、航位推算、生物攻击计时、来袭弹预警（`HORIZON=40`）、目标排序。不 import 任何 MC 类。使用方是 `suit/` 和 `client/suit/`。

**外部模组依赖**：无。

**对应的 Horizon API**：不需要，纯 Rust 搬运并单测。

**API 缺口**：无。

## common/tuning（2 文件）

**注册内容**：reload 监听器 `SiTuning`，读 `data/<ns>/si_tuning/*.json`（内置 `ov_scanner`、`od_scanner`、`miner`、`teleporter`、`armory`）。

**核心机制**：每个数值句柄带默认/最小/最大，越界钳制、非数字用默认、未知 key 警告；reload 时整体替换不可变 map；只在服务端。GameTest `Round36GameTests` 检查代码默认值和 json 一致。

**外部模组依赖**：无。

**对应的 Horizon API**：`hook:add_server_reload_listeners`（AGENTS.md 规定：数据只在 reload 钩子里读）。

**API 缺口**：无。

## common/future（21 文件）

**注册内容**：S2C 包 `future_commodities`；SavedData `mio_icif_future_market`；reload 监听器读 `data/<ns>/si_futures/*.json`（wood、agriculture、food、industrial、machines、mineral）和 `si_exchange/commodities/`。

**核心机制**：每个市场日（跟随主世界日数）无事件商品有 20% 概率获得价格事件（10 种：趋势、波动、泡沫、崩盘反弹、稳定）；否则随机游走并向基准回归（15%）。价格夹在配置倍数内；商品可要求进度解锁。由 `Bounties.onServerTick` 每 200 tick 推进。

**外部模组依赖**：无。

**对应的 Horizon API**：`hook:add_server_reload_listeners`、`hook:datapack_sync`（对应 `OnDatapackSyncEvent`）、`hook:player_advancement_done`（对应 `AdvancementEarnEvent`）、`hook:server_tick`、`PayloadRegistrar`、`Holder::Level` 附件；配置 `hook:register_configs`。

**API 缺口**：SavedData 文件名兼容（同 core/runtime）。

## common/service（11 文件）

**注册内容**：无游戏对象；实现 `core/api` 的 `IBlockAPI`、`IItemAPI`、`IFluidAPI`、`IRecipeAPI`、`IMioIcifRegistries`、`IRubberTreeAPI`、`IRecipeRegistrationAPI`。

**核心机制**：注册表 API 对 `mio_icif` 方块/物品/流体做不可变快照；配方 API 按 RecipeManager 世代缓存（首匹配缓存上限 4096）；`MultiblockBridge` 适配外部校验器。

**外部模组依赖**：无。

**对应的 Horizon API**：`KeysHost::entity_type_keys` 等注册表查询、`RecipesHost::recipes_of_type`、`hook:tags_updated` / reload 钩子用于失效缓存。

**API 缺口**：同 core/api“附属 API 的跨模组暴露”待确认。

---

## common/item（约 193 文件）

**注册内容**（`DeferredRegister.createItems`，分散在多个注册类）
- 工具 43（`tools/mio_icif_items_tools.java`）：`item_tool_bronze_pickaxe`、`item_tool_iron_driller`、`item_tool_iridium_driller`、`item_tool_nanosaber`、`item_tool_quantum_sword`、`item_tool_nano_bow`、`item_tool_electric_rifle`、`item_tool_rocket_launcher`、`item_tool_wrench_elc`、`item_tool_meter`。
- 护甲 30（`armor/mio_icif_items_armors.java`）：`armor/item_armor_nano_helmet`、`item_armor_quantum_chestplate`、`item_armor_jetpack_electric`、`item_armor_advanced_jetpack`、`item_armor_lappack`、`item_armor_hazmat_*`、`item_soundproof_earmuffs`；装甲材料 5 种（`nano`、`quantum`、`heavy_quantum`、`advanced_quantum`、`utility`）。
- 电池约 15（`normal/`）：`item_bat_lev0`（1 万 EU）、`item_advbat_lev0`（10 万）、`item_crystal_lev0`（100 万）、`item_lapotron_crystal_lev0`（1000 万）、`item_super_lapotron_crystal`（1 亿）、`item_lithium_battery`、`item_thorium_battery`。
- 升级 10（`upgrade/`）：`overclocker_upgrade`、`energy_storage_upgrade`、`transformer_upgrade`、`ejector_upgrade`、`pulling_upgrade`、`fluid_ejector_upgrade`、`fluid_pulling_upgrade`、`redstone_inv_upgrade`、`thermal_retention_upgrade`、`wireless_upgrade`。
- 反应堆约 55（见 reactor）、资源、单元（含动态单元）、环境模板 9、车床坯料、转子、种子（`normal/item_crop_seed` + 6 个 `crop/*_rich_seed`）、食物、创造模式物品栏（`mio_icif_creativeTabs`）。

**核心机制**
电量存在数据组件 `battery_energy{energy,maxEnergy}`（旧存档 `CUSTOM_DATA.energy` 自动迁移）。工具取电前先从身上能量背包抽电（`EnergyPackCharging.pullFromArmor`）；充电速率按等级 100/128/512/2048/8192 EU/t。所有 `IBatteryItem` 挂 `EnergyStorage.ITEM`（`BatteryFeCapability`），单元挂 `FluidHandler.ITEM`。常量例：喷气背包 `JETPACK_MAX_ENERGY=30000`、`ENERGY_PER_TICK=2`；量子胸甲 `MAX_ENERGY=10_000_000`、`FLIGHT_COST=8`；纳米剑 `NANOSABER_MAX_ENERGY=160000`、`ENERGY_PER_USE=100`。大堆叠物品（`LargeStack*`）。

**外部模组依赖**：无直接 import；Curios 背部槽走反射（`armor/ArmorFeatureSlots.CuriosBridge`）。

**对应的 Horizon API**
- `hook:items` / 数据驱动物品；`ItemPart`（`hook:inventory_tick`、`hook:damage_item`、`hook:should_cause_reequip_animation`、`hook:get_equip_sound`、`hook:item_decorations`、`hook:tooltip_component`、`hook:arrow_nock`）。
- 组件：`hook:component_types`、`ItemComponentHandler`、`hook:modify_default_components`；属性 `hook:item_attribute_modifier`。
- 能量 / 流体：`capability:horizon:item_energy`、`capability:horizon:item_fluids`（`ItemComponentFluidTank`）；自定义 `ItemCapabilityKey`（`eu_storage_item`、`electric_item`……）。
- 护甲：装备组件为数据驱动（26.3 没有 ArmorMaterial 注册表）；`hook:on_equip`、`hook:living_equipment_change`；创造物品栏 `hook:build_creative_mode_tab_contents`。

**API 缺口**
- 大堆叠（> 99）同 exchange。
- 电量组件是 compound `{energy,maxEnergy}`（long），`ItemComponentEnergy` 只支持 int 组件 → 自写 `EnergyHandler` 实现即可，不算 hook 缺口。

## common/armory（约 109 文件）

**注册内容**（`ArmoryRegistry`）：方块 5（`producer/block_armory`、`block_armor_showcase`、`block_armory_hangar`、`block_armory_hangar_deck`、`block_armory_hangar_post`）、物品 `normal/item_armory_remote`（旧 ID `normal/item_armory_connector` alias 到 air）、方块实体 3、菜单 `armory_menu`、实体 2（`armory_piece` 0.6×0.6 noSummon；`wingman` 0.6×1.8，继承 `Mob`，带属性）、粒子 3（`armory_thrust`、`armory_core`、`armory_trail`）、玩家附件 `armory_origin`（copyOnDeath）、数据组件 `armory_link`、`armory_target`(GlobalPos)；SavedData `WingmanRoster`、`WingmanSorties`；网络包约 7。

**核心机制**：军械库收存整套装备并“飞”给主人（`ArmoryPieceEntity` 飞行后穿上，排除 `mio_icif:armory_blacklist` 标签）。Wingman 是装备变成的无人机僚机：AI、编队、救援、修理（约 60 个类）。军械库暴露 EU + ItemHandler；`ArmoryMana` 反射对接 Botania mana。常量 `ArmoryRules.BASE_CAPACITY=1_000_000`。

**外部模组依赖**：SlashBlade（反射）、Botania（反射）、Curios（遥控器饰品槽）、GeckoLib（客户端可选 `GeckoWingman`）。

**对应的 Horizon API**
- 实体：`data/mio_icif/horizon/entity_type/<name>.json`（以原版类型为模板，docs `how-to/content-mods.md`）、`GeneralTypesRegistrar::declare_general_entity`、`EntityPart`（`hook:general_entity_tick`）、`EntityAttributesRegistrar::declare_entity_attributes`、`MobRef::move_to_path`、`MobRef::set_brain_target`、`hook:entity_tick_pre/post`。
- 附件 `AttachmentType` + `Holder::Player`（copy_on_death 策略）；粒子 `ParticlesRegistrar::particle_key`、`hook:register_particle_providers`；包 `PayloadRegistrar`；渲染 `hook:register_entity_renderers`。

**API 缺口**
- **完全自定义 AI 的生物类型**：Horizon 的模组实体以原版类型为模板；Wingman 的复杂 AI（编队、导航、战术）能否用 `EntityPart` + `MobRef` 寻路完全复现，需要原型验证。若不行，记 hook request（自定义 Mob goal / brain）。
- Botania、SlashBlade 联动跳过。注册 alias（同 registry）。

## common/suit（约 81 文件）

**注册内容**（`SuitRegistry`）：方块 `producer/block_quantum_modification_station`、方块实体、菜单；模块物品约 33 种 `module/item_module_<id>`（部分有 `_mk2`，如 `ore_scanner`、`entity_esp`、`deflector`、`myofiber`、`emp_emitter`、`optical_camo`、`phase_jump_drive`、`compute_core`）；`module/item_nano_lattice_densifier`、`item_quantum_bay_expander`、`item_living_nano_lining`、框架核心 2；状态效果 `emp_stun`；玩家附件 `nano_core`、`quantum_core`、`wingman_command`（copyOnDeath）；配方序列化器 `legacy_armor_conversion`；数据组件 `suit_*` 9 个；包 `SuitPackets` 6–7。

**核心机制**：动力装甲模块系统。改装台给纳米/量子护甲装模块，结果写进 `suit_modules`、`suit_mk2`、`suit_bays` 等组件。纳米套：储备、热量（`HEAT_CAP=100`）、爆发技能（EMP、光学迷彩、冲刺 `DASH_TICKS=6`）；量子套：相干度、闪现、相位、力场、时间膨胀、齐射，模块两两组合触发协同（`QuantumSynergy`）。

**外部模组依赖**：GeckoLib（仅客户端 `SuitKeyframes`，`isLoaded` 保护）。

**对应的 Horizon API**：组件 `hook:component_types`；附件 `Holder::Player`；`hook:player_tick_pre/post`、`hook:living_damage_pre`、`hook:entity_invulnerability_check`；效果 `hook:apply_effect_tick`、`hook:mob_effect_applicable`；按键 `KeyMappingsRegistrar::register_key_mapping` + C2S 包；`LivingRef::random_teleport`、属性修饰 `LivingRef::add_attribute_modifier`；配方序列化 `register_raw_recipe_serializer`。

**API 缺口**：无确定缺口（时间膨胀、相位这类效果的具体实现要到阶段 4 逐个对照 hook）。

## common/flight（2 文件）

**注册内容**：S2C 包 `jetpack_thrust`。

**核心机制**：只同步喷气背包推进音效状态（油门档 bit0-3，音效档 bit4-7），状态变化才发给追踪者（`GRACE_TICKS=2`）。飞行逻辑在 `core/prefab/flight/JetpackFlightController`。

**外部模组依赖**：无。

**对应的 Horizon API**：`hook:server_tick`、`hook:player_start_tracking`、`PayloadRegistrar::play_to_client_typed`；飞行 `PlayerRef::may_fly`、`hook:player_toggle_flight`、`hook:player_flyable_fall`；循环音效 `SoundPlay::looping`。

**API 缺口**：无。

## common/crop（53 文件）

**注册内容**：物种约 42 个 `Plant*` 类，注册进 `core/runtime/crop/PlantRegistry`（非 MC 注册表，由 `event/CropRegistryEvent` 在 common setup 注册）；种子物品在 item 包；方块 `crop/stick`、`stick_upgraded`、`weed`、6 个富集作物。

**核心机制**：IC2 作物：种子数据在 `CUSTOM_DATA` NBT：`PlantModId`、`PlantId`、`GrowthSpeed`/`Yield`/`Resilience`（0–31）、`ScanLevel`（0–4）（`core/runtime/processing/CropSeedData`）；每物种 `PlantStats`（6 值）和生长条件（金属作物末阶段需下方 `c:ores/<metal>`，花需光照 ≥12……）。杂交、除草、洗涤、诊断。

**外部模组依赖**：无（Ender IO 农场联动在 integration）。

**对应的 Horizon API**：`BlockPart`（随机刻、`hook:can_survive_v2`、`hook:can_sustain_plant_v2`、`hook:use_item_on`）、`BlockStates::matches` + 标签查询、`ItemComponentHandler`（`minecraft:custom_data`）、`hook:block_entity_tick`。

**API 缺口**：无（`CUSTOM_DATA` 键名原样保留即可兼容存档）。

## common/entity（13 文件）

**注册内容**：实体 12：`laser_bullet`、`plasma_bullet`、`energy_bullet`、`nano_energy_arrow`、`rocket_entity`、`ic_tnt_primed`、`nuke_primed`、`electric_boat`、`rubber_boat`、`carbon_boat`、`dynamite_entity`、`sticky_dynamite_entity`；村民 POI `future_elc_poi`、职业 `future_trader`；对应物品 `normal/entity_*_boat`、`normal/item_dynamite`、`item_sticky_dynamite`、`item_remote`。

**核心机制**：子弹关闭速度同步，速度随生成包发送；核弹实体内含 9 槽，引信 600 tick；炸药引信 50、威力 3.0（粘性 2.0）；电动船每 tick 耗 1 EU、极速 0.7。

**外部模组依赖**：无。

**对应的 Horizon API**：`data/mio_icif/horizon/entity_type/*.json`（模板：`minecraft:snowball` 类投射物、原版船、TNT）、`host.spawn_projectile_from_rotation`、`EntityRef::set_fuse`、`EntityRef::detonate`、`hook:general_entity_tick`、`hook:vehicle_moved`、`hook:tnt_primed`；村民 `hook:register_villager_professions`。

**API 缺口**
- **自定义投射物 / 船物理**：模板实体只能“像雪球一样飞”“像原版船一样开”。命中效果可用 `hook:projectile_impact`（NeoForge `ProjectileImpactEvent`）处理；但子弹的飞行参数（无重力、速度不同步）和电动船耗 EU 加速，需要能改投射物/载具运动，阶段 4 原型验证，缺就提 hook request。
- 新 POI 类型（同 exchange）。

## common/world（7 文件）

**注册内容**：Java 端只注册 foliage placer `rubber_tree`、tree decorator `rubber_wood`；其余 JSON：`worldgen/configured_feature` 13、`placed_feature` 25（含 `_twilight_forest`）、`neoforge/biome_modifier` 27。

**核心机制**：矿石用原版 `minecraft:ore`（例 `uran_ore` size 8、每区块 3 次、Y 5–64）；橡胶树用自定义树叶放置器 + 树干装饰器（生成带树脂孔的橡胶木）。

**外部模组依赖**：无（暮光森林只是数据层 biome modifier）。

**对应的 Horizon API**：worldgen JSON（数据搬运，阶段 1.1）；biome modifier 数据或 `BiomeModifiersRegistrar::declare_biome_modifier`；`hook:on_tree_grow`、`hook:alter_ground`、`hook:block_grow_feature`。

**API 缺口**
- **自定义 `FoliagePlacerType` / `TreeDecoratorType`**：`hooks --all foliage`、`tree_decorator` 无结果 → hook request。临时方案：用原版 placer（如 `blob_foliage_placer`）+ 生成后由 `hook:block_grow_feature` 或区块生成后处理补树脂孔；外形会和 Java 版不同，需记录差异。
- ~~NeoForge 格式的 `neoforge/biome_modifier/*.json` 需按 Horizon 格式转换（阶段 1.1 carry 处理）。~~ 1.1 更正：不用转换。Horizon 直接读 `data/<ns>/neoforge/biome_modifier/` 的 NeoForge 格式（horizon `docs/modding/src/how-to/content-mods.md` 998 行），27 个文件已原样搬入（`docs/carry.md` 2.2）。没进游戏验证过。

## common/effect（2 文件）

**注册内容**：状态效果 `radiation`（HARMFUL，0x39FF14）；`emp_stun` 在 suit。

**核心机制**：每 `25 >> amplifier` tick 造成 1 点魔法伤害；防辐射装备完全免疫；纳米毒素过滤模块过滤 60%。

**外部模组依赖**：无。

**对应的 Horizon API**：效果数据驱动（manifest `registries`：“mob effects from the mod's `data/`”）+ `hook:apply_effect_tick`、`hook:should_apply_effect_tick_this_tick`、`hook:mob_effect_applicable`。

**API 缺口**：无。

## common/advancement（3 文件）

**注册内容**：无自定义 trigger；附件 `clean_generator_owner`（方块实体上的 UUID）；SavedData `mio_icif_clean_energy`；进度 JSON 100+（`data/mio_icif/advancement/`，大多用 `minecraft:impossible`，代码授予）。

**核心机制**：`SiAdvancements.grant(player, path, criterion)`（排除 FakePlayer）；事件触发：盾挡弹射物 → `shield`；戴量子头盔饿死/淹死 → `forgot_charge`；超频量子剑击杀 → `know_nothing`；清洁能源累计 > `Integer.MAX_VALUE` EU → `clean_ambassador`。

**外部模组依赖**：无。

**对应的 Horizon API**：`PlayerRef::trigger_criterion`、`AdvancementsServerHost::advancement`、`hook:living_shield_block`、`hook:living_death`、`hook:player_died`、`hook:mob_killed`、`hook:entity_place`、`hook:player_logged_in`；附件 `Holder::BlockEntity`。

**API 缺口**：无（需确认 `trigger_criterion` 能直接授予 `impossible` 条件）。

## common/command（11 文件）

**注册内容**：根 `/mio_icif`：`toggle <slot> <feature>`、`perf`、`grid`、`chunkloaders …`、`reactor audit`、`market audit|simulate|arbitrage|calibrate|ledger|day repair|wealth|bonds|fund`、`bounty …`、`uu scanner price|forget`、`pipe …`（processing）。参数：`BlockPosArgument`、`ResourceLocationArgument`、`StringArgumentType`。

**核心机制**：运维、调试、经济命令，不涉及核心玩法。

**外部模组依赖**：无。

**对应的 Horizon API**：`hook:register_commands`、`hook:run_mod_command`、类型 `Command`；参数类型 SDK `parts/command_arguments.rs`；权限等级由命令节点声明。

**API 缺口**：无。

## common/particle（1 文件）

**注册内容**：粒子 4：`nuclear_smoke_dark`、`nuclear_smoke_medium`、`nuclear_smoke_light`、`nuclear_glow`（armory 另有 3）。

**核心机制**：核爆蘑菇云视觉；provider 在 client。

**外部模组依赖**：无。

**对应的 Horizon API**：`ParticlesRegistrar::particle_key`、`hook:register_particle_providers`（trait `ParticleProvider`）、`hook:register_particle_groups`、`LevelRef::send_particles` / `ParticleOptions::simple`。

**API 缺口**：无。

## common/guide（1 文件）

**注册内容**：无；查找 `guideme:guide` 物品生成指向 `mio_icif:manual` 的手册并加进创造栏。

**核心机制**：GuideME 可选依赖，手册页在 `assets/mio_icif/guides/mio_icif/manual/`（英、中、日）；`client/guide/GuideMeIntegration` 提供 `<ReactorSimulator>`、`<SiStructure>`、`<SiStructureInfo>` 自定义标签。

**外部模组依赖**：GuideME（零编译引用，`isLoaded` 判断）。

**对应的 Horizon API**：horizon `docs/modpacks.md` 说 GuideME/Patchouli 会变成“guide-book reader”，但 SDK f1bb66f 里 `hooks --all guide`、`book` 都查不到手册阅读器 API；`docs/modding/src/how-to/client/living-scenes.md` 提到 GuideME 式“living scene”（可用于结构预览）。

**API 缺口**
- **手册阅读器**：f1bb66f 无对应 API → 先跳过（AGENTS.md：没有对应功能的先跳过），手册 Markdown 原样搬运保留；`<ReactorSimulator>` 等自定义标签需要阅读器支持自定义组件。

---

## common/client（约 500 文件，阶段 5）

**注册内容**
- 屏幕约 120（`screen/mio_icif_screens.java` 约 98 个 `event.register` + 20 个辅助调用；Builder、Armory、量子改装台各 1）。
- 方块实体渲染器 16 个固定（核聚变等离子体、分子重组仪、树脂收集器、风/水转子、无线节点、TESU 中继、矿机井架、高级矿机、2 个激光塔、军械库 3、Builder、改装台）+ `machine/MachinePartAnimator` 循环注册的一批。
- 实体渲染器 15；按键 15（类别 `key.category.mio_icif`：`jetpack_mode`、`tool_toggle` G、`boost`、`armor_features` 左 Alt、`safety` 右 Alt、`fcs_hud`、`hud_layout`、`hud_detail`、`command_wheel` X、`tactical_map`、`pilot`、`nano_burst_primary` V、`nano_burst_secondary` B、`core_burst`、`piece_call`）。
- GUI 层 21（命令轮盘、量子/纳米 HUD、FCS、护盾、电压 HUD、作物扫描 HUD……），外加多处 `RenderGuiEvent.Post` 直接画。
- 粒子 provider 7；物品属性 `energy_level`、`written`、`ring_energy_value`、`nanosaber_active`、`quantum_sword_hyper`、`cell_type`、`blocking`、`pull/pulling`；客户端扩展：18 种流体贴图、14 件烘焙盔甲、9 把枪姿势、车床坯料 BEWLR；颜色处理（线缆、管道、橡胶叶、动态单元）。
- 模型加载器 `mio_icif:connected`、`mio_icif:steam_tunnel_shell`；`ModifyBakingResult`（作物、伪装、状态灯）；着色器 `event_horizon`、`blade_hole`、`nano_refract`、`nano_haze`；后处理链 `shaders/post/phase_warp.json`；渲染缓冲 `SUIT_ARMOR_GLINT`、`XRAY_FILL`；tooltip 组件、物品装饰；循环音效实例 6 种；客户端配置 `FcsClientConfig`。

**核心机制**：GUI 是自写绘制库（基类 `mio_icif_screen` 继承 `AbstractContainerScreen`，`VanillaFrame` 面板 + `SiGuiTheme` 配色，`MachineArt`/`PlantMimic` 像素画、`DspUi` 仪表、`ConsoleUi` 按钮、`GuiInk` 自动选字色）。HUD 多数服务于套装/军械库（`FcsDraw`、`PixelCanvas`）。世界特效走 `RenderLevelStageEvent`，镜头震动走 `ComputeCameraAngles`。GeckoLib 只做可选关键帧驱动（压平骨骼套到原版玩家模型）。Ponder 4 个场景。

**外部模组依赖**：JEI（22 个固定分类 + 每台机器的转换分类、子类型解释器、转移处理器）、EMI（完整复刻 JEI 页面）、GeckoLib、GuideME、Ponder、SlashBlade、Iris（反射）、Curios / Botania（只做 `isLoaded`）。

**对应的 Horizon API**
- 屏幕：`hook:screen`、`hook:screen_render_background/foreground/pre/post`、`hook:screen_room`、`hook:screen_mouse_button_pressed_pre`、`hook:screen_key_pressed_pre`、`hook:screen_exclusion_areas`；绘制 `native_fill`/`native_sprite`/`native_text`（见 hook 说明）。
- HUD：`hook:register_gui_layers`、`hook:gui_render_post`。世界绘制：`hook:render_level_stage`、`hook:world_drawn`、`hook:submit_custom_geometry`、`WorldDrawContext::pipeline_quads`。
- 方块实体 / 实体渲染：`hook:block_entity_submit`（`BlockEntityDrawContext::terrain_model/item/fluid_box/text`）、`hook:register_entity_renderers`、`hook:register_layer_definitions`、`hook:register_entity_layers`、`hook:render_living_pre`、`hook:render_player_pre/post`、`hook:render_hand`。
- 按键：`KeyMappingsRegistrar::register_key_mapping`、`hook:key_mapping_pre`、`hook:interaction_key_mapping_triggered`、`hook:movement_input`。
- 相机：`hook:camera_shake`、`hook:camera_pose`、`hook:camera_roll`、`hook:compute_fov_modifier`。
- 模型：`hook:register_model_loaders`、`hook:bake_model_loader`、`hook:model_baking_completed`、`hook:register_block_state_models`、`hook:register_range_select_item_model_property`、`hook:register_block_tint_sources`、`hook:register_item_tint_sources`、`hook:register_fluid_models`。
- 着色器：`hook:register_render_pipelines`（`RenderPipeline`）、`hook:shader_params`、`hook:register_entity_spectator_shaders`。
- 粒子 `hook:register_particle_providers`；音效 `SoundPlay::looping`、`SoundRef::fade/stop`、`hook:play_sound`；tooltip `hook:tooltip_component`、`hook:tooltip_component_draw`、`hook:item_tooltip`；装饰 `hook:item_decorations`；动画 `hook:register_json_animation_types`、`KeyframeAnimation`、`AnimationState`；姿势 `hook:get_arm_pose`、`hook:arm_pose_transform`、`hook:use_animation`。
- 资源重载 `hook:add_client_reload_listeners`、`hook:client_resources_reloaded`；客户端 tick / 设置 `hook:setting_changed`；结构预览 `DrawContext::draw_scene`（living scenes）。
- 配方查看：Horizon 自带配方查看器（`MenuPart::menu_transfer` 即 JEI `IRecipeTransferHandler` 的对应）、`hook:recipe_book_categories`（自定义配方类型的分类和显示）。

**API 缺口**
- **全屏后处理链**（`phase_warp` PostChain、`BladeScreen` PostChain）：只查到旁观实体用的 `register_entity_spectator_shaders`，没有任意时机启用 post effect 的 API → hook request；临时跳过视觉效果。
- **自定义 RenderType / 渲染缓冲**（`SUIT_ARMOR_GLINT` 128×128 专用附魔光、`XRAY_FILL`）：只有 `register_render_pipelines`，盔甲层光效替换未查到 → 待确认，可能需 hook request。
- **整身姿势改写**（`HumanoidModel.setupAnim` 前后注入：机动飞行姿势、套装关键帧）：只查到手臂姿势 `get_arm_pose`/`arm_pose_transform` → hook request（玩家模型 setupAnim）。
- **烘焙结果改写**（`ModelEvent.ModifyBakingResult`：作物、伪装、状态灯模型）：查到 `model_baking_completed`（只通知），未查到替换已烘焙模型 → 用 `register_model_loaders` 重做或提 hook request。
- **Jade / TOP 信息条**：f1bb66f 无“准星信息提供器”API（`hooks --all jade` 无结果）→ 跳过或改用 `register_gui_layers` 自画。
- **Ponder 场景、GuideME 手册**：无对应 → 跳过（`draw_scene` 可做静态结构预览）。
- **GeckoLib 动画**：Horizon 有原版 `KeyframeAnimation` 格式和 `register_json_animation_types`；GeckoLib 的 `.animation.json` 需要转换器或自定义动画类型，阶段 5 评估。
- **进度界面彩蛋 / 未完成提示**（两个客户端 mixin）：无对应 hook，低优先级，跳过。

## common/integration（33 文件）

**注册内容**：Jade 插件（8 个 provider：EU、KU、HU、双流体、蒸汽隧道、反应堆状态、矿机、Wingman）；Curios 饰品 5（`item_trinket_fire_proof_necklace`、`item_trinket_energy_crystal_belt`、`item_trinket_lapotron_crystal_belt`、`item_trinket_life_support_ring`、`item_trinket_flight_ring`，**只在装了 Curios 时注册**）；AE2 9 文件、MI 2、GT 1、Ender IO 农场 1。

**核心机制**：所有外部能量走 core 的 `EnergyCompatibility` SPI：`findEuStorage` 先 MI 后 GT；`findNetworkSink` 找 AE2；`pushDirect` 先 GT（按机器输入电压、整安培），失败用 FE。AE2：`EU_TO_AE_RATIO=2.0`、复制机作为 ME 网络合成提供者（`Ae2Replicator` 实现 `ICraftingProvider`）、AE2 存储元件可放进结算槽。MI / GT 全部反射调用。

**外部模组依赖**：AE2（`appeng`，编译依赖 + mixin）、Modern Industrialization（反射）、GregTech Modern（反射）、Curios、Jade、Ender IO。

**对应的 Horizon API**
- Curios 饰品 → Horizon 的“mod 自有装备槽”：`hook:mod_slot_changed` / `hook:mod_slot_will_change`、`ModSlotsServerHost`、`ItemsRegistrar::place_provider`（`ItemPlace::Mod`）。
- 外部能量 → 统一走 `capability:horizon:energy`（FE）；别的 Horizon 模组的 EU 接口出现后用 `macro:if_installed` 接。
- Jade → 无（见 client 缺口）。

**API 缺口**
- **AE2 / MI / GTM / Ender IO**：Horizon 上没有这些模组 → 整体跳过（PORTING.md 阶段 6），等有对应 Horizon 模组再做。
- **Curios 饰品存档兼容**：Java 版这 5 个物品只在装 Curios 时存在；Horizon 版可以无条件注册（ID 保持不变即可），但槽位里的物品存档位置不同（Curios 自己的存储）→ 旧存档饰品槽内容无法迁移，记为已知差异。

## common/compat（10 文件，只有 `slashblade/`）

**注册内容**：往 SlashBlade 的注册表加 ComboState、SlashArts、SpecialEffect；三把联动刀（`SiNanoBlade`、`SiQuantumBlade`、`SiSingularityBlade`）。

**核心机制**：`SiSlashBlade` 入口不直接引用 SlashBlade 类型，装了才加载 Server/Client；剑技时序 `SiArtClock`、被动 `SiBladePassives`、Player Animator 动作。

**外部模组依赖**：SlashBlade: Resharped（`mods.flammpfeil.slashblade`）、playeranimator。

**对应的 Horizon API**：无对应模组。

**API 缺口**：整体跳过（Horizon 无 SlashBlade）。`blade_core` 数据组件仍要注册，保证旧存档物品组件不丢。

## common/mixin（19 文件：18 mixin + 1 plugin）

**注册内容**：`mio_icif.mixins.json`（通用 9、客户端 8）、`mio_icif.compat.mixins.json`（可选 2，`CompatMixinPlugin` 按是否装 ae2/slashblade 决定）。

| Mixin（目标） | 作用 | Horizon 对应 | 状态 |
|---|---|---|---|
| `ItemStackMaxStackMixin`（`ItemStack` codec） | 数量范围放宽到 1–9999 | 无（`set_max_stack_size` 只接受 1..=99） | **缺口** |
| `DataComponentMaxStackMixin`（`DataComponents`） | `max_stack_size` 组件放宽到 9999 | 无 | **缺口** |
| `LargeStackContainerMixin`（`Container.getMaxStackSize`） | 只让硬币超过 99 | 无 | **缺口** |
| `LargeStackSlotMixin`（`Slot.getMaxStackSize`） | 同上，槽位 | `hook:menu_slot_rules`（仍受 99 上限） | **缺口** |
| `LivingEquipEnergyMixin`（`LivingEntity.onEquipItem`） | 电量变化不算重新装备 | `hook:on_equip`（可取消） | 有 |
| `ArmorEquipSoundMixin`（`ArmorItem.getEquipSound`） | 空装备音效兜底 | `hook:get_equip_sound` | 有 |
| `LevelEntityTickGuardMixin`（`Level.guardEntityTick`） | Wingman tick 出错不崩服 | 无（Rust 侧自行兜底 panic / 错误） | 不需要 |
| `ChunkSerializerWireCasingMixin`（`ChunkSerializer.read`） | 旧电缆状态补 `casing` | 无方块状态升级 hook | **缺口** |
| `NbtUtilsWireCasingMixin`（`NbtUtils.readBlockState`） | 结构/下落方块里同上 | 同上 | **缺口** |
| `ItemInHandReequipMixin`（客户端） | 电量变化不播换手动画 | `ItemPart::should_cause_reequip_animation` | 有 |
| `AdvancementTabMiophaMixin`（客户端） | 进度页背景彩蛋 | 无 | 跳过 |
| `AdvancementWidgetHintMixin`（客户端） | 未完成进度显示 `.hint` | 无 | 跳过 |
| `FcsGlowMixin`（`Minecraft.shouldEntityAppearGlowing`） | FCS 标记实体透视轮廓 | `hook:entity_outline` | 有 |
| `FcsTeamColorMixin`（`Entity.getTeamColor`） | 轮廓颜色 | `hook:entity_outline`（“in which colour”） | 有 |
| `PlayerManeuverPoseMixin`（`HumanoidModel.setupAnim`） | 机动飞行姿势、套装关键帧 | 只有手臂姿势 hook | **缺口** |
| `HumanoidArmorLayerGlintMixin`（`renderGlint`） | 纳米/量子专用附魔光 | 未查到 | **缺口（待确认）** |
| `EntitySplitHideMixin`（`EntityRenderDispatcher.shouldRender`） | 切开特效时隐藏本体 | `hook:render_living_pre`（可能可取消，待确认） | 待确认 |
| `AECraftingPatternMixin`（AE2，可选） | 样板忽略电量差异 | 无 AE2 | 跳过 |
| `SlashBladeWearMixin`（SlashBlade，可选） | 有 EU 时不掉耐久 | 无 SlashBlade | 跳过 |

core 的 `IndependentChunkMixin` 见 core/mixin 一节（可用 hook 替代）。

**外部模组依赖**：AE2、SlashBlade（仅 compat mixin）。

**API 缺口**：见表中“缺口”行；按 AGENTS.md，能用 hook 的不走 native route，剩下的提 hook request，必要时 `[[native.mixin]]`。

---

## API 缺口汇总（f1bb66f）

按影响排序。“确定”= 用 `cargo horizon-mod hooks` / SDK 源码查过确实没有；“待确认”= 有相近 API，需要原型验证。

| # | 缺口 | Java 用在哪 | 影响 | 临时方案 | 类型 |
|---|---|---|---|---|---|
| 1 | 物品堆叠上限 > 99 | 硬币 9999（4 个 mixin），`exchange` 经济 | 行为一致 | 无等价方案；需用户决定是否接受改动 | 确定，hook request |
| 2 | 旧存档 SavedData 文件迁移（读 `data/<name>.dat`） | `scex_wind_sim`、`scex_radiation`、`si_nuclear_fallout`、`mio_icif_exchange`、`mio_icif_future_market`、`mio_icif_reactor_incidents`、`mio_icif_clean_energy`、`ScannedPrices`、`WingmanRoster`、`WingmanSorties`、ChunkLoader “Parking” | 存档兼容 | 新档用 `Holder::Level` 附件；旧档数据丢失或写外部迁移工具 | 确定，hook request |
| 3 | 模组方块状态升级（缺属性补默认） | 电缆 `casing`（2 个 mixin） | 存档兼容 | 缺属性时取默认值（结果相同） | 确定，hook request（低优先） |
| 4 | 注册 ID alias / 重映射 | `wiring/block_tesu_electrode`、`normal/item_armory_connector` | 存档兼容 | 保留旧 ID 作隐藏方块/物品再替换 | 确定，hook request |
| 5 | 自定义 FoliagePlacer / TreeDecorator | 橡胶树（`world/feature`） | 世界生成外形 | 原版 placer + 生成后补树脂孔 | 确定，hook request |
| 6 | 读取游戏目录共享文件（`schematics/`、Create 蓝图） | `builder` | 功能 | 改读 `config/mio_icif/schematics/` 或上传 | 确定，hook request |
| 7 | 手册阅读器（GuideME 等价物）+ 自定义标签 | `guide`、`client/guide` | 功能 | 先跳过，Markdown 原样保留 | 确定（docs 说计划中） |
| 8 | 全屏后处理链（PostChain） | `phase_warp`、`BladeScreen` | 视觉 | 跳过 | 确定，hook request |
| 9 | 玩家整身模型姿势（`HumanoidModel.setupAnim`） | 机动飞行、套装关键帧 | 视觉 | 跳过 | 确定，hook request |
| 10 | 准星信息条（Jade/TOP 等价物） | `integration/jade` | 功能 | GUI 层自画 | 确定 |
| 11 | 物品打开的菜单 / 菜单打开数据（open-data） | 5 个工具菜单、交易箱、约 12 个带 buf 菜单 | 功能 | 打开后补发 S2C 包 | 待确认 |
| 12 | 特殊合成配方（结果按输入计算，继承电量） | `charge_carrying*` 3 种 | 行为一致 | `item_crafted` 里补写（预览不一致） | 待确认 |
| 13 | 自定义生物 AI（Wingman）/ 投射物飞行参数 / 电动船运动 | `armory`、`entity` | 功能 | `EntityPart` + `MobRef` 寻路原型 | 待确认 |
| 14 | 新 POI 类型 | `future_elc_poi` | 功能 | 待查职业声明是否能带 POI | 待确认 |
| 15 | 盔甲专用附魔光 / 自定义渲染缓冲 | `SUIT_ARMOR_GLINT`、`XRAY_FILL` | 视觉 | `register_render_pipelines` | 待确认 |
| 16 | 替换已烘焙模型（ModifyBakingResult） | 作物、伪装、状态灯模型 | 视觉 | 用 `register_model_loaders` 重做 | 待确认 |
| 17 | hook 监听优先级 | 电网结算要在最后（LOW）、右键拦截 HIGHEST | 行为一致 | 按 docs `start/writing-hooks.md` 的 listener order | 待确认 |
| 18 | 附属模组 API 的跨 native 模组暴露 | `core/api`（`mio_icif-api` JAR） | 兼容 | — | 待确认 |
| 19 | 维度是否蒸发水（`isVaporizedOnPlacement`） | 弹射管 | 行为一致 | 读维度 `ultrawarm` | 待确认 |

**设计约束（不是 hook 缺口）**
- `EnergyHandler` 是 `u32`：对外 FE 端口截断；SI 内部 EU 用自定义 `u64` capability（`CapabilityKey::new("mio_icif:sided_eu_energy_storage")` 等）。
- `ItemComponentEnergy` 只支持 int 组件：`battery_energy` 是 compound，自写 handler。
- 数据槽上限 256 个/方块实体。

**外部模组（Horizon 上不存在，整体跳过，阶段 6 再看）**：AE2、Modern Industrialization、GregTech Modern、Mekanism、Ender IO、SlashBlade（+ playeranimator）、Botania、Jade、Ponder、Iris、JEI/EMI（由 Horizon 自带配方查看器 + `recipe_book_categories` / `menu_transfer` 替代）、Curios（由 mod 装备槽替代）、GeckoLib（由原版关键帧动画替代，需转换）、GuideME（缺口 7）。

