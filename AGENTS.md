# AGENTS.md — Singularity Iteration for Horizon (mod id `mio_icif`)

这个仓库用 Rust 重写 Singularity Iteration，目标平台是 **Horizon**（Rust 重写的 Minecraft Java 26.3）。不是翻译 Java：Java jar 在 Horizon 上不能运行，这里是一个 Horizon native mod。

OpenCode 和 Claude Code 都读这份文件（`CLAUDE.md` 用 `@AGENTS.md` 引入它；Horizon 的包检查不允许符号链接）。进度和下一步在 [PORTING.md](PORTING.md)：**开工先读 PORTING.md，收工更新 PORTING.md。**

## 三个目标，按优先级

1. **行为一致**：玩家看到的结果和 NeoForge 1.21.1 版（`mio_icif` 0.1.11.x）相同：数值（能量、产出、耗时、损耗）、配方、掉落、GUI 槽位、红石/比较器输出、多方块规则、配置项默认值。不确定原版怎么做时，读 Java 源码确认，不要猜。
2. **高性能**：用 native（不是 wasm）；每 tick 不分配内存、不扫描整个世界；能量网络、线缆等用增量更新和缓存的拓扑，不在每 tick 重建；数据和配置只在 reload 钩子里读一次。性能改动要用 `/modprofile` 或基准测试量出来，不凭感觉。
3. **高兼容**：
   - 方块、物品、方块实体、菜单、实体 ID 一律保持 `mio_icif:<原名>`，**方块实体 NBT 键名、物品数据组件保持和 Java 版一致**，这样 1.21.1 的旧存档经 Horizon 升级后能直接载入（Horizon 会跑原版 DataFixer，模组数据要靠我们保持同名）。
   - 物品、流体、能量对外一律走 Horizon 的 capability（`ITEMS`、流体、能量），让别的模组的管道、线缆能接；不要自造私有接口。
   - 依赖的 Java 库（GeckoLib、Curios、GuideME、JEI/EMI、AE2、MI、GTM、Mekanism）换成 Horizon 自带的对应功能；没有对应功能的先跳过并记进 PORTING.md 的“API 缺口”。

## 参考资料（只读，不要修改这两个仓库）

- **Java 原版**：`/Users/shadow22/code/Singularity-Iteration`（作者自己的代码，可以读）。先看它的 `AGENTS.md`。结构：`core/`（框架和公共 API）、`common/`（具体内容，包按功能分：`energy`、`machine`、`reactor`、`fusion`、`logistics`、`multiblock` 等）、`src/addonExample/.../*GameTests.java`（几乎所有 GameTest，是**行为规格**）、资源在 `src/main/resources/assets|data/mio_icif/`。
- **Horizon**：`/Users/shadow22/code/horizon`。给 agent 的入口：
  - `docs/modding/src/llms.txt`（总目录）、`docs/mod-api/agent-rules.md`（9 条硬规则）
  - `docs/modding/src/concepts/`：`hooks-and-the-host.md`、`parts.md`、`capabilities.md`、`attachments.md`、`transactions.md`、`testing.md`、`native-route.md`
  - `docs/modding/src/how-to/`：`items.md`、`world.md`、`entities.md`、`client.md`、`mod-settings.md`、`native-mods/`
  - `docs/modpacks.md`：Java 模组移植流水线（carry、oracle、harness）
  - 查 API：`cargo horizon-mod hooks <关键词>`（能按 NeoForge 名称搜，例如 `hooks BlockEntityTicker`），`--all` 搜所有类型和方法；API 源码在 `.horizon/sdk/api/crates/horizon-mod-api/`。

## Horizon 硬规则（摘自 agent-rules.md）

- 实现 `mod_api::Hooks`，crate 根用 `#[mod_api::horizon_mod]`。优先用 hook 或 Part 方法（每个方块/物品/实体/菜单的行为是 Part）；API 做不到的才走 native route（`[[native.mixin]]` + 声明 internals），并在 PORTING.md 记一条 hook request。`[[inject]]` 已删除。
- hook 名称按 NeoForge 26.3；没有 `on_` 前缀；event 是 `&mut`；句柄从 event 拿；写操作要传 `host`。
- 目录：`horizon-mod.toml`、`assets/`、`data/`、`Cargo.toml`、`src/` 在顶层。id 和版本只来自 `horizon-mod.toml`。不要 `native/` 目录、不要 `horizon-native.json`。manifest 里未知字段会被拒绝。
- 数据和资源在 reload 钩子里读，每次 reload 一次，绝不在 tick 里读。

## 代码组织

- `src/lib.rs` 只放 `Hooks` 实现和注册入口；按 Java 的包拆模块：`src/energy/`、`src/machine/`、`src/reactor/`……模块名和 Java 包名对应，方便对照。
- 纯计算（能量公式、配方匹配、反应堆热量、网络拓扑）写成不依赖 `host` 的纯 Rust 函数/结构体，单独测试；Part 和 hook 只做胶水。
- 常量（数值、耗时、容量）集中放 `src/<模块>/consts.rs`，每个常量注释写出 Java 来源：`// Java: common/machine/MaceratorBlockEntity.java ENERGY_PER_TICK`。

## 测试：行为一致靠测试证明

- 每个移植的行为至少一个测试，期望值来自 **Java 版**（GameTest 里的断言、Java 常量、或在 Java 版里实测的数），**不能从 Rust 代码推出来**。测试注释写出对应的 Java GameTest 名：`// Java GameTest: Round111354GameTests.maceratorProcessesOre`。
- 用 `horizon-mod-api` 的 `testing` 特性：`testing::FakeHost` 模拟世界、方块实体的物品槽/流体槽/能量（见 `docs/modding/src/concepts/testing.md`）。
- 方块/物品/配方/掉落/标签的数据层，可以用 Horizon 的 oracle 对照：`python3 tools/neoforge_oracle.py export ...` + `tools/mod_port_harness.py`（在 horizon 仓库里跑，见 `docs/modpacks.md` 第 6 节）。

## 工具纪律（无人值守运行时尤其重要）

- 本机没有 `rg`。查找、统计一律用内置的 glob / grep / read / list 工具。
- 不要写临时脚本（不要往 `/tmp`、`/var/folders` 写 `.py`/`.sh`），不要跑白名单以外的命令：无人值守时一次被拒绝就会结束整个任务。
- 需要中间结果就直接写进本仓库的 `docs/` 下。

## 命令

```sh
cargo horizon-mod check        # cargo check（native + wasm32）+ 包规则 + API 使用统计。每次改完跑
cargo test                      # 单元测试
cargo horizon-mod build         # 打包 .hmod
cargo horizon-mod hooks <词>    # 离线查 hook，可用 NeoForge 名字查
```

进游戏测试需要 Horizon 启动器和实例：`horizon-launcher native-build . --instance <实例> --trust-native-code`（需要用户在场）。

## 不要做

- 不要修改 `/Users/shadow22/code/Singularity-Iteration` 和 `/Users/shadow22/code/horizon`。
- 不要提交 Mojang 的文件（游戏 jar、原版资源、反编译代码）。只搬 Singularity 自己的 `assets/` 和 `data/`。
- 不要 `git commit` / `git push`，除非用户要求。
- 不要编译整个 horizon 游戏（`cargo build -p horizon-client` 非常慢、占几十 GB 硬盘），除非任务明确需要。
- 不要为了让测试通过改测试的期望值；期望值错了要拿 Java 版证据说明。
