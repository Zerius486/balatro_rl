# RNG compatibility

The engine provides two RNG backends:

- `native`: xoshiro256** seeded through SplitMix64, used for fast simulation.
- `balatro_compat`: LuaJIT's 223-bit Tausworthe generator plus Balatro's string hash and per-key pseudo-seed stream.

## LuaJIT generator

`BalatroCompatRng` implements the LuaJIT `math.random` algorithm directly:

- four 64-bit Tausworthe states;
- 52 output bits for floating-point random values;
- inclusive integer ranges matching `math.random(min, max)`;
- deterministic seeding from a double-precision seed.

Known-answer tests cover seeding, consecutive floats, integer ranges, shuffles, and state serialization. Committed LuaJIT golden vectors in `crates/balatro_core/data/rng_golden.json` compare seven seeds bit-for-bit.

## Balatro pseudo-random streams

`BalatroPseudoRandom` implements:

- `pseudohash(string)`;
- `pseudoseed(key)`;
- `predict_seed(key, seed)`;
- keyed random floats and integers.

Each logical random consumer uses a stable key, for example `boss`, `Tag`, `Voucher`, `front`, `shuffle`, `hook`, `cerulean_bell`, `crimson_heart`, `misprint`, `rarity{ante}{append}`, `edi{append}{ante}`, `etperpoll{ante}`, `ssjr{ante}`, `Joker4`, `wheel_of_fortune`, and `immolate`.

## Usage

```python
from balatro_rl import RunGame

run = RunGame.new_balatro("ABCDEFGH", stake="white", deck="red")
print(run.rng_mode())  # balatro_compat
```

## 当前验证边界

RNG 原语和字符串种子流已有 Known-Answer Tests。官方 Lua 无界面 oracle 已对初始化、回合洗牌、弃牌、出牌、跳过/Tag、商店、reroll、购买、补充包、Voucher、Boss 和确定性自然完整对局逐帧比较 RNG 状态。

尚未覆盖所有罕见 Joker、贴纸组合和极端触发顺序。完整边界见 [RNG_CALL_ORDER.md](RNG_CALL_ORDER.md) 和 [VERSIONING.md](VERSIONING.md)。
