# 包依赖与移植顺序（PORTING.md 阶段 0.2）

Java 源：`/Users/shadow22/code/Singularity-Iteration/src/main/java/com/miophas/singularity_iteration/`（下文 `J/`），`mio_icif` 0.1.11.354。
前置：`docs/inventory.md`（阶段 0.1）。本文件只回答三件事：包之间谁依赖谁、哪里成环、按什么顺序移植。

## 1. 方法和局限

- 只用内置 grep 统计，没有跑脚本。每个数字是**匹配行数**，不是文件数。
- 两种匹配都算依赖：
  - `import com.miophas.singularity_iteration.<包>.…`
  - 代码里直接写全限定名（FQN）。这个代码库大量使用 FQN（例如 `com.miophas…common.advancement.SiAdvancements.grant(...)`），只数 import 会漏掉一批边。
- 第 3 节的表按“目标包 T 被谁引用”统计，搜索整棵源码树，排除 T 自己和 `common/client`（client 单独看）。
- grep 单次最多返回 100 行。被截断的格子写 `≥N` 或“多”，不是精确值。
- 匹配包含注释和字符串里的类名（例如 `{@link …}`、`Class.forName("…")`），占比很小，没有剔除。
- **没有逐格测量的部分**（只做了抽样）：`block`、`blockentity`、`item`、`menu`、`network`、`registry`、`client` 这几个大包**作为目标**时被谁引用（它们被几乎所有包引用，逐格统计超出 grep 上限）；`core/runtime`、`core/prefab`、`core/platform` 对 `core/api` 的引用行数（0.1 清单已确认基类实现 api 接口，这里没有计数）。这些格子在下文标“抽样”或“未计数”。

## 2. 结论（先看这里）

1. **`core` 不引用 `common`**：在 `J/core` 里搜 `singularity_iteration.common.` 结果为 0，和 Java 仓库的 `checkCoreArchitecture` 一致。`core` 整体是底层。
2. **`core` 内部是一个环**：`runtime ↔ prefab ↔ platform` 互相引用，`api` 也有 2 行反向引用 `runtime`。不能按“api → runtime → prefab → platform”一包一包移植，要按第 5 节拆开。
3. **`core/runtime` 的子包基本互相独立**：`reactor`、`radiation`、`world`、`crop`、`uu`、`multiblock` 没有被 `core` 里其他部分引用（只有 `radiation → reactor` 1 行、`prefab/crop → runtime/crop` 1 行）。所以阶段 2 只需要移植 `runtime/energy`（+ `processing`、`upgrade`、`machine`），其余子包跟着各自的功能阶段走。
4. **`common` 里按“种类”分的包是一个大环**：`registry`、`block`、`blockentity`、`menu`、`item`、`network` 加上入口类 `Singularity_Iteration`。不能按 Java 包顺序移植，要按**功能纵切**（一台机器 = 方块 + 方块实体 + 菜单 + 屏幕 + 配方一起做）。Horizon 的 Part 模型本来就把方块和方块实体行为放在一起。
5. **真正的叶子包很少**：`fcs`（零依赖）、`tuning`（只引用入口类）、`area` 的 `WorkArea` 类型、`future` 的价格模型、`energy` 里的物理公式、`fusion/FusionPlasma`。这些可以随时并行移植并单测。
6. **“先能玩起来”需要把一部分客户端提前**：打粉机屏幕依赖 `menu`、`processing.ProcessStatus` 和 `client/suit/FcsDraw`（GUI 基础绘制库放在 suit 目录下）。阶段 5 不能整体留到最后，GUI 基础库和基础机器屏幕要跟阶段 3 一起做。
7. **被 API 缺口卡住的包都在依赖图的上层**（`exchange`、`armory`、`suit` 的视觉部分、`builder`、`world` 的橡胶树、`guide`），往后放不会卡住底层。

## 3. 实测数据

### 3.1 core 内部

| 从 → 到 | 行数 | 具体是什么 |
|---|---:|---|
| `core/*` → `common/*` | 0 | 无 |
| `api` → `runtime` | 2（FQN） | `api/item/IEnergyDistributable` 的默认方法调用 `runtime.energy.DirectItemCharging` |
| `api` → `prefab` | 2 | 只在 javadoc 的 `{@link}` 里，不是真依赖 |
| `runtime` → `prefab` | 25 | `inventory.MachineItemHandler`（`runtime/processing` 5 个类、`runtime/energy` 5 个类）、`blockentity.AbstractEnergyBlockEntity` / `AbstractEnergyStorageBlockEntity` / `MultiblockEnergyCore|Part` / `MachinePresentation`、`component.EnergyComponentHost`、`item.EmergencyChargePolicy` |
| `runtime` → `platform` | 7 | `IndependentSiEnergy` → `PlatformTopology`、`SmallBlastField`、`IndependentTransformerBlockEntity`、`IndependentSpecialCableBlockEntity`；`FECompatTile` → `EnergyCompatibility`；`BatteryBridge` → `CoreDataComponents` |
| `prefab` → `runtime` | ≥19（只数了 import） | `runtime.energy`：`CustomEUEnergyStorage`、`grid.*`、`EnergyNetGlobal`、`ContainerToTank`、`FeLedger`、`IndependentSiEnergy`、`EnergyPackCharging`、`WaterEntityQueryCache`；`runtime.upgrade`：`MachineUpgradeStats`、`StandardProcessingTiming`；`runtime.processing.FluidTransferBuffer`；`runtime.crop.CropGrowthMath` |
| `prefab` → `platform` | 4 | `CoreDataComponents`（电池、电力护甲）、`CoreSounds`（加工机、导线） |
| `platform` → `runtime` | 6 | `runtime.energy.engine`：`ConductorRegistry`、`NetworkCell`、`EnergyAmount`、`TransformerAccounting`、`ProtectionRelay`；`GridAlarms` |
| `platform` → `prefab` | 4 | `CoreCapabilityRegistration` 引用 4 个基类 |
| `mixin` → `platform` | 2 | `IndependentCableFactory`、`IndependentTransformerFactory` |
| `runtime`/`prefab`/`platform` → `api` | 未计数 | 基类实现 api 接口（见 inventory.md 的 core/prefab 一节） |

`core/runtime` 子包之间（只数 import，排除子包自身）：

| 被引用的子包 | 被 core 里谁引用 |
|---|---|
| `runtime/energy` | `prefab`（14）、`platform`（6）、`runtime/processing`（1）、`runtime/machine`（1）、`runtime/TickMarks`（1） |
| `runtime/upgrade` | `prefab/blockentity`（3） |
| `runtime/processing` | `prefab/component`（1） |
| `runtime/machine` | `runtime/generator`（1） |
| `runtime/heat`、`runtime/kinetic` | `runtime/energy`（各 1）、`runtime/reactor` → `heat`（1） |
| `runtime/reactor` | `runtime/radiation`（1：`BlastInput`） |
| `runtime/crop` | `prefab/crop`（1） |
| `runtime/radiation`、`world`、`uu`、`multiblock`、`sync`、`diagnostics`、`capability`、`fluid`、`generator` | 无 |

`common` 对 `core/runtime` 独立子包的引用（不含 `client`、`blockentity`）：

| core 子包 | common 里的使用方 |
|---|---|
| `runtime/reactor` | `common/reactor`（12）、`common/fusion`（3）、`item/reactor`（1）、`bootstrap`（1） |
| `runtime/uu` | `common/processing`（32，在 `Uu*`、`scanner/*`、`IndependentScanSession`、`StoredPattern` 里）、`menu/producer/ScannerElcMenu`（2）、`command`（1） |
| `runtime/multiblock` | `common/multiblock`（3）、`service`（2） |
| `runtime/world` | `block/environment`（2：橡胶木）、`item/tools`（2：风速计）、`service`（1） |
| `runtime/radiation` | `event/mio_icif_RadiationBlockManager`（1） |

### 3.2 common：每个功能包被谁引用

排除目标包自己和 `client`。“入口”= `Singularity_Iteration.java`，“Config”= `Singularity_Iteration_Config.java`。

| 目标包 T | 引用 T 的包（行数） | 备注 |
|---|---|---|
| `fcs` | suit 7 | client 另有 7 |
| `tuning` | blockentity 3、item 3、armory 2 | `SiTuningValues` |
| `area` | blockentity 多（12 个方块实体实现 `WorkAreaProvider`，全是 FQN）、item 2、network 2 | |
| `advancement` | suit 5、item 3、armory 2、block 1、blockentity 1、入口 1 | 几乎全是 `SiAdvancements.grant`；`block/mio_icif_entity_block`（所有机器方块的基类）也调用 |
| `effect` | blockentity 2、block 1、item 1、util 1、入口 1 | `mio_icif_effects.RADIATION` |
| `event` | blockentity 5、util 1、item 1、suit 1、入口 1 | 几乎全是 `mio_icif_DamageTypes`，另有 `WrenchHarvest` |
| `particle` | 入口 1 | |
| `guide` | item 1（创造物品栏） | |
| `world` | 入口 3、registry 1 | |
| `flight` | network 3 | |
| `split` | compat 3、network 2 | 只有 SlashBlade 联动在用 |
| `machine` | blockentity 15、network 6、builder 1、menu 1、integration 1 | `Miner*` 给矿机，`ClientRunState` 给风/水动能机和 Builder |
| `energy` | blockentity ≥60（`generator/*` 为主）、menu ≥7、Config 4、入口 5、integration 5、network 3、bootstrap 2、block 1、item 1、command 1、registry 1 | 被截断；物理类（`*Physics`、`GeneratorOutput`、`SolarProfile`、`EngineGovernor`、`Recorder`）占绝大多数 |
| `processing` | blockentity ≥75（`producer/*`）、network 6、item 5、integration 4、menu 3、command 2、入口 2 | 被截断；`ProcessStatus`、`Comminution`、`Pressing`、`SiMaterials` 给基础机器，`Uu*`/`scanner`/`Replication*` 给扫描仪和复制机 |
| `multiblock` | blockentity 18、block 10、service 3、bootstrap 2 | |
| `reactor` | blockentity 31、item 8、block 4、menu 3、bootstrap 2、command 1、fusion 1、event 1 | |
| `fusion` | blockentity 4、multiblock 2、builder 1、menu 1 | |
| `crop` | block 10、event 4、blockentity 2、item 1、menu 1 | |
| `entity` | item 8、入口 4、blockentity 2、block 1 | |
| `logistics` | item 1、入口 1 | 自带注册表，几乎独立 |
| `builder` | network 12、item 1、入口 1 | |
| `future` | exchange 29、blockentity 12、item 7、command 5、menu 4、network 3 | |
| `exchange` | command 28、blockentity 25、menu 17、item 5、network 4、future 4、registry 3、integration 2、block 1、processing 1、bootstrap 1 | |
| `suit` | armory ≥70、item 21、registry 9、menu ≥8、Config 6、event ≥6、util 3、recipe 3、network 3、effect 1、compat 1、入口 1 | 被截断；引用方名单是完整的（第二次查询排除已知包后只剩 item） |
| `armory` | compat 27、suit 16、network 15、integration 4、registry 3、item 3、mixin 3、Config 2、builder 1、block 1（字符串）、入口 1 | |
| `integration` | item 4、block 3、入口 3、exchange 2、bootstrap 1、menu 1、blockentity 1 | 多数是 `Class.forName` 字符串或 `AE2Compat` |
| `service` | bootstrap 9 | |
| `bootstrap` | 入口 1 | |
| `command` | 入口 11 | |
| `compat` | 入口 1 | |
| `mixin` | 无 | |
| `client` | network 11、mixin 10、item 6、compat 3、integration 3、block 2、armory 1、flight 1、suit 1 | 服务端代码反向调用客户端，共 38 行，见 4.9 |

### 3.3 common：小包向外引用了什么

只测了打算早做的包。目标只列 `common` 内的包；它们都还引用 `core/*`。

| 包 | 向外引用（行数） | 说明 |
|---|---|---|
| `fcs` | 无 | 不引用任何项目内的包 |
| `tuning` | 入口 1 | |
| `area` | 入口 1、network 1 | `AreaPreviewService` → `network.AreaPreviewPacket`（network 也引用 area，小环）；`WorkArea`、`WorkAreaProvider` 无项目内依赖 |
| `future` | Config 9、入口 2、exchange 4 | 不引用 registry / util / item（import） |
| `energy` | blockentity 5、入口 1 | `OwnedChunkTickets`、`ChunkLoaderPolicy` → 区块加载器；`PowerDiagnosis` → `wiring/terminal`；`ElectricMotorKinetics` → 电动机。其余物理类无项目内依赖 |
| `machine` | 入口 3、util 2、blockentity 1 | `MinerFxPacket` → 高级矿机 |
| `util` | suit 3、item 2、effect 1、event 1、入口 1 | 不引用 registry |
| `recipe` | 不引用 block / blockentity / menu / network / client / 任何功能包（import）；suit 3（FQN，`ChargeCarryingRecipe`） | 对 `item`、`registry`、`util` 的引用没有计数 |
| `processing` | recipe 25、blockentity 5、item 3、入口 4、block 1、exchange 1、Config 1 | 只数了 import。`UuMachineRecipes` 引用几乎所有配方类型；`ScannerEstimates` → `exchange.ItemMatch` |
| `reactor` | blockentity 5、item 5、registry 5、block 4、入口 4、network 2、Config 1 | |
| `multiblock` | block 31、blockentity 6、fusion 2 | 校验器直接引用具体方块类；对 registry / util 的引用没有计数 |
| `event` | suit ≥6、item 4、crop 3、block 2、blockentity 1、network 1、reactor 1 | 对 registry / util 的引用没有计数 |
| `fusion` | blockentity 2、item 1、registry 1、reactor 1 | `FusionDemo` → 方块实体和物品；`FusionStructure` → `registry.mio_icif_blocks`；`FusionBlanket` → `reactor.ReactorInventory`；`FusionPlasma` 无项目内依赖 |

### 3.4 抽样：一台基础机器（打粉机）的四个文件

这是“先能玩起来”要闭合的最小依赖集合。

| 文件 | 引用 |
|---|---|
| `block/producer/mio_icif_block_powder_elc` | `registry.mio_icif_block_entities`、`blockentity.producer.mio_icif_powder_elc`、`block.mio_icif_entity_block`（基类，内部调用 `advancement.SiAdvancements`） |
| `blockentity/producer/mio_icif_powder_elc` | `registry.mio_icif_block_entities`；`core.prefab`：`AbstractProcessingMachineBlockEntity`、`AbstractStandardMachineBlockEntity`、`SlotLayout`；`core.api…CableTier`；`recipe`：`mio_icif_ModRecipes`、`mio_icif_PowderRecipe`、`mio_icif_SingleItemRecipeInput`；FQN：`processing.Comminution`、`ProcessStatus`、`SiMaterials` |
| `menu/producer/PowderElcMenu` | `menu.MergedSlots`、`menu.base.mio_icif_machine_menu`、`registry.mio_icif_menus`、`blockentity.producer.mio_icif_powder_elc` |
| `client/screen/mio_icif_gui_powder_elc` | `menu.MergedSlots`、`menu.producer.PowderElcMenu`、`processing.ProcessStatus`、`client.suit.FcsDraw` |

其他抽样（证明“种类包”互相引用）：`network` 的包类引用 `blockentity` 和 `menu`（`[A-F]*.java` 里 14 行）；`item/tools` 的扳手引用 `blockentity`（7 行）；`blockentity/batbox` 引用 `menu` 和 `block`；`registry/mio_icif_data_components` 引用 `item.component`、`suit`、`exchange`、`armory.blade`。

## 4. 依赖图

### 4.1 core

```mermaid
graph TD
  api["core/api<br/>接口、CableTier、事件"]
  engine["core/runtime/energy/engine + grid<br/>拓扑、分配（纯算法）"]
  rtenergy["core/runtime/energy 其余<br/>IndependentSiEnergy、CustomEUEnergyStorage"]
  rtproc["core/runtime/processing、upgrade、machine"]
  rtleaf["core/runtime 独立子包<br/>reactor、radiation、world、crop、uu、multiblock、heat、kinetic"]
  prefab["core/prefab<br/>方块实体基类、MachineItemHandler"]
  platform["core/platform<br/>PlatformTopology、组件、声音、capability 注册"]
  mixin["core/mixin"]

  rtenergy --> engine
  rtenergy --> api
  prefab --> api
  platform --> api
  rtleaf --> api
  rtproc --> rtenergy
  prefab --> rtenergy
  prefab --> rtproc
  rtenergy -. "25 行，成环" .-> prefab
  rtproc -. "MachineItemHandler，成环" .-> prefab
  rtenergy -. "7 行，成环" .-> platform
  platform --> engine
  platform --> prefab
  prefab -. "4 行，成环" .-> platform
  api -. "2 行，成环" .-> rtenergy
  mixin --> platform
```

实线是正常方向，虚线是造成环的反向边。

### 4.2 common（功能包层面）

`K` 代表互相成环的种类包：`registry`、`block`、`blockentity`、`menu`、`item`、`network` 和入口类。箭头表示“依赖”。

```mermaid
graph TD
  core["core/*"]
  K["K：registry、block、blockentity、menu、item、network、入口"]
  leaf["fcs、tuning、area"]
  util["util"]
  recipe["recipe"]
  energy["energy（物理公式）"]
  machine["machine"]
  processing["processing"]
  multiblock["multiblock"]
  reactor["reactor"]
  fusion["fusion"]
  crop["crop"]
  entity["entity"]
  logistics["logistics"]
  future["future"]
  exchange["exchange"]
  suit["suit"]
  armory["armory"]
  builder["builder"]
  small["effect、event、advancement"]
  top["command、service、bootstrap"]
  late["integration、compat、mixin、split"]
  client["client"]

  K --> core
  K --> leaf
  K --> util
  K --> recipe
  K --> energy
  K --> machine
  K --> processing
  K --> multiblock
  K --> reactor
  K --> fusion
  K --> crop
  K --> entity
  K --> future
  K --> exchange
  K --> suit
  K --> small
  recipe --> core
  processing --> recipe
  fusion --> reactor
  multiblock --> fusion
  builder --> fusion
  exchange --> future
  future -.-> exchange
  processing -.-> exchange
  armory --> suit
  suit -.-> armory
  suit --> leaf
  armory --> leaf
  builder --> armory
  util -.-> suit
  small -.-> suit
  recipe -.-> suit
  energy -.-> K
  machine -.-> K
  processing -.-> K
  multiblock -.-> K
  reactor -.-> K
  fusion -.-> K
  small -.-> K
  top --> K
  top --> exchange
  top --> reactor
  late --> armory
  late --> suit
  client --> K
  client --> suit
  K -.-> client
```

## 5. 环形依赖和要先拆开的地方

每条写：证据 → Rust 里怎么拆。拆法只是把同一份逻辑放到不同模块，不改变行为。

### 5.1 入口类、配置和所有包

- 证据：连“叶子”包也 import `Singularity_Iteration`（取 `MODID`、`LOGGER`；`tuning`、`area`、`machine`、`energy`、`processing`、`reactor`、`future` 都有）。`Singularity_Iteration_Config` 反过来调用 `energy.GeneratorOutput.define/bind`、`suit.nano.NanoConfig`、`suit.core.CoreConfig`、`suit.quantum.QuantumConfig`、`armory.WingmanConfig`。
- 拆法：`src/consts.rs` 放 `MOD_ID`（值只来自 `horizon-mod.toml`）；每个模块有自己的 `config.rs`，定义自己的配置项，`lib.rs` 的 `register_configs` 依次调用。配置项的键名和默认值保持和 Java 的 COMMON 配置一致。

### 5.2 registry 和所有包

- 证据：所有内容包引用 `registry.mio_icif_blocks|block_entities|menus|data_components|sounds`；`registry` 反过来引用它注册的每个类，还引用 `suit.InstalledModules`、`suit.SuitPalette`、`exchange.IdCardData`、`armory.blade.BladeCore`（数据组件的 codec）、`world.feature.WorldGeneration`、`energy.MekanismStrictEnergyBridge`。
- 拆法：ID 常量放叶子模块（例如 `src/ids.rs`，只有字符串和句柄，不引用任何模块）；数据组件的类型和 codec 放在所属功能模块；注册动作集中在 `lib.rs`（AGENTS.md 已规定）。能数据驱动的方块和物品走 `data/`，根本不进这个环。

### 5.3 core：runtime ↔ prefab ↔ platform，api → runtime

- 证据见 3.1。
- 拆法（自下而上）：
  1. `api` 的值类型（`CableTier`、`EnergyPacketPolicy`、`MachineStatus`）先做。`IEnergyDistributable` 的默认方法改成 `energy` 模块里的自由函数，`api` 不再反向依赖。
  2. `runtime/energy/engine` + `grid`：纯算法，只依赖 `api` 的值类型。
  3. 两个被上下两边共用的数据结构下沉到引擎旁边：`CustomEUEnergyStorage`（EU 储能）和 `MachineItemHandler`（机器物品栏）。它们是 `runtime → prefab` 25 行里的主体。
  4. `IndependentSiEnergy` 里对基类的 `instanceof AbstractEnergyBlockEntity` / `AbstractEnergyStorageBlockEntity` / `MultiblockEnergyCore` 判断改成 trait（端点自己声明是源、汇还是储能）。
  5. `platform` 拆成两半：`PlatformTopology` 和 `Independent*BlockEntity` 是引擎的一部分，和引擎同一个模块；`CoreDataComponents`、`CoreSounds` 只是 ID，进 `ids`；`CoreCapabilityRegistration` 进 `lib.rs`。
  6. `prefab` 的方块实体基类变成 Rust 结构体 + trait，最后做。
- 结果：阶段 2.2 和 2.3 必须一起做，不能分开验收。

### 5.4 block ↔ blockentity ↔ menu ↔ network ↔ item

- 证据见 3.4。
- 拆法：不按种类分模块，按功能纵切。一台机器的 `BlockPart`、`BlockEntityPart`、`MenuPart`、屏幕、专用网络包放在同一个模块（或相邻文件）里。共享基类先做：`block/mio_icif_entity_block`、`menu/base/*`、`menu/slot/*`、`menu/MergedSlots`。
- 每个模块自己注册网络包（`pub fn register_payloads`），`lib.rs` 汇总；不再有 `mio_icif_Network` 那样引用所有包的中心文件（它直接引用 `future`、`flight`、`builder`、`machine`、`split`、`suit`、`armory`、`exchange`、`processing`、`energy`）。

### 5.5 energy ↔ blockentity

- 证据：`blockentity/generator/*` 大量引用 `energy` 的物理类；`energy` 里 4 个类反向引用具体方块实体（见 3.3）。
- 拆法：`src/energy/` 只留物理公式和 `GeneratorOutput`（纯函数，最早做）。`ChunkLoaderPolicy`、`OwnedChunkTickets` 移到区块加载器的模块；`PowerDiagnosis` 移到能量终端的模块；`ElectricMotorKinetics` 移到动能机的模块。

### 5.6 machine ↔ blockentity

- 证据：`machine.MinerFxPacket` → `blockentity.producer.mio_icif_advanced_miner_elc`，矿机又引用 `machine.Miner*`。
- 拆法：`MachineStatus*`、`ClientRunState` 留在 `src/machine/`（阶段 3 早期）；`Miner*` 全部移到矿机模块。

### 5.7 processing ↔ recipe / blockentity / item，processing → exchange

- 证据：`blockentity/producer/*` 引用 `processing.ProcessStatus` 等；`processing.UuMachineRecipes` 反向引用 4 个方块实体类和几乎所有配方类型；`processing.scanner.ScannerEstimates` → `exchange.ItemMatch`。
- 拆法：`processing` 拆成两块，时间上相差很远：
  - 基础：`ProcessStatus`、`Comminution`、`Pressing`、`SiMaterials`。只依赖配方类型，阶段 3.3 最先做。
  - UU：`Uu*`、`scanner/*`、`Replication*`、`StoredPattern`、`NetworkCopies` + `core/runtime/uu`。依赖全部配方类型，等阶段 3.3 的机器都完成后再做。
  - `exchange.ItemMatch` 下沉成两边都能用的小工具，避免 UU 定价等经济系统。

### 5.8 reactor ↔ block / blockentity / item，fusion → reactor

- 证据：`reactor.ChamberTopology` 引用具体方块类；`reactor.ReactorBlastEffects` 引用 `blockentity/reactor` 的核爆调度器，后者又引用 `reactor.ExplosionWorkScheduler`；`reactor.ReactorInventory` 引用 `item.component`；`fusion.FusionBlanket` → `reactor.ReactorInventory` 和 `core.runtime.reactor.ReactorCycle`。
- 拆法：`src/reactor/` 一个模块包含 `core/runtime/reactor`、`common/reactor`、`item/reactor`、`block/reactor`、`blockentity/reactor` 和核反应堆发电机。内部顺序：`ReactorCycle`（纯）→ 组件数据和 `ReactorInventory` → `ReactorSimulation`（纯，可对照 GameTest）→ 方块实体 → 爆炸和落尘。核聚变在裂变之后。

### 5.9 multiblock ↔ block / blockentity，multiblock → fusion

- 证据：5 个校验器和 `BuiltinMultiblockControllers` import 具体方块类（31 行）；方块又 import `mio_icif_multiblock_manager`（10 行）；`BuiltinStructureBlueprints` 引用 `fusion.FusionStructure`。
- 拆法：`src/multiblock/` 只放通用部分（`mio_icif_multiblock_manager`、校验结果、`core/runtime/multiblock`）；每个结构的校验器跟结构所在的模块走（GESU/TESU → 储能，制造机 → 机器，油井 → 油井，流体反应堆 → 反应堆）。校验器按方块 ID 或标签匹配，不引用具体类型。

### 5.10 future ↔ exchange

- 证据：`exchange → future` 29 行；`future.MarketDayDriver` 和 `future.FutureCommoditySync` 反向引用 `exchange`（4 行 + FQN）。
- 拆法：同一阶段做。`future` 的价格模型和事件（只依赖配置）先做并单测；`MarketDayDriver` 归到 `exchange`。

### 5.11 suit ↔ armory

- 证据：`armory → suit` ≥70 行；`suit → armory` 16 行（`WingmanEntity`、`WingmanService`、`WingmanLinkage`、`WingmanCommandState`、`WingmanMode`）。
- 拆法：同一阶段做，先 suit 后 armory。suit 里和僚机有关的调用通过 trait 或回调注册，armory 没移植时为空实现。

### 5.12 底层小包反向引用上层

- 证据：`util.RadiationProtectionUtil` → `suit`（毒素过滤模块）和 `item.armor.hazmat`；`util.NuclearRadiationHandler` → `effect`、`event`；`effect.RadiationEffect` → `suit.nano.NanoEvents`；`event.*` → `suit`、`crop`、`reactor`、`item`、`block`；`recipe.ChargeCarryingRecipe` → `suit`；`item/armor` 的纳米、量子护甲 → `suit.core.LegacyArmor`、`suit.SuitPalette`。
- 拆法：
  - `util` 里和辐射有关的 3 个类归到辐射/反应堆模块；只有 `PacketLimits`、`PacketRateLimit`、`BlockEditPermission`、`FluidContainerSlots` 这类真正通用的留在 `src/util/`。
  - `event` 不作为一个模块移植。每个事件处理器归到对应功能模块，由 `lib.rs` 的 hook 分发。`mio_icif_DamageTypes`（数据驱动的键）进 `ids`。
  - 辐射防护、充电合成对 suit 的引用改成“防护判定提供者”的注册点；suit 移植前只有防化服一种提供者。
  - 纳米、量子护甲物品和 suit 一起做；阶段 3 只需要电池、升级、扳手等基础物品。

### 5.13 服务端代码 ↔ client

- 证据：非 client 代码有 38 行引用 `common.client`（`network` 的 11 个包处理器调用 `client.ClientPacketHandlers`，`item/tools` 6 行，`block/wiring` 2 行直接打开屏幕或挂客户端 tick，`mixin/client` 10 行，`integration/jade` 3 行）。
- 拆法：Horizon 里 S2C 包的处理函数在客户端侧注册，包的数据结构放在功能模块，处理函数放在该功能的客户端文件。不需要 Java 那种“FQN 延迟加载”技巧。
- client 内部还有一条：机器屏幕引用 `client.suit.FcsDraw`。GUI 基础绘制库（`FcsDraw`、`PixelCanvas`、`VanillaFrame`、`SiGuiTheme`、`GuiInk`）要作为独立的 `client/gui` 基础模块最先移植，不能等 suit。

## 6. 推荐移植顺序

原则：下层先做；同一层里先做“能玩”路径上的；被 API 缺口卡住的放到层内最后或整体后移。缺口编号对应 `docs/inventory.md` 末节。

### 第 0 层：零依赖，可随时并行（纯 Rust + 单测）

| 内容 | Java 来源 | 备注 |
|---|---|---|
| `consts`、`ids`、各模块 `config` 骨架 | 入口类、`registry/*` 的 ID、`core/platform` 的组件和声音 ID | 拆 5.1、5.2 的前提 |
| api 值类型 | `core/api/energy/storage/CableTier`、`EnergyPacketPolicy`、`machine/MachineStatus` 等 | 按需搬，不要一次搬完 276 个文件 |
| 电网引擎算法 | `core/runtime/energy/engine/*`（22）、`grid/*` | 性能重点；纯图算法 |
| 发电物理 | `common/energy/*Physics`、`GeneratorOutput`、`SolarProfile`、`EngineGovernor` | |
| 小工具 | `common/fcs`、`common/tuning`、`common/area`（`WorkArea` 类型）、`advancement/SiAdvancements.grant` | `tuning`、`area`、`grant` 在阶段 3 的机器里就会用到 |
| 纯模型（做早做晚都行） | `core/runtime/reactor/ReactorCycle`、`common/fusion/FusionPlasma`、`common/future` 价格模型、`core/runtime/uu` 求解器、`core/runtime/crop/CropGrowthMath` | 可以在主线等待时穿插做 |

### 第 1 层：能量框架（阶段 2）

顺序：`CustomEUEnergyStorage` + `MachineItemHandler` → `IndependentSiEnergy`（每维度电网、tick 编排）+ `PlatformTopology`（hook 胶水）→ `Independent*BlockEntity`（变压器、特殊导线）→ `prefab` 基类（能量、储能、导线、发电机）→ 电池物品基类和 `battery_energy` 组件。

- 开工第一件事：验证待确认缺口 17（hook 监听顺序，电网结算要在其他模组之后）和 `block_changed` 是否覆盖区块加载路径（inventory.md 的 core/mixin 一节）。这两项决定引擎胶水怎么写。
- 验收：FakeHost 里“源 → 导线 → 汇”的输送量和 Java GameTest 一致。

### 第 2 层：第一个可玩闭环（阶段 3）

目标：燃料发电机 → 锡线 → BatBox → 打粉机，能开 GUI。

1. 导线、BatBox 系列、变压器（`block/wire`、`block/energycontainer`、`block/transformer`、`blockentity/batbox`、`blockentity/mio_icif_wire`）。
2. 菜单基类 + GUI 基础库（`menu/base`、`menu/slot`、`MergedSlots`；`client/gui` 基础绘制，见 5.13）。**从阶段 3.4 和阶段 5 提前到这里。**
3. 最简单的发电机（燃料发电机、太阳能）+ 各自的菜单和屏幕。
4. 加工机基类（`prefab` 的 `AbstractProcessingMachineBlockEntity`、`AbstractStandardMachineBlockEntity`、`SlotLayout`；`core/runtime/processing`、`upgrade`、`machine`）+ 配方类型（`recipe`，不依赖方块）+ `processing` 基础部分 + 机器状态包（`machine.MachineStatus*`）。
5. 第一批机器：打粉机、电炉、提取机、压缩机；升级物品；扳手。
6. 之后按批次铺开：其余 `producer/*` 机器 → 其余发电机 → 热能/动能（`core/runtime/heat|kinetic`、`huentity`、`kuentity`）→ 储罐、储物箱、管道（`build`、`pipe`）。

- 缺口影响：缺口 12（`charge_carrying` 合成继承电量）影响电池升级合成，有临时方案，不阻塞；缺口 2（SavedData）影响 `WindSim`，新档不受影响；数据槽“拆两个 16 位”是否还需要，在第 2 步原型验证。

### 第 3 层：进阶系统（阶段 4）

按依赖排序，同一行内从左到右：

| 顺序 | 内容 | 依赖 | 卡在哪个缺口 |
|---|---|---|---|
| 4.1 | `multiblock`（通用部分）→ GESU、TESU、大型制造机、油井 | 第 2 层 | 无 |
| 4.2 | `effect` + 辐射（`core/runtime/radiation`、`util` 的辐射类）→ `reactor` → `fusion` | 4.1（流体反应堆、托卡马克是多方块） | 缺口 2（事故记录、落尘存档，新档不受影响） |
| 4.3 | `crop`（+ `core/runtime/crop`、`prefab/crop`） | 只依赖第 2 层，可和 4.1、4.2 并行 | 待确认 16（作物模型） |
| 4.4 | `logistics`、`entity`、`world` | 第 2 层 | `entity`：待确认 13（投射物、电动船）；`world`：缺口 5（橡胶树外形） |
| 4.5 | `item` 的工具和基础护甲、`flight` | 第 1 层的电池/工具基类 | 待确认 11（工具菜单） |
| 4.6 | `processing` 的 UU 部分（扫描仪、复制机、`core/runtime/uu`） | 阶段 3 的全部配方类型 | 无 |
| 4.7 | `future` + `exchange` | 4.6（`ScannerEstimates` 共用 `ItemMatch`） | **缺口 1（硬币堆叠 9999，需用户决定）**、缺口 2、待确认 11、14 |
| 4.8 | `suit` → `armory`（+ 纳米/量子护甲物品、`fcs`） | 4.5 | 待确认 13（Wingman AI）；视觉部分：缺口 8、9、待确认 15 |
| 4.9 | `builder` | 4.2（核聚变蓝图）、4.8（`RtsDroneAssist` → `armory`，可选） | 缺口 6（读游戏目录） |
| 4.10 | `advancement` 的 `CleanEnergy`、`command`、`service` + `bootstrap` | 它们引用的所有系统（`command` 引用 `exchange`、`future`、`reactor`、`processing`、`energy`） | 待确认 18（附属 API 暴露） |

4.7、4.8、4.9 是缺口最集中的三项，也正好在依赖图最上层，放在最后不影响别的系统。

### 第 4 层：客户端其余部分（阶段 5）

GUI 基础库和各机器屏幕已经跟着第 2、3 层做完。这里剩下：HUD、方块实体渲染器、粒子、世界特效、配方查看器集成、手册（缺口 7）。

### 第 5 层：兼容和收尾（阶段 6）

`integration`、`compat`、`mixin`、`split`（`split` 只被 SlashBlade 联动和网络注册引用，随 `compat` 一起跳过）。

## 7. 还没测的

- 大包向外的完整引用（`block`、`blockentity`、`item`、`menu`、`network`、`client`、`armory`、`suit`、`exchange`、`crop`、`builder`、`entity`、`integration`）。它们对功能包的引用可以从 3.2 反推；对彼此的引用只有抽样。做到对应阶段时，对具体子目录再跑一次 grep 即可。
- `block`、`blockentity`、`menu` 的子目录（`generator`、`producer`、`reactor`、`batbox` 等）之间有没有横向引用。阶段 3.3 分批前需要查，决定机器的分批顺序。
- `recipe` 对 `item`、`registry`、`util` 的引用行数。
