use balatro_core::cards::{Card, Suit};
use balatro_core::content::{Consumable, DeckKind, Edition, Joker};
use balatro_core::poker::PokerHand;
use balatro_core::rng::{BalatroPseudoRandom, RunRng};
use balatro_core::run::{BlindKind, PackOption, Phase, RunError, RunState, ShopItemKind};
use balatro_core::stake::Stake;
use serde_json::{Map, Value, json};

fn suit_name(value: Suit) -> &'static str {
    match value {
        Suit::Clubs => "Clubs",
        Suit::Diamonds => "Diamonds",
        Suit::Hearts => "Hearts",
        Suit::Spades => "Spades",
    }
}

fn edition_name(value: Edition) -> &'static str {
    match value {
        Edition::None => "None",
        Edition::Foil => "Foil",
        Edition::Holographic => "Holographic",
        Edition::Polychrome => "Polychrome",
        Edition::Negative => "Negative",
    }
}

fn cards(cards: &[Card]) -> Vec<Value> {
    cards
        .iter()
        .map(|card| {
            json!({
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "serial": card.serial_id,
                "enhancement": card.enhancement.id(),
            })
        })
        .collect()
}

fn joker_info(joker: &Joker) -> Value {
    json!({
        "key": joker.kind.id(),
        "edition": edition_name(joker.edition),
        "eternal": joker.stickers.contains(&balatro_core::content::Sticker::Eternal),
        "perishable": joker.stickers.contains(&balatro_core::content::Sticker::Perishable),
        "rental": joker.stickers.contains(&balatro_core::content::Sticker::Rental),
    })
}

fn consumable_info(consumable: &Consumable) -> Value {
    json!({
        "key": consumable.kind.id(),
        "edition": edition_name(consumable.edition),
        "eternal": false,
        "perishable": false,
        "rental": false,
    })
}

fn snapshot(run: &RunState) -> Value {
    let mut used_jokers = run.used_jokers.clone();
    used_jokers.sort();
    let mut used_vouchers = run
        .vouchers
        .iter()
        .map(|voucher| voucher.id())
        .collect::<Vec<_>>();
    used_vouchers.sort();
    let hand_levels = PokerHand::ALL
        .into_iter()
        .filter(|hand| *hand != PokerHand::RoyalFlush)
        .map(|hand| (hand.name().to_string(), json!(run.hand_levels.level(hand))))
        .collect::<Map<String, Value>>();
    let state = match run.phase {
        Phase::BlindSelect => "blind_select",
        Phase::Playing => "playing",
        Phase::RoundEnd | Phase::CashOut => "round_end",
        Phase::Shop => "shop",
        Phase::PackOpen => "pack_open",
        Phase::PackTarget => "pack_target",
        Phase::GameOver => "game_over",
        Phase::Win => "win",
    };
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<Map<String, Value>>(),
        RunRng::Native(_) => Map::new(),
    };
    let mut shop_jokers = Vec::new();
    let mut shop_vouchers = Vec::new();
    let mut shop_booster = Vec::new();
    if let Some(shop) = &run.shop {
        for item in &shop.items {
            let info = match &item.kind {
                ShopItemKind::Joker(joker) => {
                    shop_jokers.push(json!({"key": joker.kind.id(), "edition": edition_name(joker.edition), "eternal": joker.stickers.contains(&balatro_core::content::Sticker::Eternal), "perishable": joker.stickers.contains(&balatro_core::content::Sticker::Perishable), "rental": joker.stickers.contains(&balatro_core::content::Sticker::Rental), "cost": item.cost}));
                    continue;
                }
                ShopItemKind::Consumable(consumable) => {
                    shop_jokers.push(json!({"key": consumable.kind.id(), "edition": edition_name(consumable.edition), "eternal": false, "perishable": false, "rental": false, "cost": item.cost}));
                    continue;
                }
                ShopItemKind::Voucher(voucher) => {
                    json!({"key": voucher.id(), "edition": "None", "eternal": false, "perishable": false, "rental": false, "cost": item.cost})
                }
                ShopItemKind::Pack(pack) => {
                    json!({"key": pack.id(), "edition": "None", "eternal": false, "perishable": false, "rental": false, "cost": item.cost})
                }
                ShopItemKind::Card(card) => {
                    json!({"key": card.enhancement.id(), "edition": edition_name(card.edition), "eternal": false, "perishable": false, "rental": false, "cost": item.cost})
                }
            };
            match item.kind {
                ShopItemKind::Voucher(_) => shop_vouchers.push(info),
                ShopItemKind::Pack(_) => shop_booster.push(info),
                _ => {}
            }
        }
    }
    let pack_cards = run.pack.as_ref().map_or_else(Vec::new, |pack| {
        pack.options
            .iter()
            .enumerate()
            .filter(|(index, _)| !pack.picked.contains(index))
            .map(|(_, option)| match option {
                PackOption::Joker(joker) => json!({"key": joker.kind.id(), "edition": edition_name(joker.edition), "eternal": joker.stickers.contains(&balatro_core::content::Sticker::Eternal), "perishable": joker.stickers.contains(&balatro_core::content::Sticker::Perishable), "rental": joker.stickers.contains(&balatro_core::content::Sticker::Rental), "rank": null, "suit": null, "seal": "None"}),
                PackOption::Consumable(consumable) => json!({"key": consumable.kind.id(), "edition": edition_name(consumable.edition), "eternal": false, "perishable": false, "rental": false, "rank": null, "suit": null, "seal": "None"}),
                PackOption::Card(card) => json!({"key": card.enhancement.id(), "edition": edition_name(card.edition), "eternal": false, "perishable": false, "rental": false, "rank": card.rank.value(), "suit": suit_name(card.suit), "seal": match card.seal { balatro_core::content::Seal::None => "None", balatro_core::content::Seal::Gold => "Gold", balatro_core::content::Seal::Red => "Red", balatro_core::content::Seal::Blue => "Blue", balatro_core::content::Seal::Purple => "Purple" }}),
            })
            .collect()
    });
    json!({
        "state": state,
        "ante": run.ante,
        "blind_ante": run.blind_ante,
        "blind": match run.blind_on_deck { BlindKind::Small => "Small", BlindKind::Big => "Big", BlindKind::Boss => "Boss" },
        "boss": run.boss.id(),
        "money": run.money,
        "hands_left": run.hands_left,
        "discards_left": run.discards_left,
        "chips": run.round_score as i64,
        "target": run.target_score as i64,
        "deck": cards(&run.deck.cards),
        "hand": cards(&run.hand),
        "discard": cards(&run.discard_pile),
        "small_tag": run.small_tag.map(|tag| tag.id()).unwrap_or("None"),
        "big_tag": run.big_tag.map(|tag| tag.id()).unwrap_or("None"),
        "voucher": run.voucher.map(|voucher| voucher.id()).unwrap_or("None"),
        "rng_states": Value::Object(rng_states),
        "jokers": run.jokers.iter().map(joker_info).collect::<Vec<_>>(),
        "consumables": run.consumables.iter().map(consumable_info).collect::<Vec<_>>(),
        "shop_jokers": shop_jokers,
        "shop_vouchers": shop_vouchers,
        "shop_booster": shop_booster,
        "pack_cards": pack_cards,
        "used_jokers": used_jokers,
        "used_vouchers": used_vouchers,
        "hand_size": run.hand_size,
        "joker_slots": run.joker_slots,
        "consumable_slots": run.consumable_slots,
        "hand_levels": Value::Object(hand_levels),
        "consumable_usage": {
            "tarot": run.stats.tarots_used,
            "planet": run.stats.planets_used,
            "spectral": run.stats.spectrals_used,
        },
        "reroll_cost": if run.phase == Phase::Shop {
            run.shop.as_ref().map_or(0, |shop| shop.effective_reroll_cost())
        } else {
            0
        },
    })
}

fn first_difference(left: &Value, right: &Value, path: &str) -> Option<String> {
    match (left, right) {
        (Value::Object(left), Value::Object(right)) => {
            for (key, value) in left {
                let Some(right_value) = right.get(key) else {
                    return Some(format!("{path}.{key}: missing on right"));
                };
                if let Some(diff) = first_difference(value, right_value, &format!("{path}.{key}")) {
                    return Some(diff);
                }
            }
            for key in right.keys() {
                if !left.contains_key(key) {
                    return Some(format!("{path}.{key}: missing on left"));
                }
            }
            None
        }
        (Value::Array(left), Value::Array(right)) => {
            if left.len() != right.len() {
                return Some(format!("{path}: length {} != {}", left.len(), right.len()));
            }
            for (index, (left, right)) in left.iter().zip(right).enumerate() {
                if let Some(diff) = first_difference(left, right, &format!("{path}[{index}]")) {
                    return Some(diff);
                }
            }
            None
        }
        (Value::Number(left), Value::Number(right)) => {
            let left = left.as_f64().unwrap();
            let right = right.as_f64().unwrap();
            ((left - right).abs() > 1e-12).then(|| format!("{path}: {left} != {right}"))
        }
        _ => (left != right).then(|| format!("{path}: {left} != {right}")),
    }
}

fn apply_action(run: &mut RunState, action: &Value) -> Result<(), RunError> {
    let kind = action["kind"].as_str().unwrap();
    match kind {
        "select_blind" => run.select_blind(),
        "play" => {
            let indices = action["indices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap() as usize)
                .collect::<Vec<_>>();
            run.play(&indices).map(|_| ())
        }
        "discard" => {
            let indices = action["indices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap() as usize)
                .collect::<Vec<_>>();
            run.discard(&indices)
        }
        "continue" => run.continue_run(),
        "cash_out" => run.cash_out(),
        "reroll" => run.reroll(),
        "sell_joker" => run.sell_joker(action["index"].as_u64().unwrap() as usize),
        "use_consumable" => {
            let targets = action["targets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap() as usize)
                .collect::<Vec<_>>();
            run.use_consumable(action["index"].as_u64().unwrap() as usize, &targets)
        }
        "buy_joker" => run.buy(action["index"].as_u64().unwrap() as usize),
        "buy_voucher" => {
            let index = run
                .shop
                .as_ref()
                .unwrap()
                .items
                .iter()
                .position(|item| matches!(item.kind, ShopItemKind::Voucher(_)))
                .unwrap();
            run.buy(index)
        }
        "buy_pack" => {
            let wanted = action["index"].as_u64().unwrap() as usize;
            let index = run
                .shop
                .as_ref()
                .unwrap()
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| matches!(item.kind, ShopItemKind::Pack(_)))
                .nth(wanted)
                .map(|(index, _)| index)
                .unwrap();
            run.buy(index)
        }
        "open_pack" => run.open_pack(action["index"].as_u64().unwrap() as usize),
        "skip_pack" => run.skip_pack(),
        other => panic!("unknown action {other}"),
    }
}

fn assert_case_matches(case: &Value) {
    let seed = case["seed"].as_str().unwrap();
    let deck_id = case["deck_id"].as_str().unwrap();
    let stake_number = case["stake"].as_u64().unwrap() as usize;
    let mut run = RunState::new_with_deck_balatro(
        seed,
        Stake::ALL[stake_number - 1],
        DeckKind::from_id(deck_id).unwrap(),
    );
    for (frame, entry) in case["frames"].as_array().unwrap().iter().enumerate() {
        let action = &entry["action"];
        if !action.is_null() {
            apply_action(&mut run, action).unwrap_or_else(|error| {
                panic!("{seed} frame {frame} action {action}: {error}");
            });
        }
        let actual = snapshot(&run);
        if let Some(diff) = first_difference(&actual, &entry["state"], "$") {
            panic!(
                "{seed} frame {frame}: {diff}; actual state={} ante={} blind={} chips={} target={} hand={:?}; used_jokers actual={:?} expected={:?}",
                actual["state"],
                actual["ante"],
                actual["blind"],
                actual["chips"],
                actual["target"],
                actual["hand"],
                actual["used_jokers"],
                entry["state"]["used_jokers"]
            );
        }
    }
}

#[test]
fn natural_shop_and_pack_actions_match_lua_frame_by_frame() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/natural_action_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        assert_case_matches(case);
    }
}

#[test]
fn extended_natural_actions_match_lua_frame_by_frame() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/natural_extended_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        assert_case_matches(case);
    }
}

#[test]
fn targeted_pack_consumables_match_lua_frame_by_frame() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/natural_targeted_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        assert_case_matches(case);
    }
}
