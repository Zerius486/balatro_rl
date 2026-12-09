# balatro_rl

Balatro `1.0.1o` 的无界面规则模拟器（Rust 核心引擎 + Python PyO3 绑定）。

Rust 负责完整规则状态机、计分、双后端 RNG 与官方 Lua 差分验证；Python 通过 PyO3/maturin 调用单局模拟器接口（`Game`、`RunGame`）。

## 已实现

- 完整 Balatro `1.0.1o` 游戏内容：150 Joker、52 消耗品、32 Voucher、15 Deck、24 Tag、28 Boss（含 5 个 Ante 8 Showdown Boss）、15 Booster、8 Stake、20 个官方挑战与无溢出浮点 Endless 模式。
- 精确交错计分管线：`context.before` -> 逐张计分牌重触发与牌面触发 Joker -> 逐张留存手牌与 Mime/红蜡封重触发 -> 独立 Joker（Foil/Holo -> 主效果 -> Baseball -> Polychrome）-> 叠加 Observatory -> Plasma Deck / `chips_dollar_cap` -> 计分后 Glass 破碎与 Sixth Sense 销毁。
- 完整玩家动作集：出牌、弃牌、选盲/跳盲、重摇 Boss、任意背包阶段使用/出售消耗品与出售 Joker、商店购买/即买即用（`buy_and_use`）/重摇、补充包开包/选目标/跳过、Joker 与手牌重排（`move_joker`/`move_hand_card`/`sort_hand`）、通关 Ante 8 进入 Endless（`enter_endless`）。
- JSON 状态序列化/反序列化、确定性回放与状态哈希。
- 原生 `xoshiro256**` 与 LuaJIT/Balatro 兼容双 RNG 后端，以及 31 份基于本机 `1.0.1o` 官方 Lua 运行时生成的差分黄金向量。

## 快速开始

```bash
uv sync --all-extras
uv run maturin develop --release
uv run pytest
cargo test --workspace
```

单局示例：

```python
from balatro_rl import RunGame

run = RunGame(seed=42, stake="white", deck="red")
run.select_blind()
run.play([0, 1, 2, 3, 4])

# 官方随机序列回放
compat = RunGame.new_balatro("ABCDEFGH", stake="white", deck="red")
```

挑战与 Endless：

```python
challenge = RunGame.new_challenge(seed=42, challenge="c_omelette_1")
endless = RunGame.new_endless(seed=42, stake="white", deck="red")
```

## 官方 Lua 差分

所有 oracle 都可以直接读取本机 Balatro 可执行文件，也可以读取解包后的源码目录：

```bash
uv run --with lupa python tools/lua_run_oracle.py \
  --reference "C:/Program Files (x86)/Steam/steamapps/common/Balatro/Balatro.exe" \
  --mode init \
  --output crates/balatro_core/data/run_init_golden.json
```

`Balatro.exe` 内部是 LÖVE ZIP 归档。工具只把 `.lua` 文件解包到系统临时目录，不复制商业素材到仓库。

## 文档

- [差分测试说明](docs/DIFFERENTIAL.md)
- [RNG 兼容性](docs/RNG.md)
- [RNG 调用顺序](docs/RNG_CALL_ORDER.md)
- [内容覆盖](docs/CONTENT.md)
- [版本、指纹与已知边界](docs/VERSIONING.md)

## 当前边界

- 当前版本（`v1.0.0`）聚焦纯无界面完整游戏规则模拟器，不包含 RL 训练栈、策略网络或并行批量环境。
- 不包含图形界面、音频、商业素材、官方存档读写或 Mod API。
- 默认 `native` RNG 用于高性能模拟；官方种子回放请使用 `balatro_compat`。
