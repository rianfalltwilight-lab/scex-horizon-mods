#!/usr/bin/env bash
# 打粉机的进游戏回归测试（PORTING.md 进游戏清单第 44 条起）：从电网收电、读配方、按材料定耗时、产出。
# 场地：x -1..6、z -1..3，高度 Y（默认 200）。
cd "$(dirname "$0")" && source ./lib.sh
require_game

BATBOX=mio_icif:wiring/block_bat_box
CABLE=mio_icif:wiring/cable/block_tin_cable
MACERATOR=mio_icif:producer/block_powder_elc

# 源 BatBox (0,Y,0) 朝东 → 3 格锡线 → 打粉机 (4,Y,0)。
setup() {
  arena -1 -1 6 3
  for x in 1 2 3; do cmd "setblock $x $Y 0 $CABLE"; done
  cmd "setblock 0 $Y 0 $BATBOX[facing=east]"
  cmd "setblock 4 $Y 0 $MACERATOR"
  cmd "data merge block 0 $Y 0 {energy:40000L}"
}

slot() { # 槽位号 → "物品 数量"，空槽是 "-"
  ctl container 4 "$Y" 0 | python3 -c '
import sys,json
s=json.load(sys.stdin)["slots"][int(sys.argv[1])]
print("-" if s is None else s["item"] + " " + str(s["count"]))' "$1"
}

echo "从电网收电"
setup
ticks 100
check "缓冲充到 1800 EU" "$(nbt_num 4 "$Y" 0 energy)" 1800

echo "按材料定一次操作的时间（Java Comminution：每单位功指数 47.24 EU，2 EU/t）"
for case in "minecraft:iron_ore 300 1" "minecraft:gravel 596 1" "minecraft:cobblestone 340 1" \
            "minecraft:bone 300 1" "minecraft:short_grass 2400 1" "minecraft:dirt 300 0"; do
  set -- $case
  cmd "setblock 4 $Y 0 minecraft:air"
  cmd "setblock 4 $Y 0 $MACERATOR"
  ticks 3
  cmd "item replace block 4 $Y 0 container.0 with $1 8"
  ticks 3
  check "$1 一次操作 $2 tick" "$(nbt_num 4 "$Y" 0 scex_operation_ticks)" "$2"
  check "$1 在工作 = $3" "$(nbt_num 4 "$Y" 0 is_working)" "$3"
done

echo "产出：骨头 → 4 骨粉"
setup
ticks 100
cmd "item replace block 4 $Y 0 container.0 with minecraft:bone 3"
ticks 302
check "输入少了 1 根骨头" "$(slot 0)" "minecraft:bone 2"
check "输出 4 骨粉" "$(slot 2)" "minecraft:bone_meal 4"
check_range "一边工作一边从电网补电" "$(nbt_num 4 "$Y" 0 energy)" 1790 1800

echo "没电时停工、进度保留"
cmd "setblock 2 $Y 0 minecraft:air"
ticks 1000
progress=$(nbt_num 4 "$Y" 0 progress)
check "电用完后停工" "$(nbt_num 4 "$Y" 0 is_working)" 0
ticks 20
check "停工时进度不动" "$(nbt_num 4 "$Y" 0 progress)" "$progress"

echo "拆掉打粉机：电网忘掉它"
cmd "setblock 2 $Y 0 $CABLE"
cmd "setblock 4 $Y 0 minecraft:air"
ticks 2
a1=$(nbt_num 0 "$Y" 0 energy)
ticks 20
check "源头不再出电" "$(nbt_num 0 "$Y" 0 energy)" "$a1"

summary
