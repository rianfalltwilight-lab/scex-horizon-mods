# Singularity Iteration for Horizon

[中文](#中文) | [English](#english)

## 中文

把 [Singularity Iteration](https://github.com/2132937983/Singularity-Iteration)（Minecraft 1.21.1 / NeoForge 上的 IC2 风格科技模组）移植到 [Horizon](https://playhorizon.dev)（用 Rust 写的 Minecraft Java 版 26.3）上，做成 Rust 原生模组。

优先级：行为和原版一致 > 性能 > 兼容。

**状态：早期开发，还不能玩。** 能量网络引擎已经可以在游戏里送电（锡线、BatBox），机器、发电机、GUI 还没做。进度、和原版的差别、待验证的地方都在 [PORTING.md](PORTING.md)。

### 构建

需要 Horizon 启动器（它自带 Rust 工具链）：

```bash
horizon-launcher native-build . --instance <实例名> --trust-native-code
horizon-launcher play --instance <实例名>
```

单元测试：

```bash
cargo horizon-mod check
cargo test
```

### 目录

- `src/`：Rust 代码（`core/` 是能量引擎和基础框架，`block/`、`blockentity/`、`registry/` 是方块）
- `assets/`、`data/`：从原模组搬来并升级到 26.3 格式的资源和数据
- `docs/`：盘点、依赖顺序、行为规格索引、搬运报告
- `PORTING.md`：移植进度和交接记录；`AGENTS.md`：给 AI 编码代理的项目规则

### 许可证

[Apache-2.0](LICENSE)，和原模组相同。原作者和修改说明见 [NOTICE](NOTICE)。

## English

A port of [Singularity Iteration](https://github.com/2132937983/Singularity-Iteration), an IC2-style tech mod for Minecraft 1.21.1 / NeoForge, to [Horizon](https://playhorizon.dev), a Rust implementation of Minecraft: Java Edition 26.3, as a native Rust mod.

Priorities: behaviour parity with the original, then performance, then compatibility.

**Status: early development, not playable yet.** The energy network engine already carries power in game (tin cable, BatBox); machines, generators and GUIs are not done. Progress, known differences and open checks are tracked in [PORTING.md](PORTING.md) (Chinese).

Build with the Horizon launcher: `horizon-launcher native-build . --instance <name> --trust-native-code`, then `horizon-launcher play --instance <name>`. Unit tests: `cargo test`.

Licensed under [Apache-2.0](LICENSE), like the original mod. See [NOTICE](NOTICE) for attribution.
