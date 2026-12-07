#!/usr/bin/env bash
# 进游戏回归测试的公用函数：用 horizon-ctl 控制一个开着控制接口的游戏（见 tools/ingame/README.md）。
# 被各个测试脚本 source，不单独运行。

set -u

: "${HORIZON_VERSION:=nightly-2026-11-22-f1bb66f}"
: "${HORIZON_DATA:=$HOME/Library/Application Support/horizon-launcher}"
: "${HORIZON_CTL:=$HORIZON_DATA/versions/$HORIZON_VERSION/horizon-ctl}"
# 测试场地的高度：在空中，离地形远。
: "${Y:=200}"

PASS=0
FAIL=0

ctl() { "$HORIZON_CTL" "$@"; }

# 执行一条游戏命令，不要输出。
cmd() { ctl command "$1" >/dev/null; }

# 等 N 个游戏 tick。
ticks() { ctl wait "$1" >/dev/null; }

# 方块状态字符串，例如 mio_icif:wiring/block_bat_box[facing=north,...]
state() {
  ctl block "$1" "$2" "$3" | python3 -c 'import sys,json;print(json.load(sys.stdin).get("state",""))'
}

# 方块状态里某个属性的值。
prop() { # x y z name
  state "$1" "$2" "$3" | python3 -c '
import sys,re
s=sys.stdin.read(); m=re.search(r"[\[,]"+sys.argv[1]+r"=([^,\]]+)", s)
print(m.group(1) if m else "")' "$4"
}

# 方块实体数据里一个数值键（/data get block … KEY），取整数。
nbt_num() { # x y z key
  ctl command "data get block $1 $2 $3 $4" | python3 -c '
import sys,json,re
chat=json.load(sys.stdin).get("chat",[""])[0]
m=re.search(r"(-?\d+)[bsLlfd]?\s*$", chat)
print(m.group(1) if m else "NONE")'
}

check() { # 名字 实际 期望
  if [ "$2" = "$3" ]; then
    PASS=$((PASS + 1)); echo "  ok   $1"
  else
    FAIL=$((FAIL + 1)); echo "  FAIL $1：得到 '$2'，期望 '$3'"
  fi
}

check_range() { # 名字 实际 最小 最大
  if [ "$2" -ge "$3" ] 2>/dev/null && [ "$2" -le "$4" ]; then
    PASS=$((PASS + 1)); echo "  ok   $1（$2）"
  else
    FAIL=$((FAIL + 1)); echo "  FAIL $1：得到 '$2'，期望 $3..$4"
  fi
}

# 清出一块场地：x0..x1、z0..z1，地板在 Y-1，上面清空 3 格。
arena() { # x0 z0 x1 z1
  cmd "fill $1 $((Y)) $2 $3 $((Y + 2)) $4 minecraft:air"
  cmd "fill $1 $((Y - 1)) $2 $3 $((Y - 1)) $4 minecraft:stone"
}

summary() {
  echo
  echo "通过 $PASS，失败 $FAIL"
  [ "$FAIL" -eq 0 ]
}

require_game() {
  if ! ctl hello >/dev/null 2>&1; then
    echo "连不上游戏。先启动一个开着控制接口的游戏（见 tools/ingame/README.md）。" >&2
    exit 2
  fi
  cmd "gamemode creative"
}
