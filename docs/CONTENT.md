# Content coverage

The content catalog targets Balatro 1.0.1o and is generated from the sources listed
in `tools/content_sources.md`.

| Category | Count |
| --- | ---: |
| Jokers | 150 |
| Tarot cards | 22 |
| Planet cards | 12 |
| Spectral cards | 18 |
| Vouchers | 32 |
| Decks | 15 |
| Blind entries | 30 |
| Tags | 24 |
| Booster pack types | 15 |
| Enhancements | 8 |
| Editions | 4 |
| Seals | 4 |
| Stickers | 3 |

## Validation

```bash
cargo test -p balatro_core --test content_smoke
uv run python tools/content_coverage.py
```

The smoke suite instantiates every Deck, applies every Voucher, uses every Tarot
and Spectral card, scores with every Joker, and validates every Boss and Booster
definition. The coverage audit checks that every catalog ID is represented in
the Rust content and rule modules.

## Implementation notes

- Content metadata and typed enums are generated from `crates/balatro_core/data/content.json`.
- Gameplay effects are implemented in `crates/balatro_core/src/content.rs` and `run.rs`.
- The simulator defaults to a deterministic native RNG and also provides a LuaJIT/Balatro-compatible backend with golden vectors.
- All 20 official challenges are stored in `crates/balatro_core/data/challenges.json`.
- Complex trigger-order semantics are covered by focused rule tests, Lua-derived poker/Joker/Boss differential vectors, and deterministic fuzz/invariant tests.
- Stateful Jokers, Blueprint/Brainstorm copy chains, retriggers, Oops! All 6s, and Showman/used-Joker pool tracking have dedicated Lua golden coverage.
- All 52 Tarot/Planet/Spectral consumables have dedicated Lua `use_consumeable` golden coverage.
- All 32 Vouchers and 15 Decks have dedicated Lua initialization/effect golden coverage.
- All 24 Tags have dedicated Lua trigger/shop/edition/Booster golden coverage.
