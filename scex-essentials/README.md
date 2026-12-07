# SCEX Essentials

专为 **[Horizon](https://github.com/rianfalltwilight-lab/horizon)**（纯 Rust 实现的 Minecraft: Java Edition `26.3` 平台）打造的 **100% 纯 Rust 服务端基础与管理模组**（`id = "scex_essentials"`）。

以 **FTB Essentials** 为功能基准，深度融合 **CMI** 的在线/离线容器审查、便携工作站、身份组冷却/读条体系与实时生物性能采样能力；同时严格遵循**不重复造轮子原则**——原版已内置的 `/tp`、`/gamemode`、`/kick`、`/ban`、`/op`、`/whitelist`、`/msg`、`/time`、`/weather` 等指令保持原版行为，不予覆盖。

---

## ✨ 核心特性

- **双模式架构（WASM + Native）**：基于 `horizon-mod-api`（`v0.2`）构建，既可编译为标准 WebAssembly 沙盒包（`.hmod`）直接放入服务端或单人/局域网实例的 `horizon-mods/` 运行，源码也完全兼容 Horizon 原生编译（Native Mod）。
- **热重载分级配置**：自动生成 `config/scex_essentials.toml`（或存档级 `serverconfig/scex_essentials.toml`），内置 `default` / `vip` / `mod` / `admin` 多级身份组，按 OP 等级或玩家 UUID/名称显式绑定控制家数量上限、传送读条、各项指令冷却与功能开关。
- **随存档备份的世界状态**：家、公共地标、出生点、返回点、昵称、禁言与历史进服索引统一保存在 `<world>/horizon-mod-data/scex_essentials/world_state.json`，随地图归档自动备份迁移。
- **富文本交互体验**：聊天消息带 `[SCEX]` 主题配色，`/tpa`、`/homes`、`/warps`、`/trash`、`/ec`、`/invsee` 均提供可点击按钮与悬停提示，传送读条通过 Action Bar 实时倒计时，移动或受击自动打断。

---

## 📋 指令一览

### 1. 传送系统（FTB Essentials 基准 + 增强）

| 指令 | 权限要求 | 说明 |
| --- | --- | --- |
| `/sethome [name]` | 全体（受组上限控制） | 在当前维度与朝向设置家（默认名 `home`） |
| `/home [name]` | 全体 | 传送回家（仅 1 个家时自动前往，多个时展示可点击列表） |
| `/delhome <name>` | 全体 | 删除指定的家（支持动态 Tab 补全自己的家名） |
| `/homes` | 全体 | 查看已保存的家列表（含维度、坐标与 `[传送]` / `[删除]` 按钮） |
| `/setwarp <name>` | OP ≥ 2 | 设置全服公共地标 |
| `/delwarp <name>` | OP ≥ 2 | 删除全服公共地标 |
| `/warp [name]` / `/warps` | 全体 | 前往指定地标或浏览可点击地标列表（支持动态 Tab 补全） |
| `/setspawn` | OP ≥ 2 | 设置精确出生点（含维度与视角，并同步主世界重生点） |
| `/spawn` | 全体 | 返回主城出生点 |
| `/tpa <player>` | 全体 | 请求传送到目标玩家身边（对方可点击 `[✔ 接受]` / `[✖ 拒绝]`） |
| `/tpahere <player>` | 全体 | 邀请目标玩家传送到自己身边 |
| `/tpaccept [sender]` / `/tpdeny [sender]` | 全体 | 接受或拒绝待处理的传送请求 |
| `/tpcancel` | 全体 | 撤回已发出的 TPA 请求并取消正在进行的传送读条 |
| `/back` | 身份组 `allow_back` | 返回上一次传送前坐标或最近一次死亡地点（跨维度支持） |
| `/rtp` | 身份组 `allow_rtp` | 在世界边界与已加载安全地面内随机传送（避开流体与窒息方块） |
| `/top` | 身份组 `allow_top` | 传送至当前坐标正上方的最高安全地表 |

### 2. 玩家实用工具与便携工作站（CMI 风格）

| 指令 | 权限要求 | 说明 |
| --- | --- | --- |
| `/hat` | 身份组 `allow_hat` | 将主手物品与头盔栏互换戴在头上 |
| `/trash [confirm]` | 身份组 `allow_trash` | 安全销毁主手物品（二次确认防误删） |
| `/ec` / `/ec put [slot]` / `/ec take <slot>` | 身份组 `allow_ec` | 便携末影箱总览与原子存取操作 |
| `/craft` `/anvil` `/grindstone` `/stonecutter` `/smithing` | 身份组 `allow_stations` | 随身打开原版合成台、铁砧、砂轮、切石机、锻造台界面 |
| `/fly [player]` | 身份组 `allow_fly` / OP ≥ 2 | 切换生存飞行能力并清除摔落伤害 |
| `/flyspeed <0.1~10> [player]` / `/walkspeed <0.1~10> [player]` | OP ≥ 2 | 按倍率调节飞行/行走速度（`1.0` 为原版默认） |
| `/god [player]` | 身份组 `allow_god` / OP ≥ 2 | 切换无敌模式（拦截伤害、击退与受击闪烁，不阻断 `/suicide`） |
| `/heal [player]` / `/feed [player]` / `/ext [player]` | 身份组开关 / OP ≥ 2 | 恢复满血与氧气、补满饱食与饱和度、扑灭火焰 |
| `/repair [hand\|all]` | 身份组 `allow_repair` | 修复主手或全身背包受损装备耐久 |
| `/near [radius]` | 身份组 `allow_near` | 查找周围玩家距离与八向方位（自动隐藏隐身管理员） |
| `/afk [reason]` | 全体 | 手动或超时自动切换挂机状态（挂机期间自动忽略睡眠人数统计） |
| `/nick [nickname\|off]` | 身份组 `allow_nick` | 自定义聊天与 Tab 列表显示昵称（重连自动恢复） |
| `/suicide` | 全体 | 自尽并自动记录死亡点供 `/back` 返回 |

### 3. 服主管理、离线查包与性能诊断

| 指令 | 权限要求 | 说明 |
| --- | --- | --- |
| `/invsee <target> [take <slot>\|give\|clear <slot>]` | OP ≥ 2 | 查看并转移**在线或离线玩家**的 36 格背包 + 护甲 + 副手 |
| `/endersee <target> [take <slot>\|give\|clear <slot>]` | OP ≥ 2 | 查看并转移**在线或离线玩家**的 27 格末影箱 |
| `/vanish [player]` | OP ≥ 2 | 隐身模式（对非管理员完全隐藏实体与玩家列表，忽略睡眠统计） |
| `/freeze <player>` | OP ≥ 2 | 冻结/解冻目标玩家（底层移动拦截） |
| `/mute <target> [minutes] [reason]` / `/unmute <target>` / `/mutelist` | OP ≥ 2 | 定时或永久禁言（支持离线玩家操作与持久化） |
| `/seen <target>` | 全体（管理员含坐标） | 查询玩家当前在线延迟或离线时长与最后位置 |
| `/tps` | 全体 | 查看实时 TPS、近 100 Tick 的 MSPT 分位数（min/p50/p95/max）、区块与实体统计 |
| `/tps sample [seconds]` | OP ≥ 2 | 异步开启生物 Tick 耗时采样，结束后输出耗时最高的 Top 8 生物类型与维度 |
| `/scex [help\|info\|reload\|setrole\|clearrole]` | 管理子命令需 OP ≥ 2/3 | 查看帮助、热重载配置与绑定玩家身份组 |

---

## 🛠️ 构建与安装

### 环境要求

- Horizon 指定的 Rust 工具链：`1.99.1`（含 `rust-src` 与 `wasm32-unknown-unknown` target）
- `cargo-horizon-mod` CLI

### 编译 `.hmod` 包

```powershell
# 方式一：使用构建脚本（支持指定本地 Horizon 源码树或独立 SDK）
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-hmod.ps1

# 方式二：在已拉取 .horizon/sdk 的环境中直接构建并校验
cargo horizon-mod build --wasm
cargo horizon-mod check target/horizon-mod/scex_essentials.hmod
```

将生成的 `target/horizon-mod/scex_essentials.hmod` 放入 Horizon 服务端或客户端实例目录下的 `horizon-mods/` 即可加载运行。

---

## 📄 开源协议

本项目基于 [MIT License](LICENSE) 开源。
