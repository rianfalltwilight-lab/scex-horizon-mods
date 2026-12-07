# SCEX Horizon Mods

SCEX 为 [Horizon](https://github.com/rianfalltwilight-lab/horizon)（用 Rust 写的 Minecraft: Java Edition 26.3）做的原生 Rust 模组，集中在一个仓库里维护。每个模组占一个子目录，有自己的 `Cargo.toml`、许可证和说明，在各自目录里单独构建。

| 模组 | 目录 | 许可证 | 说明 |
| --- | --- | --- | --- |
| Singularity Iteration for Horizon | [singularity-horizon](singularity-horizon/README.md) | Apache-2.0，见目录内 `LICENSE` 和 `NOTICE` | 奇点迭代（IC2 风格科技模组）的 Horizon 移植，早期开发 |
| SCEX Essentials | [scex-essentials](scex-essentials/README.md) | MIT | 服务器基础与管理模组：传送、玩家工具、管理、诊断 |

## 构建

进入模组目录后按该目录的 README 操作，例如：

    cd scex-essentials
    cargo build --release

## 来源

两个模组原先各有一个仓库，2026-12-07 连同提交历史并入这里，原仓库已归档：

- `rianfalltwilight-lab/singularity-horizon`（并入时的提交 e1ec1fc）
- `rianfalltwilight-lab/scex-essentials`（并入时的提交 26e57c0）
