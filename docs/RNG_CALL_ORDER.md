# Gameplay RNG call-order inventory

The following keys are used by the reference Balatro 1.0.1o Lua code. The headless engine maps gameplay random consumers to stable keys so they can be differential-tested.

| Reference key | Consumer | Engine status |
| --- | --- | --- |
| `boss` | Boss Blind selection | mapped |
| `Tag{ante}`, `Voucher{ante}`, `Voucher_fromtag` | Skip tags and shop vouchers | mapped |
| `Joker{rarity}{append}{ante}` | Joker rarity pools | mapped with Lua golden vectors |
| `used_jokers`, `find_joker("Showman")` | Created-card pool culling and duplicate allowance | tracked across shop/pack/inventory lifecycle with Lua golden vectors |
| `rarity{ante}{append}` | Joker rarity roll | mapped with Lua golden vectors |
| `front`, `shuffle`, `erratic` | Card fronts, deck shuffle, Erratic Deck | mapped |
| `edi{append}{ante}`, `edition_generic`, `edition_deck` | Editions | shop/pack keys mapped with Lua golden vectors; deck variant pending |
| `etperpoll*`, `packetper*`, `ssjr*`, `packssjr*` | Eternal/Perishable/Rental stickers | mapped with Lua golden vectors |
| `stdset*`, `stdseal*`, `stdsealtype*`, `standard_edition*`, `front{append}{ante}` | Standard Pack and shop playing cards | mapped with Lua golden vectors |
| `pack_generic*` | Booster Pack selection | mapped |
| `misprint`, `bloodstone`, `business`, `parking` | Scoring Jokers | mapped |
| `glass`, `lucky_mult`, `lucky_money` | Card modifiers | mapped |
| `space`, `to_do`, `mail`, `cas`, `idol`, `anc` | Round/state Jokers | mapped |
| `8ball`, `marble`, `sixth_sense`, `superposition`, `halu` | Scoring/creation Jokers | mapped |
| `madness`, `invisible`, `perkeo`, `soul_{type}{ante}` | Joker/consumable creation and copy effects | mapped with create_card golden vectors; complex copy chains still under audit |
| `Joker4` | Legendary Joker pool (Soul) | mapped without an Ante suffix, matching `get_current_pool` |
| `wheel_of_fortune`, `ectoplasm`, `hex`, `ankh_choice` | Tarot/Spectral Joker targeting | mapped with the 52-case consumable oracle |
| `random_destroy`, `familiar_create`, `grim_create`, `incantation_create`, `spe_card`, `immolate` | Spectral destruction/generation | mapped with the 52-case consumable oracle |
| `cert_fr`, `certsl`, `certsltype` | Certificate | mapped |
| `random_destroy`, `familiar_create`, `grim_create`, `incantation_create`, `spe_card` | Spectral card effects | mapped; generated-card enhancement pool excludes Stone and suit order is S/H/D/C |
| `sigil`, `ouija`, `ectoplasm`, `immolate`, `ankh_choice`, `hex` | Spectral card effects | mapped; Immolate sorts by playing-card serial id before the keyed shuffle |
| `wheel_of_fortune`, `aura`, `omen_globe`, `orbital`, `cdt` | Consumable/shop effects | mapped; guaranteed Edition thresholds use the reference 25x poll |
| `hook`, `wheel`, `cerulean_bell`, `crimson_heart`, `final_acorn` | Boss effects | mapped |
| `flipped_card` | Face-down presentation and X-ray Vision | modeled as hidden card ids |
| `illusion` | Illusion shop playing-card type and edition | mapped with Lua golden vectors |
| `orbital`, `top`, `rta`, `uta`, `Voucher_fromtag` | Tag hand selection and shop rewards | mapped with the 24-case Tag oracle |
| `nr{ante}`, `cashout{ante}`, `shop_pack{ante}` | Round-start shuffle, cash-out shuffle, weighted shop Booster | mapped with the integrated headless run oracle |

## Validation strategy

1. Unit Known-Answer Tests for `pseudohash`, `pseudoseed`, and LuaJIT `math.random`.
2. Keyed call tracing for every gameplay random consumer.
3. Golden scenarios that assert the exact key sequence and returned values.
4. Scripted full-flow differential replay against the reference implementation for initialization, round start, discard, play, skip/Tag, shop, reroll, purchase, Booster open/skip, Voucher, Boss, next Ante, and deterministic natural runs through terminal states; rare interactions are still being added.
