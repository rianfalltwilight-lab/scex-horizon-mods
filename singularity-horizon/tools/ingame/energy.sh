#!/usr/bin/env bash
# 锡线和 BatBox 的进游戏回归测试（PORTING.md 进游戏清单第 36–39、41 条）。
# 场地：x 0..6、z 0..3，高度 Y（默认 200）。
cd "$(dirname "$0")" && source ./lib.sh
require_game

BATBOX=mio_icif:wiring/block_bat_box
CABLE=mio_icif:wiring/cable/block_tin_cable
CABLE_INSULATED=mio_icif:wiring/cable/block_tin_cable_1

# 源 BatBox 在 (0,Y,0)，3 格锡线，收电的 BatBox 在 (4,Y,0)。
line() { # 源朝向 收电方朝向 [线缆方块]
  arena -1 -1 6 3
  local cable=${3:-$CABLE}
  for x in 1 2 3; do cmd "setblock $x $Y 0 $cable"; done
  cmd "setblock 0 $Y 0 $BATBOX[facing=$1]"
  cmd "setblock 4 $Y 0 $BATBOX[facing=$2]"
}

# 收电方 20 tick 收到多少（先等 5 tick 让电网稳定）。两次读数之间 horizon-ctl 的命令本身会多走 0–2 个
# tick，所以实际是 20–22 tick：31.4 EU/t 时 626–694。
received() {
  ticks 5
  local before after
  before=$(nbt_num 4 "$Y" 0 energy)
  ticks 20
  after=$(nbt_num 4 "$Y" 0 energy)
  echo $((after - before))
}

echo "第 36 条：连接臂"
line east south
check "锡线西臂" "$(prop 1 "$Y" 0 west)" true
check "锡线东臂" "$(prop 1 "$Y" 0 east)" true
check "锡线没有北臂" "$(prop 1 "$Y" 0 north)" false
cmd "setblock 2 $Y 1 $CABLE_INSULATED"
check "裸线接绝缘线" "$(prop 2 "$Y" 0 south)" true
cmd "setblock 2 $Y 1 minecraft:air"

echo "第 37 条：BatBox 连接纹理"
cmd "setblock 0 $Y 2 $BATBOX"
cmd "setblock 1 $Y 2 $BATBOX"
ticks 2
check "相邻 east=true" "$(prop 0 "$Y" 2 east)" true
cmd "setblock 1 $Y 2 minecraft:air"
ticks 2
check "拆掉后 east=false" "$(prop 0 "$Y" 2 east)" false

echo "第 38 条：送电、朝向、红石模式"
line east south
cmd "data merge block 0 $Y 0 {energy:40000L}"
# 每 tick 32 EU，3 格锡线每格损 0.2：每 tick 收 31.4。
check_range "20 tick 收电" "$(received)" 626 694
line west south
cmd "data merge block 0 $Y 0 {energy:40000L}"
check "背对线缆不出电" "$(received)" 0
line east west
cmd "data merge block 0 $Y 0 {energy:40000L}"
check "收电方输出面对线缆不收" "$(received)" 0

for case in "5 no 626" "5 yes 0" "7 no 0" "7 yes 626"; do
  set -- $case
  line east south
  cmd "data merge block 0 $Y 0 {energy:40000L,RedstoneMode:${1}b}"
  [ "$2" = yes ] && cmd "setblock 0 $Y -1 minecraft:redstone_block"
  got=$(received)
  if [ "$3" = 0 ]; then
    check "红石模式 $1，信号 $2：不出电" "$got" 0
  else
    check_range "红石模式 $1，信号 $2：出电" "$got" 626 694
  fi
  cmd "setblock 0 $Y -1 minecraft:air"
done

echo "第 39 条：颜色和挡住的方向（改完要有方块更新才生效）"
line east south
cmd "data merge block 0 $Y 0 {energy:40000L}"
nudge() { cmd "setblock 2 $((Y + 1)) 0 minecraft:stone"; cmd "setblock 2 $((Y + 1)) 0 minecraft:air"; }
cmd "data merge block 2 $Y 0 {CableColor:14}"
cmd "data merge block 3 $Y 0 {CableColor:11}"
nudge
check "红线接蓝线不通" "$(received)" 0
cmd "data merge block 3 $Y 0 {CableColor:14}"
nudge
check_range "两根都红又通了" "$(received)" 626 694
cmd "data merge block 2 $Y 0 {CableColor:15,BlockedDirections:32}"
cmd "data merge block 3 $Y 0 {CableColor:15}"
nudge
check "挡住东面不通" "$(received)" 0
cmd "data merge block 2 $Y 0 {BlockedDirections:0}"
nudge
check_range "解除后通了" "$(received)" 626 694

echo "第 41 条：拆掉收电方"
line east south
cmd "data merge block 0 $Y 0 {energy:40000L}"
ticks 10
cmd "setblock 4 $Y 0 minecraft:air"
ticks 2
a1=$(nbt_num 0 "$Y" 0 energy)
ticks 20
a2=$(nbt_num 0 "$Y" 0 energy)
check "拆掉后源头不再出电" "$a2" "$a1"
check "锡线东臂消失" "$(prop 3 "$Y" 0 east)" false
cmd "setblock 4 $Y 0 $BATBOX[facing=south]"
check_range "放回新的又能收电" "$(received)" 626 694

summary
