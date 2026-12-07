# 进游戏回归测试

用 Horizon 自带的控制接口 `horizon-ctl` 驱动一个真实的游戏：放方块、改方块实体数据、等 tick、读结果。
单元测试（`cargo test`）跑不到的 Horizon 调用都在这里验证。对应 PORTING.md 的“进游戏待验证清单”。

## 跑法

1. 编译模组并选中这次的构建：

   ```bash
   horizon-launcher native-build . --instance Horizon --version nightly-2026-11-22-f1bb66f --trust-native-code
   ```

2. 启动一个离屏、开着控制接口的游戏（不弹窗口，不影响你自己开着的游戏）：

   ```bash
   horizon-launcher play --instance Horizon --world mio_autotest --creative --arg --control --arg --offscreen
   ```

3. 等世界加载好（`horizon-ctl wait-ready`），再跑测试：

   ```bash
   tools/ingame/energy.sh
   ```

4. 跑完退出：`horizon-ctl quit`。

每个脚本最后打印“通过 N，失败 M”，有失败时退出码不是 0。

## 文件

- `lib.sh`：公用函数（`cmd`、`ticks`、`prop`、`nbt_num`、`check`、`arena`……）。
- `energy.sh`：锡线和 BatBox（清单第 36–39、41 条）。
- `macerator.sh`：打粉机（清单第 44、46–48 条）：从电网收电、按材料定耗时、产出、没电停工、拆掉后电网忘掉它。

一个脚本跑完会在场地上留下方块；脚本开头会重新清场，可以连着跑。

## 环境变量

- `HORIZON_VERSION`：游戏版本（默认 `nightly-2026-11-22-f1bb66f`），用来找 `horizon-ctl`。
- `HORIZON_CTL`：直接指定 `horizon-ctl` 的路径。
- `Y`：测试场地的高度（默认 200）。

## 为什么不用 `register_game_tests`

Horizon 有对应 NeoForge `RegisterGameTestsEvent` 的 `register_game_tests` 钩子和 `/test` 命令，但测试函数每次尝试只调一次，
没有“等几个 tick 再断言”的序列工具。能量要跑很多 tick 才看得出来，所以用 `horizon-ctl` 从外面驱动。
