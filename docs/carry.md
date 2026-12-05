# 阶段 1.1 / 1.2 搬运报告（carry.md，oracle 版）

日期：2026-12-05。对象：`mio_icif-0.1.11.354.jar` 经 `horizon-port-pack carry`（带 oracle）搬进本仓库 `assets/`、`data/` 的结果，加上本次会话在此基础上做的修正。

旧版（无 oracle）报告的结论，仍成立的保留在第 7–9 节，不成立的已删。旧结果在 `/Users/shadow22/code/singularity-horizon-work/check-no-oracle/`。

## 0. 结论

1. **仓库里搬入 8112 个文件**：jar 搬来 6543，工具生成 1569（894 个 `items/` 定义、94 个方块声明、570 个物品声明、11 个约定标签）。本次会话另加 17 个、改 35 个（第 10 节）。
2. **声明现在来自真实注册表**（`"oracle": true`）。318 个模组方块里 94 个有声明，硬度、爆炸抗性、亮度、地图色、工具需求都是 Java 版的实测值；224 个没声明，原因只有一种：没有“原版基类相同、状态属性也相同”的原版方块可以当模板。873 个物品里 570 个有声明，75 个是已声明方块的方块物品，228 个没声明（它们的方块没声明）。
3. **378 条 differences 只有 4 种**：自己的类 374 条、声音 14 条、护甲材料 19 条、形状 3 条（一个 ID 可以有两条）。没有硬度、掉落、摩擦之类的差异，这些工具已经写进声明。
   - 形状 3 条：本次用数据修了（第 4.2 节）。
   - 护甲 19 条：本次补了 `equippable`（能穿、有装备声），外观还要装备资源和贴图搬位置，没做（4.3）。
   - 声音 14 条：数据表达不了，要 `sound_type` hook；其中 2 个机器外壳原来是石头声，本次先改成金属声（4.4）。
   - 类 374 条：要写 Part，按阶段列在 4.5。
4. **905 个配方被误移的问题还在**。工具代码没变（`carry.rs:1989` 仍只读一层目录），oracle 版又移走 905 个。其中 229 个的产物确实没声明（那 228 个物品），**676 个是误移**。这 905 个文件还在 outside 里，本次没搬回（原因和命令见 6.2）。
5. `facts.json` 是 44 MB 的单行文件，内置的 read / grep 读不了（read 每行截到 2000 字符，grep 报 `record exceeded 65536 bytes`）。**本次没有直接对照 facts.json**。用的是：搬运报告里的 differences、工具已经按 facts 写好的声明、Java 源码。每处修改的依据写在第 4 节。要让 agent 能查 facts，需要先把它格式化成多行（第 11 节）。
6. `cargo horizon-mod check` 通过。它不加载内容，声明格式对不对它不查（第 9 节）。

## 1. 数据来源和统计方法

| 文件 | 内容 |
|---|---|
| `/Users/shadow22/code/singularity-horizon-work/mods/mio_icif/carry-report.json` | oracle 版搬运明细：`blocks`、`blocks_unknown`、`differences`、`items`、`items_unknown`、`recipes_*`、`outside` |
| `.../mods/mio_icif/outside/` | 没搬进仓库的文件：清单里的 237 个 + 被移走的 905 个配方 |
| `.../oracle/facts.json` | NeoForge 21.1.218 上导出的注册表（318 方块、873 物品、1125 配方）。单行，本次读不了 |
| `.../check-no-oracle/` | 旧结果。代码普查数字（多少个方块类、方块实体等）仍取自这里的 `check.json` |
| horizon `crates/horizon-port-pack/src/oracle.rs`、`carry.rs` | differences 每种文字的含义、模板怎么选（下面引用行号） |
| horizon `crates/horizon-mod-package/src/content.rs` | 声明文件的字段（`BlockFile` 474 行、`BlockProperties` 131 行、`ItemFile` 775 行）；未知字段会被拒绝 |
| horizon `docs/modding/src/how-to/content-mods.md` | 声明格式说明 |
| Java 源码 `/Users/shadow22/code/Singularity-Iteration/src/main/java/...` | 形状、声音类型、护甲材料、饰品注册 |

只用 glob / grep / read 统计，grep 和 glob 单次最多 100 条。

- 标“报告”的数字取自 `carry-report.json`。
- 标“手数”的是读完清单后逐条数的；每组都和报告的总数对过账（94、224、228、378、216、237）。
- 标“推算”的是从报告数字算出来的。

## 2. 搬过来了什么

| 类别 | 数量 | 来源 | 说明 |
|---|---:|---|---|
| jar 文件搬入 | 6543 | 报告 `copied` | 已扣掉移到 outside 的 905 个配方 |
| 方块声明 `data/mio_icif/horizon/block/` | 94 | 报告 `blocks` | 模板和属性来自 oracle，见第 3 节 |
| 物品声明 `data/mio_icif/horizon/item/` | 570 | 报告 `items` | 见第 5 节 |
| 物品定义 `assets/mio_icif/items/` | 894 | 报告 `item_definitions_added` | 旧版是 879 |
| 约定标签 `data/c/tags/` | 11 | 报告 `convention_tags` | oracle 才会生成，旧版是 0 |
| 配方升级到 26.3 | 541 | 报告 `recipes_upgraded` | |
| 战利品表升级 | 299 | 报告 `loot_tables_upgraded` | `loot_tables_added` 是 0：没有需要补的掉落表 |
| 进度升级 | 3 | 报告 | |
| 世界生成文件 | 38 | 报告 `worldgen` | `worldgen_types.block_states` = 13；`unsupported`、`rules_lost`、`processors_dropped` 都是空 |
| 装备资源 `assets/mio_icif/equipment/` | 0 | 报告 `equipment` | 见 4.3 |

8112 = 6543 + 894 + 94 + 570 + 11。

各目录由谁读，和旧版相同：

| 路径 | 内容 | Horizon 上谁读 |
|---|---|---|
| `data/mio_icif/horizon/block/`、`horizon/item/` | 方块、物品声明 | 游戏内容加载器 |
| `data/mio_icif/recipe/` | 配方 | 原版类型由游戏读；自定义类型要我们注册序列化器（阶段 3.3） |
| `data/mio_icif/loot_table/`、`advancement/`、`tags/`、`damage_type/`、`enchantment/`、`worldgen/` | 原版格式数据 | 游戏 |
| `data/mio_icif/neoforge/biome_modifier/`（27） | 矿石和橡胶树加入群系 | 游戏直接读 NeoForge 格式（horizon `content-mods.md` 997 行起），不用转换。没进游戏验证过 |
| `data/mio_icif/loot_modifiers/`（8） | 全局战利品修改器 | 没有读取器（PORTING.md 缺口 11） |
| `data/mio_icif/data_maps/entity_type/blast_warning.json` | 模组自己的 data map | 要用 `data_map_types` hook 注册（阶段 4 `common/suit`，没核对 Java） |
| `data/mio_icif/multiblock/`、`si_exchange/`、`si_futures/`、`si_materials/`、`si_tuning/`、`uu/`、`uu_replication/` | 模组自定义数据 | 我们的代码在 reload 钩子里读 |
| `data/mio_icif/curios/`（2）、`slashblade/`（3） | Curios 槽位、SlashBlade 刀 | 没人读，留作参考 |
| `data/minecraft/tags/`、`data/c/tags/` | 加入原版标签和约定标签 | 游戏 |
| `assets/mio_icif/` 的 `blockstates/`、`models/`、`items/`、`textures/`、`lang/`、`sounds/`、`sounds.json`、`particles/`、`atlases/` | 原版格式资源 | 游戏 |
| `assets/mio_icif/geo/`、`animations/`、`armor_models/` | GeckoLib 和 Blockbench 的模型、动画 | 没人读，要转换（阶段 4 suit、阶段 5） |
| `assets/mio_icif/guides/`、`ponder/`、`shaders/` | 手册、Ponder 场景、1.21.1 后处理着色器 | 没人读（缺口 7、8） |
| `assets/mio_icif/combostate/`、`config/`、`model/`、`si_status_lamps.json` | 不是原版资源目录，内容没看 | 游戏不读 |

## 3. 方块（318 = 声明 94 + 没声明 224）

工具怎么选模板（`oracle.rs:368` `template`）：在原版方块里找“第一个原版基类相同、状态属性完全相同”的，再按形状相同的状态数、声音、木材类型、硬度、地图色打分取最高。找不到就不声明。选中后把 Java 版自己的硬度、爆炸抗性、亮度、工具需求、摩擦、地图色写进 `properties`，声音不同就找一个声音相同的原版方块写进 `sounds`。

所以模板名字看起来奇怪是正常的：`block_bronze` 的模板是 `minecraft:diamond_block`，只表示“普通方块、金属声、硬度 5”，属性以声明里写的为准。

### 3.1 声明了的 94 个（报告 `blocks`）

| 组 | 数量 | ID（省略 `mio_icif:`） | 模板 | differences | 还差什么 / 阶段 |
|---|---:|---|---|---|---|
| 流体方块 | 16 | `air`、`biogas`、`biomass`、`constructionfoam`、`coolant`、`crudeoil`、`dieseloil`、`distilledwater`、`hotcoolant`、`hotwater`、`pahoehoelava`、`steam`、`superheatedsteam`、`unstable_hotwater`、`uumatter`、`weed_ex` | `lava` | 8 个有类 `mio_icif_block_fluid_effect` | **要重做**，见 3.3。1.2 |
| 矿石 | 13 | `block_ore_{lead,niobium,silver,tin,titanium,uran}`、`block_ore_{lead,niobium,silver,tin,titanium,uran,iridium}_in_deep` | `end_stone`（6）、`cobbled_deepslate`（7） | `block_ore_lead`、`block_ore_uran` 有自己的类 | 这两个在 Java 里带 `randomTicks()`（`mio_icif_blocks.java:239、243`），行为没读；阶段 4 `common/reactor`（辐射）。其余 11 个已完整 |
| 金属块 | 8 | `block_{adviron,bronze,lead,niobium,silver,tin,titanium,uranium}` | `iron_block`、`diamond_block`、`gold_block`（6） | `block_bronze` 有自己的类 | `mio_icif_block_bronze` 的行为没读，1.2 剩余。其余 7 个已完整 |
| 粗矿块 | 6 | `block_raw_{lead,niobium,silver,tin,titanium,uranium}` | `end_stone` | 无 | 已完整 |
| 顶层其他 | 4 | `block_electric_light`、`block_fence_iron`、`block_rub_leaves`、`block_rub_sapling` | `light_blue_concrete`、`acacia_fence`、`acacia_leaves`、`acacia_sapling` | 前两个有类；电灯还有形状 | 电灯见 4.2；铁栅栏的类没读（3.3 磁化机）；树苗见 3.3 |
| `build/` 建材 | 5 | `block_alloy_door`、`block_alloy_glass`、`block_cf_wall`、`block_construction_wall`、`block_irradiant_glass_pane` | `iron_door`、`glass`、`chiseled_sandstone`、`end_stone`、`glass_pane` | 门、玻璃、玻璃板有类 | 3 个类的行为没读，1.2 剩余。两种墙已完整 |
| `build/` 橡胶木 | 13 | `rubber_{button,door,fence,fence_gate,hanging_sign,planks,pressure_plate,sign,slab,stairs,trapdoor,wall_hanging_sign,wall_sign}` | 对应的 `oak_*` | 13 个都有类 | 类多半只是无参构造包一层原版类（如 `new mio_icif_block_rubber_sign()`），要逐个读 Java 确认有没有额外行为；告示牌见 3.3。1.2 剩余 |
| `crop/` | 6 | `{copper,iron,lead,tin,titanium,uranium}_rich_crop` | `wheat` | 6 个都有类 | 阶段 4 `common/crop` |
| `environment/` | 3 | `block_radiating_{deepslate,dirt,stone}` | `cobbled_deepslate`、`coarse_dirt`、`cobblestone` | 类 `mio_icif_radioactive_block` | 阶段 4 `common/reactor`（辐射） |
| `fusion/` | 7 | `block_fusion_{blanket,central_solenoid,cryostat,divertor,poloidal_coil,vacuum_vessel,viewport}` | `iron_block`（6）、`glowstone` | 类 7、声音 6 | 阶段 4 `common/fusion` |
| `generator/` | 2 | `block_geomagnetic_{antenna,pedestal}` | `iron_block` | 类 2、声音 2 | 3.2 |
| `produce/` | 2 | `block_mining_pipe`、`block_mining_tip` | `gold_block` | 类 2、形状 2 | 形状已修（4.2）。两个类只重写了形状，修完后没有别的差异 |
| `producer/` | 3 | `block_armory_hangar_deck`、`block_machine_hull_{advanced,basic}` | `gold_block`、`end_stone` | 机库甲板有类；外壳只有声音 | 阶段 4 `common/armory`；外壳见 4.4 |
| `reactor/` | 4 | `block_ic_tnt`、`block_reactor_{access_hatch,nuke,vessel}` | `dried_kelp_block`、`iron_block`、`gold_block` | 类 4、声音 2 | 阶段 4 `common/reactor` |
| `wiring/` | 2 | `block_tesu_{casing,cell}` | `iron_block` | 只有声音 | 见 4.4 |

合计 47 + 18 + 6 + 3 + 7 + 2 + 2 + 3 + 4 + 2 = 94（顶层 47 = 16 + 13 + 8 + 6 + 4）。

94 个里 36 个没有任何 difference（8 个流体、11 个矿石、7 个金属块、6 个粗矿块、树叶、树苗、两种墙）。“没有 difference”只表示工具比的那几项相同，见 3.3。

### 3.2 没声明的 224 个（报告 `blocks_unknown`）

原因都是同一句：`no vanilla <基类> with properties [...]`。按原版基类分：

| 原版基类 | 数量 | 含义 |
|---|---:|---|
| `BaseEntityBlock` | 195 | 有方块实体的机器、储能、线缆、管道 |
| `Block` | 25 | 没有继承方块实体基类，但有自己的状态属性（`facing`、`reinforced`、六向连接等）。其中聚变的燃料口、缓解口、电源口用 `EntityBlock` 接口带方块实体（`mio_icif_block_fusion_part.java:80、105`） |
| `HorizontalDirectionalBlock` | 3 | 橡胶树原木 |
| `BushBlock` | 1 | `crop/weed` |

195 + 25 + 3 + 1 = 224（手数）。

它们都能在 Horizon 上注册，只是不能靠“抄一个原版方块”得到。两条路：数据声明里用 `state_properties` 自己声明属性（`content-mods.md` 293 行），或者在代码里用 `BlocksEvent` 声明。行为都要写 Part，方块实体要在代码里注册类型。走哪条路没定，是 1.2 剩下的最大一块（第 11 节）。

**归属阶段按 ID 目录和名称推断，细分以 `docs/inventory.md` 为准。**

| 组 | 数量 | ID（省略 `mio_icif:`） | 基类和属性 | 归属阶段 |
|---|---:|---|---|---|
| 橡胶树原木 | 3 | `block_rub_wood`、`block_have_rub_wood`、`stripped_rubber_wood` | HorizontalDirectionalBlock：`facing, has_harz, has_spot` / `facing, has_harz` / `facing` | 1.2 注册；割胶和树脂孔在阶段 4 `common/world` |
| 储物箱 | 6 | `build/block_{adviron,bronze,iridium,iron,titanium,wood}_storage` | BaseEntityBlock：`facing` | 阶段 4（储物，没核对归哪个包） |
| 储罐 | 5 | `build/block_{adviron,bronze,iridium,iron,titanium}_tank` | BaseEntityBlock：`connected_down, connected_up, facing` | 3.3（流体） |
| 建筑泡沫、脚手架 | 6 | `build/block_construction_foam`、`build/block_scaffold_{carbon,iron,steel,titanium,wood}` | BaseEntityBlock：`disguised, reinforced` / Block：`reinforced` | 阶段 4 `common/item`；钛脚手架是石油钻机的钻架（`mio_icif_blocks.java:1178`） |
| 检查器 | 1 | `checker/block_checker` | BaseEntityBlock：`facing` | 没核对用途 |
| 作物 | 3 | `crop/stick`、`crop/stick_upgraded`、`crop/weed` | BaseEntityBlock：`age, crossing[, hydrated]`；BushBlock：无属性 | 阶段 4 `common/crop` |
| 能量转换器 | 1 | `energy_converter/energy_converter` | BaseEntityBlock：`facing, limit, mode` | 3.1 |
| 聚变 | 9 | `fusion/block_fusion_controller`、`fusion/block_fusion_{cryo,ecrh,exhaust,fuel,mitigation,nbi,power}_port`、`fusion/block_fusion_toroidal_coil` | 控制器 BaseEntityBlock：`active, facing, formed`；其余 Block：`facing` | 阶段 4 `common/fusion` |
| 发电机 | 33 | `generator/block_` + `advanced_drop_generator`、`advanced_experience_generator`、`advanced_semifluid_generator`、`advanced_solar_panel`、`advanced_stirling_generator`、`creative_generator`、`diesel_generator`、`drop_generator`、`experience_generator`、`geo_generator`、`geomagnetic_generator`、`hybrid_solar_panel`、`kinetic_generator`、`mets_advanced_solar_generator`、`nuclear_reactor_generator`、`photon_resonance_solar_generator`、`quantum_generator`、`quantum_solar_panel`、`rt_generator`、`semifluid_generator`、`solar_generator`、`steam_reactor`、`steam_tunnel`、`steam_turbine`、`stirling_generator`、`thermal_generator`、`turbo_kinetic_generator`、`twin_turbo_kinetic_generator`、`ultimate_hybrid_solar_panel`、`ultimate_photon_resonance_solar_generator`、`unlimit_generator`、`water_generator`、`wind_generator` | BaseEntityBlock：`active, facing`；太阳能另有六向连接或 `lit`；蒸汽隧道另有 `formed` | 3.2。`nuclear_reactor_generator`、`steam_reactor` 在阶段 4 `common/reactor` |
| 蒸汽隧道部件、涡轮转子 | 9 | `generator/block_steam_tunnel_{casing,fluid_port,power_port}`、`generator/block_steam_turbine_rotor_{adviron,bronze,iridium,iron,netherite,titanium}` | Block：六向连接（外壳另有 `fan, spinning`）/ `facing` | 3.2 |
| 热能发电机 | 5 | `hugenerator/block_{fluid_heat_generator,heat_generator_elc,heat_source_fluid,rt_heat_generator,solid_heat_generator}` | BaseEntityBlock：`active, facing` | 3.2（热能） |
| 动能发电机 | 5 | `kugenerator/block_{kinetic_generator_elc,manual_kinetic_generator,stirling_kinetic_generator,water_kinetic_generator,wind_kinetic_generator}` | BaseEntityBlock：`active, facing` | 3.2（动能） |
| 石油钻机 | 6 | `oilrig/block_dimension_oil_rig_core`、`oilrig/block_oil_rig_{base,core,input,output,panel}` | BaseEntityBlock：`facing`（面板另有 `lit`） | 阶段 4 `common/multiblock` |
| 管道 | 7 | `pipe/block_pipe_{ejector,item,item_input,water,water_extract}`、`pipe/fluid_pipe_{bronze,steel}` | BaseEntityBlock：`facing` / 六向连接 + `facing` / 六向连接 + `size` | 阶段 4 `common/logistics` |
| 加工机器 | 38 | `producer/block_` + `advanced_miner_elc`、`barrel`、`batch_crafter`、`blast_furnace`、`blast_furnace_advanced`、`blast_furnace_elc`、`block_cutter`、`canner_elc`、`centrifuge_elc`、`chunk_loader`、`compressor_advanced_elc`、`compressor_elc`、`condenser`、`electrolyzer_elc`、`extractor_elc`、`fermenter_elc`、`furnace_elc`、`induction_elc`、`industrial_workbench`、`lathe`、`magnetizer`、`metal_former`、`metal_former_advanced`、`miner_elc`、`molecular_transformer`、`neutron_polymerizer`、`oil_refinery_elc`、`powder_advanced_elc`、`powder_elc`、`pump_elc`、`recycler_elc`、`resin_collector`、`solar_distiller`、`steam_generator`、`steam_kinetic_generator`、`steam_repressurizer`、`terra_elc`、`washer_elc` | BaseEntityBlock：多数 `facing, lit`；个别另有 `active`、`has_fluid`、`mode`、`charging, discharging`、六向连接 | 3.3（`steam_*` 在 3.2） |
| 大型制造机、其他机器 | 8 | `producer/block_large_fabricator_{core,input_iv,scrap,tank}`、`producer/block_{laser_defense_tower,sky_patrol_laser_tower,teleporter_elc,tesla}` | BaseEntityBlock：`facing` / `active, facing` | 大型制造机是多方块（阶段 4）；其余 3.3 |
| 物流机器 | 8 | `producer/block_{fluid_distributor_elc,fluid_regulator_elc,weighted_fluid_distributor_elc,item_buffer_elc,item_distributor_elc,sorter_elc,material_interface,infinite_material_interface}` | BaseEntityBlock：`facing[, lit]` / 无属性 | 阶段 4 `common/logistics` |
| UU | 4 | `producer/block_{matter_elc,pattern_storage,replicator_elc,scanner_elc}` | BaseEntityBlock：`facing, lit`（复制机另有 `replicating`，扫描仪另有 `complete, scanning`） | 阶段 4（`processing` 的 UU 部分） |
| 交易 | 4 | `producer/block_{future_elc,trade_box,trade_box_advanced,trade_terminal}` | BaseEntityBlock：`facing` | 阶段 4 `common/future`、`common/exchange` |
| 军械库、套装、建造 | 6 | `producer/block_{armor_showcase,armory,armory_hangar,armory_hangar_post,quantum_modification_station,blueprint_builder}` | BaseEntityBlock：`facing[, half, lit/powered]`；`armory_hangar_post` 是 Block：`top` | 阶段 4 `common/armory`、`common/suit`、`common/builder` |
| 作物机器 | 2 | `producer/block_{harvest_elc,matron_elc}` | BaseEntityBlock：`facing, working` | 阶段 4 `common/crop` |
| 冷却注入器 | 2 | `producer/block_{lapis,redstone}_reactor_coolant_injector` | BaseEntityBlock：`active, facing` | 阶段 4 `common/reactor` |
| 反应堆部件 | 4 | `reactor/block_{reactor_chamber,reactor_fluid_port,steam_reactor_chamber,reactor_redstone_port}` | BaseEntityBlock：无属性；红石口是 Block：`powered` | 阶段 4 `common/reactor` |
| 储能和充电座 | 12 | `wiring/block_{bat_box,cesu,mfe,mfsu,eesu,lesu}`、`wiring/block_{batbox,cesu,mfe,mfsu,eesu,lesu}_charger` | BaseEntityBlock：六向连接 + `facing`（充电座另有 `lit`） | 3.1 |
| 变压器 | 6 | `wiring/transformer_{lv_mv,mv_hv,hv_ev,ev_sc,iv_luv,luv_zpmv}` | BaseEntityBlock：`active, facing` | 3.1 |
| 线缆 | 13 | `wiring/cable/block_` + `cable`、`cable_o`、`glass_cable`、`gold_cable`、`gold_cable_1`、`gold_cable_2`、`iron_cable`、`iron_cable_1`、`iron_cable_2`、`iron_cable_3`、`superconducting_cable`、`tin_cable`、`tin_cable_1` | BaseEntityBlock：`casing, waterlogged` + 六向连接 | 3.1（缺口 3：`casing` 属性补齐） |
| 功能线缆 | 4 | `wiring/block_eu_{breaker,detector,fuse,splitter}_cable` | BaseEntityBlock：`active, casing, waterlogged` + 六向连接 | 3.1 |
| GESU、TESU | 12 | `wiring/block_gesu_{core,induction_port,input_iv,output_iv,output_luv}`、`wiring/block_tesu_{controller,induction_port,input,output,relay,relay_column,wireless_port}` | BaseEntityBlock：`facing` / 无属性 / `powered`；`tesu_relay_column` 是 Block：`part, powered` | 3.1（多方块，校验在阶段 4 `common/multiblock`） |
| 其他电网方块 | 2 | `wiring/block_energy_terminal`、`wiring/block_wireless_power_transmission_node` | BaseEntityBlock：`active, facing` / `facing, lit` | 3.1 |

合计 3 + 6 + 5 + 6 + 1 + 3 + 1 + 9 + 33 + 9 + 5 + 5 + 6 + 7 + 38 + 8 + 8 + 4 + 4 + 6 + 2 + 2 + 4 + 12 + 6 + 13 + 4 + 12 + 2 = 224。

### 3.3 工具没报、但读声明和 Java 能看出来的问题

工具只比形状、声音、速度和跳跃系数、每状态的硬度亮度地图色、类名。别的它不比，所以下面这些不在 differences 里：

| 问题 | 依据 | 处理 |
|---|---|---|
| **16 个流体方块的模板是 `minecraft:lava`**，16 个 `*_bucket` 物品的模板是 `minecraft:stick` | `block/hotwater.json`、`item/hotwater_bucket.json` | 没改。桶现在倒不出流体；方块抄的是岩浆，实际行为没进游戏看过。Horizon 的做法是流体声明 `data/mio_icif/horizon/fluid/<名>.json`，带 `world` 时自动生成方块 `<名>` 和桶 `<名>_bucket`（`content-mods.md` 167–175 行；`world` 可设 `tick_delay`、`drop_off`、`slope_find_distance`、`source_conversion`、`bucket`）。改成流体声明时这 32 个声明要删。流动参数、贴图、染色要从 Java 的流体注册读，本次没读。1.2 剩余 |
| **橡胶树苗的模板是 `acacia_sapling`** | `block/block_rub_sapling.json` | 没改。模板决定长什么树，抄金合欢就会长金合欢。Java 用自己的树。阶段 4 `common/world`（缺口 5） |
| **橡胶木告示牌没有 `wall_block`** | `block/build/rubber_sign.json`、`rubber_hanging_sign.json` | 没改，要用户决定。Horizon 的规则是“没有 `wall_block` 时，物品往墙上放的是模板的墙上告示牌”（`content-mods.md` 362–364 行），也就是橡木的。Java 版所有方块物品都是普通 `BlockItem`（`mio_icif_blocks.java:220–229` 的 `registerBlock` → `MachineBlockItem`），告示牌也是，看起来根本放不到墙上（没读 `MachineBlockItem` 确认）。加 `"wall_block": "mio_icif:build/rubber_wall_sign"` 会比 Java 多一个功能，不加会放出橡木告示牌 |
| 电灯不可替换 | Java `mio_icif_block_electric_light.java:37` `.replaceable()` | 声明里没有 `replaceable` 字段（`content.rs:131`）。要代码或 hook request，没查 |
| 硬币堆叠 99 | `item/normal/item_coin.json` | Java 是 9999。facts.json 里临时改成了 99（缺口 1，rdbtCVS/horizon#1501） |

## 4. differences（378 个 ID，410 条）

### 4.1 按类型

| 类型 | 报告里的文字 | 条数 | 方块 / 物品 | 能不能用数据表达 |
|---|---|---:|---|---|
| 自己的类 | `class <Java 类> (behaviour beyond <原版基类>)` | 374 | 54 / 320 | 不能，要写 Part。4.5 |
| 护甲材料 | `armour material minecraft:<材料> has no equipment asset: it draws the template's` | 19 | 0 / 19 | 部分。4.3 |
| 声音 | `sounds: no vanilla block has them` | 14 | 14 / 0 | 不能，要 hook。4.4 |
| 形状 | `shapes differ from <模板> in N of M states` | 3 | 3 / 0 | 能，已修。4.2 |

378 个 ID = 58 个方块 + 320 个物品。只有声音、没有类的 4 个：`producer/block_machine_hull_{advanced,basic}`、`wiring/block_tesu_{casing,cell}`。

工具会报但这次一条都没有的：`map colour N (not vanilla's)`、`speed and jump factors ...`、`per-state hardness, light or map colour`、`rarity X (not vanilla's)`、`eating gives X, an effect of its own`（`oracle.rs:441–529`）。

### 4.2 形状（3 个，已修）

| 方块 | Java 的形状 | 改了什么 |
|---|---|---|
| `produce/block_mining_pipe` | `Block.box(6,0,6,10,16,10)`，轮廓和碰撞相同（`mio_icif_block_mining_pipe.java:17`） | 加 `shapes.default = [[0.375,0,0.375,0.625,1,0.625]]`。没写 `collision_shapes` 时轮廓也当碰撞（`content-mods.md` 419–421 行） |
| `produce/block_mining_tip` | `Shapes.or(box(6,12,6,10,16,10), box(3,0,3,13,12,13))`，没重写碰撞，碰撞跟轮廓（`mio_icif_block_mining_tip.java:18`） | 加 `shapes.default`，两个盒子 |
| `block_electric_light` | 碰撞永远为空；轮廓只在玩家手持电力光源产生器时是 `box(5,5,5,11,11,11)`，否则为空；`RenderShape.INVISIBLE`；`PushReaction.DESTROY`（`mio_icif_block_electric_light.java`） | 加 `shapes.default = []`、`collision_shapes.default = []`、`properties.render_shape = "INVISIBLE"`、`properties.push_reaction = "POPPED"` |

电灯的说明：

- 改之前它抄的是淡蓝色混凝土，是一个发光的实心方块，会挡路。
- `POPPED` 是 Horizon 对 `PushReaction.DESTROY` 的叫法（`horizon-world/src/level/pistons.rs:473` 注释“a POPPED block is destroyed”）。
- **还差**：手持产生器时才出现的轮廓。`outline_context_shapes` 只能按实体种类（玩家、物品、生物）分，不能按手持物品分，要代码。在那之前玩家没法瞄准和打掉它。再加上不可替换、粒子（`animateTick`），一起放到阶段 4 `common/item`（电力光源产生器）。

### 4.3 护甲材料（19 个，补了一半）

这条 difference 的真实原因和文字写的不一样。下面前三条是读工具源码推断的，没有别的办法直接确认：

- 工具要拿原版 26.3 的物品表（`items.json`，来自 prepared 26.3 资源）查“这个材料有没有原版装备资源”。本机没有 prepared 资源，表是空的，于是 `minecraft:iron` 这些原版材料都被判成“没有装备资源”（`oracle.rs:550`）。旁证：青铜斧的声明把铁斧本来就有的耐久 250 又写了一遍，表不空的话相同的值会被省掉。
- 判成没有之后，工具不写 `minecraft:equippable` 组件。这 19 件护甲的模板是 `minecraft:stick`（它们的类不是原版 `ArmorItem`），木棍没有这个组件，所以**搬过来的护甲穿不上**。
- 同一个原因还造成：物品声明没有和模板的默认组件比对，所有组件都是整份写出来的（比如青铜斧把铁斧已有的 `tool`、`max_damage` 又写了一遍）。结果仍然正确，只是啰嗦。
- 即使有 prepared 资源，工具写的 `asset_id: minecraft:iron` 也不对：Java 里这些护甲重写了 `getArmorTexture`，画的是自己的贴图（青铜 `textures/armor/bronze_1.png`、`bronze_2.png`；防化服 `hazmat_1`、`hazmat_2`，靴子 `rubber_1`；喷气背包 `jetpack_1`、`advanced_jetpack_1`；其余电力护甲 `textures/armor/<前缀>_1.png`，见 `mio_icif_armor_elc.java:85–102`）。这一条是读 Java 确认的，3 个太阳能头盔（`LegacyArmor.Shell`）除外，它们的类没读。

本次做的：给这 19 件加 `minecraft:equippable`，只写 `slot` 和 `equip_sound`，**不写 `asset_id`**。格式照工具自己的写法（`oracle.rs:606–611`、测试 988 行）。

| 材料 | 装备声 | 物品（`armor/item_armor_` + …）和槽位 |
|---|---|---|
| `minecraft:iron` | `minecraft:item.armor.equip_iron` | `bronze_helmet` head、`bronze_chestplate` chest、`bronze_leggings` legs、`bronze_boots` feet、`diving_mask` head、`nightvision_goggles` head、`jetpack_electric` chest、`advanced_jetpack` chest |
| `minecraft:diamond` | `…equip_diamond` | `batpack`、`advbatpack`、`energypack`、`lappack`（都是 chest）、`advanced_solar_helmet`、`hybrid_solar_helmet`（head） |
| `minecraft:leather` | `…equip_leather` | `hazmat_helmet`、`hazmat_chestplate`、`hazmat_leggings`、`hazmat_boots` |
| `minecraft:netherite` | `…equip_netherite` | `ultimate_solar_helmet` head |

依据：槽位和材料来自 Java 注册（`mio_icif_items_armors.java`），和声明里已有的属性修饰符的 `slot` 一致；装备声是材料自带的，`mio_icif_armor_elc.getEquipSound` 只是在为空时兜底成铁的。

**同类缺口，工具没报**：纳米 4 件、量子 4 件、重型量子胸甲、进阶量子胸甲、`normal/item_solar_helmet` 共 11 件也没有 `equippable`。它们的材料是 `Holder.direct(...)`，没有注册 ID（`MioIcifArmorMaterials.java:129`），facts 里材料是空的，工具既不写组件也不报差异。本次一并补了：纳米用 `equip_diamond`，量子三种用 `equip_netherite`，太阳能头盔（`UTILITY` 材料）用 `equip_leather`，都取自 `MioIcifArmorMaterials.java`。

**还差（外观）**：30 件护甲现在能穿、有护甲值和装备声，但穿上身不画任何东西。要补：

1. 每套一个装备资源 `assets/mio_icif/equipment/<名>.json`，声明里加 `asset_id`。
2. 贴图从 `textures/armor/<名>_1.png`、`_2.png` 复制到 `textures/entity/equipment/humanoid/<名>.png`、`humanoid_leggings/<名>.png`（路径规则见 `oracle.rs:144–150`）。复制 PNG 要用 `cp`，本次的工具规则做不了。
3. 14 件 Blockbench 模型的护甲（量子、纳米等）不是贴图层，要代码（PORTING.md“待确认”）。

放到阶段 4 `common/item`（护甲）和 `common/suit`。`armor/item_soundproof_earmuffs`（能戴在头盔槽）没动，它不是 `ArmorItem`，怎么戴上的没读。

### 4.4 声音（14 个，要代码）

14 个方块用的都是 `mio_icif_sounds.getMachineSoundType()`：金属的 5 个声音事件，音量 1.0，**音高 1.0**（`mio_icif_sounds.java:196–206`）。原版金属声 `SoundType.METAL` 的音高是 1.5，所以没有任何原版方块的声音和它相同。

声明的 `sounds` 只能填一个原版方块的 ID（`content.rs:144`），表达不了音高 1.0 的金属声。没写 `sounds` 时用模板的声音。

| 方块 | 模板 | 搬入时的声音 | 本次 |
|---|---|---|---|
| `fusion/block_fusion_{blanket,central_solenoid,cryostat,divertor,poloidal_coil,vacuum_vessel}` | `iron_block` | 金属，音高 1.5（Java 1.0） | 没动 |
| `generator/block_geomagnetic_{antenna,pedestal}` | `iron_block` | 同上 | 没动 |
| `reactor/block_reactor_{access_hatch,vessel}` | `iron_block` | 同上 | 没动 |
| `wiring/block_tesu_{casing,cell}` | `iron_block` | 同上 | 没动 |
| `producer/block_machine_hull_{advanced,basic}` | `end_stone` | **石头声** | 加了 `"sounds": "minecraft:iron_block"`，变成和上面 12 个一样：事件对了，音高还是 1.5 |

机器外壳这一处是近似，不是修好：5 个声音事件和 Java 相同，音高仍然偏高。

怎么彻底修：`BlockPart::sound_type` hook（`cargo horizon-mod hooks SoundType` 查到，对应 NeoForge `IBlockExtension.getSoundType`），返回事件名、音量、音高。要在两端都注册。一个共用的 Part 挂到所有用机器声的方块上就行。没声明的 224 个方块里用这个声音的更多（`mio_icif_blocks.java` 里几乎所有机器），所以放到 **2.2（方块基类）** 一起做。

### 4.5 自己的类（374 个，要写 Part）

方块 54 个，已在 3.1 的表里逐组标了阶段。物品 320 个：

| 目录 | 数量 | Java 类（举例） | 归属阶段 |
|---|---:|---|---|
| 顶层 | 41 | `item_tool_*` 31 个（电钻、链锯、扳手、枪、扫描仪…）、`item_electric_*` 6 个、车刀 2 个、`item_rocket`、`item_geomagnetic_detector` | 3.1（电动工具基类），其余阶段 4 `common/item` |
| `armor/` | 30 | `mio_icif_boots_bronze`、`mio_icif_chestplate_batpack`、`LegacyArmor$Shell`、`mio_icif_soundproof_earmuffs` | 阶段 4 `common/item`、`common/flight`；纳米和量子随 `common/suit` |
| `build/` | 19 | `CFSprayerItem`、`ObscuratorItem`、`PainterItem`（17 个） | 阶段 4 `common/item` |
| `cell/` | 16 | `mio_icif_cell`（15 个）、`mio_icif_dynamic_cell`（`item_cell_empty`） | 物品流体 capability 在 3.3 |
| `crop/` | 6 | `RichSeedItem` | 阶段 4 `common/crop` |
| `env_template/` | 7 | `mio_icif_EvT_*` | 3.3（地形改造机） |
| `module/` | 69 | `SuitModuleItem`（61 个）、`FrameCoreItem`（5 个）、`LivingNanoLiningItem`、`LatticeDensifierItem`、`QuantumBayItem` | 阶段 4 `common/suit` |
| `normal/` | 55 | 电池 `mio_icif_bat`（13 个）、`BoozeItem`、`MugDrinkItem`、`mio_icif_coin`、船、炸药、工具箱、ID 卡… | 电池在 3.1，其余阶段 4 各系统 |
| `reactor/` | 41 | 燃料棒 `mio_icif_nuclear_reactor`、散热片、热交换器、反射板、`ReactorBlackboxItem` | 阶段 4 `common/reactor` |
| `resource/` | 19 | `mio_icif_nuclear_material`（13 个）、`MatronFertilizerItem`、`MilkWartItem`、`mio_icif_memory`、`ReplicationPatternItem` | 阶段 4 `common/reactor`（辐射）、`common/crop`、UU |
| `rotors/` | 7 | `mio_icif_rotor` | 3.2（动能） |
| `upgrade/` | 10 | `mio_icif_upgrade` | 3.3 |

合计 41 + 30 + 19 + 16 + 6 + 7 + 69 + 55 + 41 + 19 + 7 + 10 = 320。

## 5. 物品（873 = 声明 570 + 已声明方块的方块物品 75 + 没声明 228）

- **声明的 570 个**（报告 `items`）：320 个有类的差异（4.5），250 个没有任何差异，是纯数据物品（材料、粉、板、锭等），已完整。
  - 模板按 Java 类选（`oracle.rs:164`）：类正好是原版 `SwordItem`、`PickaxeItem`、`AxeItem`、`ShovelItem`、`HoeItem`、`ArmorItem` 的用对应的铁制品，其余都是 `minecraft:stick`。本次只看了青铜斧（`iron_axe`）和三十来个 `stick` 的声明，没有逐个核对 570 个。
  - 堆叠数、稀有度、耐久、属性修饰符、附魔值、修理材料、工具规则、食物都来自 oracle。
- **方块物品 75 个**：94 个声明的方块里 19 个 `"item": false`（16 个流体、电灯、两个墙上告示牌），其余 75 个各带一个同名方块物品。873 − 570 − 228 = 75，对得上。
- **没声明的 228 个**（报告 `items_unknown`）：原因都是 `its block is left out`。就是 3.2 那 224 个方块的方块物品：224 − 2（`block_have_rub_wood`、`wiring/block_tesu_relay_column` 没有物品）+ 6（两种流体管各有 4 个尺寸的物品 `pipe/fluid_pipe_{bronze,steel}_{tiny,small,medium,large}`，对应 2 个方块）= 228。方块注册后它们跟着出现。
- **facts 里没有的 5 个饰品**：`item_trinket_{fire_proof_necklace,energy_crystal_belt,lapotron_crystal_belt,flight_ring,life_support_ring}`。Java 只在装了 Curios 时注册（`CuriosIntegration.java:63–69`），oracle 那次没装 Curios，所以 873 里不含它们。本次按 Java 补了声明（7.3）。
- 旧版的“漏真物品、多假物品”（按模型文件猜）在 oracle 版不存在了：`normal/item_bat_lev0`、`cell/item_cell_water` 等都有声明，`normal/mio_icif_bat`、顶层 `nano_*` 这些假物品没有了。

## 6. 配方

### 6.1 去向

jar 里 `data/mio_icif/recipe/` 共 1341 个文件：

| 去向 | 数量 | 报告字段 | 说明 |
|---|---:|---|---|
| 升级到 26.3 格式 | 541 | `recipes_upgraded` | 原版类型、配料能改写的 |
| 保持 1.21.1 原样 | 584 | `recipes_kept` | 自定义类型，或原版类型但带自定义配料 |
| NeoForge 没加载，放进 outside | 216 | `recipes_off` | oracle 版的判断依据是“不在 facts 的配方表里”（`carry.rs:1963`），结果和旧版相同。见 7.2 |
| 前两类里又被移到 outside | 905 | `recipes_unregistered` | 工具 bug，见 6.2 |

541 + 584 = 1125，正好是 oracle 报的配方数。搬入时仓库里有 541 + 584 − 905 = 220 个（推算），本次加 8 个，现在 228 个。

584 个保持原样的配方，清单长度和旧版相同，按类型的分布沿用旧版的手数，没有重数：

| 配方类型 ID | 数量 | 归属阶段 |
|---|---:|---|
| `mio_icif:powder` | 134 | 3.3（打粉机） |
| `mio_icif:compressor` | 63 | 3.3 |
| `mio_icif:charge_carrying` | 56 | 3.1（电池、电动工具的带电量合成） |
| `mio_icif:centrifuge` | 34 | 3.3 |
| `mio_icif:extractor` | 27 | 3.3 |
| `mio_icif:metal_former_rolling` / `_extruding` / `_cutting` | 21 / 13 / 4 | 3.3 |
| `mio_icif:molecular_transformer` | 17 | 3.3 |
| `mio_icif:block_cutter` | 12 | 3.3 |
| `mio_icif:washer` | 11 | 3.3 |
| `mio_icif:blast_furnace` | 8 | 3.3 |
| `mio_icif:neutron_polymerizer` | 7 | 3.3 |
| `mio_icif:canning` / `mix` / `dynamic_canning` | 6 / 5 / 1 | 3.3（装罐机） |
| `mio_icif:fluid_refining` / `fermenter` | 3 / 1 | 3.3 |
| `mio_icif:charge_carrying_shapeless` | 2 | 3.1 |
| `mio_icif:condensator_repair` | 1 | 阶段 4 `common/reactor` |
| `mio_icif:legacy_armor_conversion` | 1 | 阶段 4 `common/suit` |
| 原版类型但升级不了 | 157 | 配料类型在 3.3；BatBox 等第一批在 3.1 就要用 |

“升级不了”的原因：配料用了 NeoForge 自定义配料类型，或者一个格子写了多个标签备选。这些文件还是 1.21.1 的配料写法（`{"item": ...}`、`{"tag": ...}`），26.3 不认。

自定义配料类型 4 个（Java `common/recipe/mio_icif_IngredientTypes.java`）：`mio_icif:electric`、`fluid_cell`、`lathe_state`、`crop_seed`。Horizon 用 `Hooks::ingredient` 解析；26.3 配方 JSON 里怎么写要做原型（PORTING.md“待确认”）。

Java 注册了但 jar 里没有 JSON 的类型 15 个：`gradual_charge`、`electric_furnace`、`recycler`、`blender`、`electrolyzer`、`lathe`、`welder`、`laser_engraver`、`precision_assembler`、`vacuum_freezer`、`plasma_furnace`、`mass_fabricator`、`replicator`、`scanner`、`fusion_reactor`。阶段 3.3 做类型时读 Java 确认。

### 6.2 905 个“未注册产物”配方：bug 还在

**现状**：`carry.rs:1979–2048` 的 `unregistered_recipes` 没变。它列已声明 ID 时用 `fs::read_dir(decl.join(kind))`，只读 `horizon/block/`、`horizon/item/` 的第一层，子目录里的声明读不到。产物是 `mio_icif:<目录>/<名>` 的配方全被判成“产物未声明”移到 outside。

**证据**：仓库的 `data/mio_icif/recipe/` 里没有 `asp_*.json`，它们在 outside 里（12 个）；`asp_enriched_sunnarium.json` 的产物 `resource/item_enriched_sunnarium` 是有声明的。

**细分**（在 outside 的配方里 grep 产物 ID，手数）：

| 产物所在目录 | 匹配数 | 产物已声明的 | 产物没声明的 |
|---|---:|---:|---:|
| `generator/`、`hugenerator/`、`kugenerator/` | 52 | 2（地磁天线、底座） | 50 |
| `wiring/` | 61 | 2（TESU 外壳、电芯） | 59 |
| `producer/` | 76 | 4（机器外壳 3 个配方、机库甲板） | 72 |
| `build/block_*`、`oilrig/`、`pipe/`、`energy_converter/`、`fusion/block_*`、`reactor/block_*`、`crop/stick` | 63 | 15（聚变 7、合金玻璃 2、玻璃板、合金门、反应堆 4） | 48 |

- 产物确实没声明的：50 + 59 + 72 + 48 = **229** 个。等 3.2 的 224 个方块注册后才能加载。
- 其余 905 − 229 = **676** 个的产物有声明，是误移。依据：物品里没声明的只有那 228 个方块物品（第 5 节），它们都在上表的目录里。

按配方文件所在目录的分布，清单长度和旧版相同，沿用旧版手数：顶层 523、`powder/` 98、`suit/` 70、`compressor/` 46、`metal_former/` 37、`resource/` 24、`mets/` 21、`fusion/` 17、`extractor/` 11、`block_cutter/` 10、`blast_furnace/` 8、`pipe/` 8、`oilrig/` 7、`molecular_transformer/` 7、`neutron_polymerizer/` 6、`canning/` 5、`reactor/` 4、`cell/` 2、`producer/` 1。

**为什么本次没搬回**：只能用 read / write 一个个文件搬，905 个文件要近两千次工具调用。一条命令就能做完，留给用户跑（在本仓库根目录）：

```sh
rsync -a --ignore-existing --exclude 'compat/' \
  /Users/shadow22/code/singularity-horizon-work/mods/mio_icif/outside/data/mio_icif/recipe/ \
  data/mio_icif/recipe/
```

- `--exclude 'compat/'` 跳过 `compat/` 和 `powder/compat/` 的 211 个联动配方。
- `--ignore-existing` 保证不覆盖本次已经去掉条件的 5 个饰品配方。
- 跑完 `data/mio_icif/recipe/` 应有 228 + 905 = 1133 个文件。
- 这些文件是升级之后才被移走的，原版类型的已经是 26.3 格式。
- 那 229 个产物没声明的配方也会一起搬回。horizon `docs/modpacks.md` 289–292 行说解析不了的配方会记日志并跳过、其余照常加载；没进游戏验证过。不想要日志噪音的话，等方块注册完再搬这部分。

以后每次重跑 carry 都会再移走一次，直到 horizon 修掉这个 bug。

## 7. outside/ 的文件

### 7.1 构成

| 类别 | 数量 | 位置 | 处理 |
|---|---:|---|---|
| 本模组配方，NeoForge 没加载 | 216 | `outside/data/mio_icif/recipe/` 的 `compat/`（201）、`powder/compat/`（10）、顶层 5 个饰品配方 | 5 个已搬回，211 个不要。7.2、7.3 |
| `data/minecraft` 非标签 | 7 | `outside/data/minecraft/recipe/`（3）、`advancement/recipes/`（4） | 已改到 `mio_icif` 命名空间。7.4 |
| `data/neoforge` | 2 | `data_maps/item/furnace_fuels.json`、`loot_modifiers/global_loot_modifiers.json` | 内容要，文件不能带。7.5 |
| 其他模组的标签 | 10 | `data/curios`（6）、`data/forge`（1）、`data/enderio`、`data/ars_nouveau`、`data/industrialforegoing`（各 1） | Curios 的内容要，其余不要。7.5 |
| 说明文档 | 2 | `outside/assets/mio_icif/textures/*.md` | 不要。第 8 节 |

216 + 7 + 2 + 10 + 2 = 237，是报告 `outside` 清单的条数。另外 905 个在 `recipes_unregistered`（6.2），也放在 outside 目录里，所以目录里实际有 1142 个文件。

outside 里没有 `assets/minecraft`，也没有 `data/minecraft` 或 `c` 的标签（标签都已搬进仓库）。

### 7.2 211 个不要的联动配方

| 组 | 数量 | 条件 | 说明 |
|---|---:|---|---|
| `compat/immersiveengineering/cloche/` | 188 | `immersiveengineering` | 类型是 `immersiveengineering:cloche` |
| `compat/thermal/` | 10 | `thermal` | `thermal:insolator` 等 |
| `powder/compat/` | 10 | `ae2`、`thermal` | 打粉机配方，但原料和产物是 AE2、Thermal 的物品 |
| `compat/slashblade/` | 3 | `slashblade` | `slashblade:shaped_blade` |

对应模组在 Horizon 上不存在（PORTING.md“外部模组整体跳过”），等阶段 6 再说。

### 7.3 5 个饰品配方（已搬回）

`shaped_206_electric_fire_proof_necklace`、`shaped_207_energy_crystal_belt`、`shaped_208_lapotron_crystal_belt`、`shaped_209_electric_flight_ring`、`shaped_210_electric_life_support_ring`。

- 类型是 `mio_icif:charge_carrying`，Java 版加了“装了 Curios 才加载”的条件。Horizon 上饰品走模组装备槽，一直存在，所以去掉 `neoforge:conditions`，别的原样，写进 `data/mio_icif/recipe/`。
- 配料还是 1.21.1 写法，带 `mio_icif:electric` 自定义配料，和 157 个同类配方一起等 `ingredient` hook 原型（6.1）。类型的序列化器在 3.1 才有，现在游戏不会加载它们。
- **产物物品原来没有声明**（第 5 节）。本次补了 5 个：`{"template": "minecraft:stick", "max_stack_size": 1, "components": {"minecraft:attribute_modifiers": []}}`。依据：Java 里 5 个都是 `new Item.Properties().stacksTo(1)`，基类是 `mio_icif_tool_elc`；同一个基类的 `item_electric_first_aid_life_support` 在 oracle 版声明里就是这三项。**这 5 个声明不是 oracle 的实测值**，要实测就在 NeoForge 那边装上 Curios 重跑 oracle。
- 物品定义和模型（`assets/mio_icif/items/item_trinket_*.json`）搬运时就有。
- 饰品的行为（槽位、充电、效果）在阶段 4 `common/item`。

### 7.4 7 个 `data/minecraft` 非标签文件（已改到 `mio_icif`）

**规则**（已查证，仍成立）：native 模组和内容模组用同一套命名空间检查（horizon `crates/horizon-mod-package/src/content.rs:66` `check_namespace`）。允许的只有：

- 自己的命名空间（`mio_icif` 和清单 `namespaces` 里列的；`minecraft`、`c`、`horizon` 不能列）；
- `data/minecraft/tags/`、`data/c/tags/`；
- `data/horizon/tags/block/villager_secondary_poi/<职业>.json`；
- `assets/minecraft/atlases/`。

| 原文件（`data/minecraft/`） | 新文件（`data/mio_icif/`） | 改了什么 |
|---|---|---|
| `recipe/cobblestone.json` | `recipe/cobblestone.json` | 配料从 `{"item": ...}` 改成 26.3 的字符串。8 石粉 + 1 沙砾 → 圆石。配方 ID 变成 `mio_icif:cobblestone` |
| `recipe/obsidian.json` | `recipe/obsidian.json` | 同上。2 水单元 + 2 岩浆单元 → 黑曜石 |
| `recipe/sticky_piston.json` | `recipe/sticky_piston.json` | 配料改成 `"#c:slime_balls"`、`"minecraft:piston"`。Java 版是**覆盖**原版配方，Horizon 做不到（缺口 12），现在是和原版配方并存的一条新配方 |
| `advancement/recipes/building_blocks/cobblestone.json`、`obsidian.json` | 同路径 | 里面的配方 ID 改成 `mio_icif:cobblestone`、`mio_icif:obsidian` |
| `advancement/recipes/redstone/sticky_piston.json` | 同路径 | 配方 ID 改成 `mio_icif:sticky_piston` |
| `advancement/recipes/misc/diamond.json` | 同路径 | 只换了命名空间。它解锁的 `mio_icif:industrial_diamond_to_diamond` 在仓库里 |

说明：

- 26.3 的配方写法照仓库里工具升级过的文件（`industrial_diamond_to_diamond.json`、`shaped_156_wrench.json`）。进度文件的写法和仓库里工具搬来的同类文件（`advancement/recipes/tools/item_tool_bronze_axe.json`）相同，没有要升级的地方。
- 配料用到的 `resource/item_stone_dust`、`cell/item_cell_water`、`cell/item_cell_lava`、`normal/item_industrial_diamond` 都有声明。
- 粘性活塞：仓库的 `data/c/tags/item/slime_balls.json` 只往标签里加了粘性树脂。原版粘液球在不在 Horizon 的 `c:slime_balls` 里没查。在的话新配方收粘液球和树脂；不在的话新配方只收树脂，粘液球走原版配方。两种情况玩家能做出的东西都和 Java 版相同。
- 进度的 ID 也从 `minecraft:recipes/...` 变成了 `mio_icif:recipes/...`，旧存档里这 4 条进度的完成记录对不上。影响只是配方书里这几条配方要重新解锁。
- `data_pack_files` hook 能不能推 `minecraft:` 路径没有验证（PORTING.md“待确认”）。能的话缺口 12 可以原样覆盖。

### 7.5 其他命名空间的 12 个文件（没动）

| 文件 | 内容 | 处理 |
|---|---|---|
| `data/neoforge/data_maps/item/furnace_fuels.json` | 橡胶树叶、树苗燃烧时间 100 | 文件不能带，Horizon 也没有 `furnace_fuels` 的读取器。26.3 的燃烧时间来自物品的 `cooking_fuel` 组件，组件格式没确认，本次没加。1.2 剩余 |
| `data/neoforge/loot_modifiers/global_loot_modifiers.json` | 8 个全局战利品修改器的清单 | 缺口 11 |
| `data/curios/tags/item/{back,belt,charm,head,necklace,ring}.json` | 哪些物品能放进哪个 Curios 槽 | 文件不能带。内容要：做模组装备槽时（阶段 4）写成 `data/mio_icif/tags/item/` 下自己的标签或写进代码。Java 的 `PlayerFeedbackGameTests.earmuffsAreWornOnTheHead` 断言 `curios:head`，移植时要换 |
| `data/forge/tags/item/milk.json` | 奶瘤加入旧的 `forge:milk` | 不要。`data/c/tags/item/milks.json` 已搬 |
| `data/enderio/...`、`data/ars_nouveau/...`、`data/industrialforegoing/...` | 不让别的模组把僚机装瓶 | 不要 |

不建议在清单的 `namespaces` 里列 `curios`：那等于声明我们拥有这个命名空间。

## 8. unreadable 的 2 个文件

| 文件 | 报告的原因 |
|---|---|
| `assets/mio_icif/textures/README.md` | `is not a plain assets/ or data/ path` |
| `assets/mio_icif/textures/TEXTURE_REQUIREMENTS.md` | 同上 |

文件名有大写字母，包里的路径每一段只能用 `[a-z0-9_.-]`（`content.rs` 的 `check_path`）。内容是给美工的贴图需求说明，不需要搬。

## 9. `cargo horizon-mod check`

本次跑了 4 次（改完形状和 outside 的文件之后、19 件护甲之后、另外 11 件护甲之后、饰品声明和机器外壳声音之后），都通过：

```
Singularity Iteration uses 33 items of the API (1 capability, 5 fields or variants, 1 hook, 2 hook arguments, 1 macro, 5 methods, 4 traits, 14 types). Made for f1bb66f.
Nightly compatibility: portable. ...
```

这个命令检查代码编译、包规则和 API 使用。**它不加载内容**：声明字段拼错、组件格式不对、配方读不了，它都不报。本次改的声明字段都对着 `content.rs` 的结构体和 `content-mods.md` 的例子写，但没有被任何工具验证过。验证要进游戏（`--dev-mod`）或跑阶段 1.3 的 harness。

## 10. 本次会话改了哪些文件

新增 17 个：

- `data/mio_icif/recipe/`（8）：`cobblestone.json`、`obsidian.json`、`sticky_piston.json`、`shaped_206_electric_fire_proof_necklace.json`、`shaped_207_energy_crystal_belt.json`、`shaped_208_lapotron_crystal_belt.json`、`shaped_209_electric_flight_ring.json`、`shaped_210_electric_life_support_ring.json`
- `data/mio_icif/advancement/recipes/`（4）：`building_blocks/cobblestone.json`、`building_blocks/obsidian.json`、`redstone/sticky_piston.json`、`misc/diamond.json`
- `data/mio_icif/horizon/item/`（5）：`item_trinket_{fire_proof_necklace,energy_crystal_belt,lapotron_crystal_belt,flight_ring,life_support_ring}.json`

修改 35 个声明：

- `data/mio_icif/horizon/block/`（5）：`block_electric_light.json`、`produce/block_mining_pipe.json`、`produce/block_mining_tip.json`、`producer/block_machine_hull_basic.json`、`producer/block_machine_hull_advanced.json`
- `data/mio_icif/horizon/item/armor/`（29）：除 `item_soundproof_earmuffs.json` 外的全部 `item_armor_*.json`
- `data/mio_icif/horizon/item/normal/item_solar_helmet.json`（1）

文档：`docs/carry.md`（本文件）、`PORTING.md`。

## 11. 还剩什么

1.1 的遗留：

1. **905 个配方搬回**（6.2）。一条 `rsync`，等用户跑。
2. **157 个没升级的原版类型配方** + 5 个饰品配方：等 `ingredient` hook 原型，确定 26.3 下自定义配料怎么写。

1.2 还没做的：

1. **224 个方块的注册**（3.2）。先定走数据（`state_properties`）还是代码（`BlocksEvent`），再补硬度等属性。属性要么从 facts.json 读，要么从 `mio_icif_blocks.java` 读。注册完 228 个物品和 229 个配方跟着能用。
2. **16 个流体改成流体声明**（3.3），删掉现在的 16 个方块声明和 16 个桶声明。
3. **机器声**（4.4）：`sound_type` Part，14 个已声明方块 + 以后的机器。
4. **护甲外观**（4.3）：装备资源 + 贴图搬位置。
5. **电灯**（4.2）：手持时的轮廓、不可替换、粒子。
6. **告示牌的 `wall_block`**（3.3）：等用户决定。
7. **没读过行为的类**：`mio_icif_block_bronze`、`mio_icif_block_fence_iron`、合金门、合金玻璃、辐照玻璃板、13 个橡胶木方块类、两个矿石类。
8. **橡胶树叶和树苗的燃烧时间**（7.5）。

给下一次会话的提醒：

- **facts.json 要先格式化**，否则 agent 读不了。例如 `python3 -m json.tool facts.json > facts.pretty.json`（用户跑）。格式化后每个方块的每个状态占若干行，可以按 ID grep。
- **oracle 最好重跑两处**：装上 Curios（5 个饰品的实测值）；准备好 prepared 26.3 资源再跑 carry（工具才能拿到原版物品表，物品声明会和模板比对，护甲才会写 `equippable`）。重跑 carry 会覆盖 `data/mio_icif/horizon/`，本次手改的 35 个声明和新增的 5 个饰品声明要重新对一遍；本文件第 10 节是清单。
- 要向 horizon 报的工具问题现在有四个（都没报，清单也在 PORTING.md）：`unregistered_recipes` 只读一层目录（6.2）；材料没有注册 ID 的护甲既不写 `equippable` 也不报差异（4.3）；没有 prepared 资源时原版材料的护甲被报成“no equipment asset”，报告里看不出原因是缺资源（4.3）；工具不比也不写模板带来的行为，如告示牌的 `wall_block`、树苗的树种、流体方块（3.3）。本仓库不能改 horizon。
