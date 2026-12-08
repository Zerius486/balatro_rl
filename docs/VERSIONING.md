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
| `crates/balatro_core/data/consumable_golden.json` | `343e98fb86e947fe31511952d229315104d68c9776a6689d5b4568ffd2a399a8` |
| `crates/balatro_core/data/content.json` | `7dbd8ea2a3dc0681929576441cb891a2ae55ac870c1e7fdf89afcd9d0ea1b040` |
| `crates/balatro_core/data/create_card_golden.json` | `6c610c8480660bc45ab5f4fdbf809b847c5b777e82f9c063bf7fb4e10be9e4c3` |
| `crates/balatro_core/data/create_card_sequence_golden.json` | `03b82fdc979de52d71c50ecd6f5206afba637f22069bf8c64cd686ce9454338a` |
| `crates/balatro_core/data/deck_golden.json` | `12ff3b15af757cbcde4763e3674b16da845d4eb3b0a8ff6b298a6553ce1694aa` |
| `crates/balatro_core/data/joker_golden.json` | `a7f484ccfeb9bc6f94dc51d3b8d33348b90cbee3efdb73669aa701a58ee7cbc8` |
| `crates/balatro_core/data/joker_state_golden.json` | `9fa5fb722b34f8ab032469c558622a212b4b00e938a825d80f8a13d7c83f489e` |
| `crates/balatro_core/data/natural_action_golden.json` | `562e90956b6edcca0d1720cbb210fc879ad8a5ac69bce9930789d90404097817` |
| `crates/balatro_core/data/natural_extended_golden.json` | `28cfd55c0207d673624f4c8dd34da5982f8dee46f1de8be94599d544b869a4a5` |
| `crates/balatro_core/data/natural_run_golden.json` | `0fa49b4f145b073fb6d2e5bf13cbeb8babb6f9f0015dc0bc26721cbf651116e7` |
| `crates/balatro_core/data/natural_targeted_golden.json` | `7f65a93917a5b4b9b1e7020effc3581f119b0164f14c0132415f63e34c088d02` |
| `crates/balatro_core/data/playing_card_golden.json` | `7a75fec7a8c4568a15041f0faf80cbd09440c66112b99ebb0878ad3bec9d90bf` |
| `crates/balatro_core/data/poker_golden.json` | `9728b91200dff850848267daee57bc417d31675ef9274f2bc8b555f3f57f3bb9` |
| `crates/balatro_core/data/rng_golden.json` | `4d00c04875e48038c16a04465d42068ff2c0b496842834982962d38f1600995c` |
| `crates/balatro_core/data/run_boss_golden.json` | `d7b066c6fd3c68d989e06b1b97739410a5a9a88332dcdbaf00cf3247fc9134b1` |
| `crates/balatro_core/data/run_buy_golden.json` | `7e9ecca5a6db006ae8a6072667c61435190b1962a2a738929d4191e5e3067d55` |
| `crates/balatro_core/data/run_discard_golden.json` | `f2b2064517208a15396b2167df30de888b3ab9a47f6bcfa4b234ce092e2f929a` |
| `crates/balatro_core/data/run_init_golden.json` | `be2117ca6fdf0869f5a4281d8097390ce054898fa919d83d21404f93e804089b` |
| `crates/balatro_core/data/run_pack_golden.json` | `386277fd42ebc629686d7c5bd782c80a96601d34b494b2b6e119e54555cd6991` |
| `crates/balatro_core/data/run_packskip_golden.json` | `694ea488b7eb8ccdc010e2248757a2857f0be5ad0f04e1410ecb9acb7e8f3b95` |
| `crates/balatro_core/data/run_play_golden.json` | `8d3de9e65a29b0b39e2664a39330ae53278e551ff5d40b0ce09ac520a5bdc9ec` |
| `crates/balatro_core/data/run_reroll_golden.json` | `f77ad762cf49f59b0dccb3ff09172e4120ae67e80fe5c2d6eb4e6ca05d0d31b7` |
| `crates/balatro_core/data/run_round_golden.json` | `b98e5b4e86f75d327ec4ebb0a436331fa895b27ac4672ff445ab5730d96dcd31` |
| `crates/balatro_core/data/run_shop_golden.json` | `b9349f3ec831e672f44159c5fc0750682f3db7312375f20677312203e59c017f` |
| `crates/balatro_core/data/run_skip_golden.json` | `1b3a55f5250ba193402e42d440a049e54aaa02d3eff8deb67f303da200140f1a` |
| `crates/balatro_core/data/run_voucher_golden.json` | `9bf9b02f5e5ba404d5190d9ed6283c74018f728fd3255d31a5408139582f9d0a` |
| `crates/balatro_core/data/shop_rng_golden.json` | `48e130b5e6dac4be639dfa338ced126f54d31b027ac4368adbb09b975c866bc7` |
| `crates/balatro_core/data/tag_golden.json` | `9e565911e5ff7f16cdc07de591426aa511d98d1f9e62ee11be594ec301bb05f4` |
| `crates/balatro_core/data/voucher_golden.json` | `97d8a2136c70206e9a661a3cc04fc86f0780fe78d72701a3752c4e4ec33cd26d` |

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

1. The official Lua runtime is executed by a scripted headless oracle for initialization, round start, discard, play, skip/Tag, shop creation, reroll, purchase, Booster opening/skipping, targeted Booster consumable selection/cancellation/confirmation, Voucher redemption, Boss completion, next-Ante transition, and deterministic natural runs through terminal states, including consumable use, Joker selling, repeated rerolls, and Ante 2; every possible full-run frame and every rare interaction still need equivalent integrated coverage.
2. Shop rarity, Edition, sticker generation, weighted Booster selection, unavailable-pool resampling, Soul/Black Hole creation, Standard Pack cards, Illusion shop cards, and Showman/used-Joker pool tracking have Lua golden vectors; integrated full-run call order is still being audited.
3. Stateful Jokers, Blueprint/Brainstorm copy chains, retriggers, Oops! All 6s, and Boss hidden-card presentation are covered by focused rule tests, a 52-Joker scoring oracle, a 46-case state/copy/retrigger oracle, and a 191-case Boss oracle, but not by complete official-run replay.
4. `Playing`-phase consumable usage, `Playing`-phase Joker selling, consumable selling, and Joker/hand reordering are not yet exposed.
5. Challenge mode includes the 20 official challenge definitions and custom rules, but not daily-challenge UI/scheduling.
6. The project intentionally excludes UI, audio, commercial assets, official save manipulation, and Mod API support.

## Compatibility policy

- Do not describe catalog coverage as proof of complete semantic equivalence.
- Keep generated data fingerprints in documentation.
- Add new golden scenarios when changing rule semantics.
- Preserve native RNG determinism independently of Balatro compatibility work.
