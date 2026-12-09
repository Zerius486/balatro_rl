# Versioning and replication notes

## Target

- Balatro rules/content: `1.0.1o`.
- Official Lua source: extracted directory or local `Balatro.exe`/`balatro.love`; the verified Windows executable is SHA-256 `0d75fe164accf3312734d4b37ac98788dd15f0b8e4f9bb8b7f90c4e59de93f47` and contains 47 byte-identical `1.0.1o` Lua files.
- Lua RNG oracle: LuaJIT `2.1` (`luajit21` through Lupa for golden generation).
- Python: `3.12`.
- Rust: stable toolchain, dependencies locked by `Cargo.lock`.
- Python dependencies: locked by `uv.lock`.

## Data fingerprints

| Data | SHA-256 |
| --- | --- |
| `crates/balatro_core/data/boss_golden.json` | `6c8ab373d22cd91412905eafa6345d55b4c64d0412129ce696804af04cfa0966` |
| `crates/balatro_core/data/challenges.json` | `ac8befa55d24222ee61ef215c756fb84b709c491425943ba0a95f9658c07035d` |
| `crates/balatro_core/data/consumable_golden.json` | `26914a9c3e9c734f59d6df636c46eea02bd49c7d4f3eac94730f933e72ba206d` |
| `crates/balatro_core/data/content.json` | `5b34b7fc8f5eade7142c310816d7af15f24166292eb5dd8ce24798cd6fd6d7a5` |
| `crates/balatro_core/data/create_card_golden.json` | `6c610c8480660bc45ab5f4fdbf809b847c5b777e82f9c063bf7fb4e10be9e4c3` |
| `crates/balatro_core/data/create_card_sequence_golden.json` | `03b82fdc979de52d71c50ecd6f5206afba637f22069bf8c64cd686ce9454338a` |
| `crates/balatro_core/data/deck_golden.json` | `12ff3b15af757cbcde4763e3674b16da845d4eb3b0a8ff6b298a6553ce1694aa` |
| `crates/balatro_core/data/joker_golden.json` | `a7f484ccfeb9bc6f94dc51d3b8d33348b90cbee3efdb73669aa701a58ee7cbc8` |
| `crates/balatro_core/data/joker_state_golden.json` | `9fa5fb722b34f8ab032469c558622a212b4b00e938a825d80f8a13d7c83f489e` |
| `crates/balatro_core/data/natural_action_golden.json` | `f528f4d82c381d323262357dfe190fd35d5de6b94ff9ee5bda0505623b99384e` |
| `crates/balatro_core/data/natural_extended_golden.json` | `7daa27e652d044675dd749330d44e3be552fe9a5b612dd8056ff44946f856f44` |
| `crates/balatro_core/data/natural_run_golden.json` | `2944e2839b30304c253caa4ffb806eb1cf9003d198e18f92e113cabb296e2f35` |
| `crates/balatro_core/data/natural_targeted_golden.json` | `3ab717c835bb204f0f24a751182b8399daf5696604daed29fe7e1969d64db3e1` |
| `crates/balatro_core/data/playing_card_golden.json` | `7a75fec7a8c4568a15041f0faf80cbd09440c66112b99ebb0878ad3bec9d90bf` |
| `crates/balatro_core/data/poker_golden.json` | `9728b91200dff850848267daee57bc417d31675ef9274f2bc8b555f3f57f3bb9` |
| `crates/balatro_core/data/rng_golden.json` | `4d00c04875e48038c16a04465d42068ff2c0b496842834982962d38f1600995c` |
| `crates/balatro_core/data/run_boss_golden.json` | `92f3e4acefd3d8d44c516d59126d6f438b2df5f8b65189851098b012ad2429f8` |
| `crates/balatro_core/data/run_buy_golden.json` | `2cdd831ee24073b4d901d185f439f169f72160789ae7288813f6f336af38b456` |
| `crates/balatro_core/data/run_discard_golden.json` | `3c5ce2c31977847d53be71e210daa4483123eb85d6aba4b17ac0e4fea32635b8` |
| `crates/balatro_core/data/run_init_golden.json` | `8fe86c95a999314fd5ed198e8005a311ef2d53ce1132f9f258dd0b96d3f96aae` |
| `crates/balatro_core/data/run_pack_golden.json` | `d1e3ee980c377ca7e8198af768fd5513ff5d4f4b1d5c032d533e2b62c0d3dcb0` |
| `crates/balatro_core/data/run_packskip_golden.json` | `8ce625ee934ca966f0a2676089d1fa9aac734f8d27667804518abea42624ebd6` |
| `crates/balatro_core/data/run_play_golden.json` | `9b97595c17f6b2180e2aabff98f3f985c60abf701eec968443e9badff43773f1` |
| `crates/balatro_core/data/run_reroll_golden.json` | `306e74e3d51376233f7590964ed7503b9821184fb39974febeaee45d374a396b` |
| `crates/balatro_core/data/run_round_golden.json` | `af2bc02a67c515fad4dfd8fcbea9f14ebd4771392a2b83d76878b98bfa7e6471` |
| `crates/balatro_core/data/run_shop_golden.json` | `617fa095edcc4ae459a4299db1b1445e995761d3d38c9777055f0e95e86c95eb` |
| `crates/balatro_core/data/run_skip_golden.json` | `d5d7e215ce31d14e1709d399c3e306f7e29f1379c3c2c01183604edd14a9c0be` |
| `crates/balatro_core/data/run_voucher_golden.json` | `91c96fba0a00a3b6581f15c39dc5f7f79e2d2e89a84916c8b4360cf4f256ee91` |
| `crates/balatro_core/data/shop_rng_golden.json` | `93acdf0c049aa5f8badde56596ee4aa747e689a6e9296e72d683db257817d836` |
| `crates/balatro_core/data/tag_golden.json` | `7d5a6837f7fd77a609b5206ca8c60e53e8b5d071c2b721be3dc0c564566cdbf1` |
| `crates/balatro_core/data/voucher_golden.json` | `1464146653da9fc4e9daed96edf1b6e4ea4aeb909c776ea540e687529591df40` |

## Reproduction

```bash
uv sync --all-extras
uv run maturin develop --release
cargo test --workspace
uv run pytest
uv run python tools/content_coverage.py
```

Regenerate differential vectors from a local Balatro `1.0.1o` source tree or executable:

```bash
uv run --with lupa python tools/generate_differential_golden.py \
  --reference C:/path/to/balatro-source-reference
# The same --reference value may be Balatro.exe or balatro.love.
```

## RNG backends

- `native`: xoshiro256** with SplitMix64 seed derivation. This is the default fast simulation backend and is not intended to match Balatro.
- `balatro_compat`: LuaJIT Tausworthe plus Balatro string-seeded pseudo-random streams. Use `RunGame.new_balatro`, `RunGame.new_endless_balatro`, or `RunGame.new_challenge_balatro`.

RNG primitive equivalence is covered by committed golden vectors. A scripted headless oracle around the official Lua runtime verifies initialization, round start, discard, play, skip/Tag, shop creation, reroll, purchase, Booster opening/skipping, Voucher redemption, Boss completion, next-Ante transition, and deterministic natural runs through terminal states.

## Known differences and limits

1. The official Lua runtime is executed by a scripted headless oracle covering initialization, round start, discard, play, skip/Tag, shop creation, reroll, purchase, Booster opening/skipping, targeted Booster consumable selection/cancellation/confirmation, Voucher redemption, Boss completion, next-Ante transition, and deterministic natural runs through terminal states (including Ante 2, pool gates, and passive Joker discovery). Complete exhaustive replay of every possible late-game Joker/Boss permutation remains an ongoing verification boundary rather than a formal proof.
2. All standard player actions — including `Playing`-phase consumable usage and Joker/consumable selling, `buy_and_use`, Joker reordering (respecting pinned Jokers), hand reordering/sorting, Boss rerolling, and Ante 8 Win -> Endless transition — are implemented in `balatro_core` and exposed through `balatro_py`.
3. Challenge mode implements all 20 official challenge definitions, custom rules, banned blinds, banned tags, and banned cards/boosters, excluding daily-challenge UI/scheduling.
4. The project intentionally excludes UI, audio, commercial assets, official save manipulation, and Mod API support.

## Compatibility policy

- Do not describe catalog coverage as proof of complete semantic equivalence.
- Keep generated data fingerprints in documentation.
- Add new golden scenarios when changing rule semantics.
- Preserve native RNG determinism independently of Balatro compatibility work.
