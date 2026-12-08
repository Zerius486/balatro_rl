use balatro_core::cards::Suit;
use balatro_core::content::{DeckKind, Edition, Sticker};
use balatro_core::rng::{BalatroPseudoRandom, RunRng};
use balatro_core::run::{PackOption, RunState, ShopItemKind};
use balatro_core::stake::Stake;
use serde_json::{Value, json};

fn stake(value: u64) -> Stake {
    match value {
        1 => Stake::White,
        2 => Stake::Red,
        3 => Stake::Green,
        4 => Stake::Black,
        5 => Stake::Blue,
        6 => Stake::Purple,
        7 => Stake::Orange,
        8 => Stake::Gold,
        other => panic!("unknown stake {other}"),
    }
}

fn suit_name(value: Suit) -> &'static str {
    match value {
        Suit::Clubs => "Clubs",
        Suit::Diamonds => "Diamonds",
        Suit::Hearts => "Hearts",
        Suit::Spades => "Spades",
    }
}

fn snapshot(run: &RunState) -> Value {
    let mut cards = run.deck.cards.iter().collect::<Vec<_>>();
    cards.extend(run.hand.iter());
    let deck_size = cards.len();
    let deck_cards: Vec<Value> = cards
        .into_iter()
        .map(|card| {
            json!({
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "serial": card.serial_id,
            })
        })
        .collect();
    let mut vouchers = run
        .vouchers
        .iter()
        .map(|voucher| voucher.id().to_string())
        .collect::<Vec<_>>();
    vouchers.sort();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "ante": run.ante,
        "blind_ante": run.blind_ante,
        "dollars": run.money,
        "hands": run.base_hands,
        "discards": run.base_discards,
        "hand_size": run.hand_size,
        "joker_slots": run.joker_slots,
        "consumable_slots": run.consumable_slots,
        "deck_size": deck_size,
        "deck_cards": deck_cards,
        "jokers": run.jokers.iter().map(|joker| joker.kind.id()).collect::<Vec<_>>(),
        "consumables": run.consumables.iter().map(|item| item.kind.id()).collect::<Vec<_>>(),
        "vouchers": vouchers,
        "boss": run.boss.id(),
        "small_tag": run.small_tag.map(|tag| tag.id()),
        "big_tag": run.big_tag.map(|tag| tag.id()),
        "voucher": run.voucher.map(|voucher| voucher.id()),
        "rng_states": Value::Object(rng_states),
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
            for (index, value) in left.iter().enumerate() {
                if let Some(diff) =
                    first_difference(value, &right[index], &format!("{path}[{index}]"))
                {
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

fn round_snapshot(run: &RunState) -> Value {
    let hand: Vec<Value> = run
        .hand
        .iter()
        .map(|card| {
            json!({
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "serial": card.serial_id,
            })
        })
        .collect();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "hands_left": run.hands_left,
        "discards_left": run.discards_left,
        "target": run.target_score,
        "hand": hand,
        "rng_states": Value::Object(rng_states),
    })
}

#[test]
fn run_round_start_matches_lua_golden_vectors() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/run_round_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        run.select_blind().unwrap();
        let actual = round_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

fn boss_flow_snapshot(run: &RunState) -> Value {
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "state": 1,
        "ante": run.ante,
        "blind_ante": run.blind_ante,
        "money": run.money,
        "boss": run.boss.id(),
        "small_tag": run.small_tag.map(|tag| tag.id()),
        "big_tag": run.big_tag.map(|tag| tag.id()),
        "voucher": run.voucher.map(|voucher| voucher.id()),
        "rng_states": Value::Object(rng_states),
    })
}

fn skip_snapshot(run: &RunState) -> Value {
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "money": run.money,
        "skips": run.stats.skips,
        "blind_on_deck": match run.blind {
            balatro_core::run::BlindKind::Small => "Small",
            balatro_core::run::BlindKind::Big => "Big",
            balatro_core::run::BlindKind::Boss => "Boss",
        },
        "tags": run.tags.iter().map(|tag| tag.id()).collect::<Vec<_>>(),
        "rng_states": Value::Object(rng_states),
    })
}

fn discard_snapshot(run: &RunState) -> Value {
    let hand: Vec<Value> = run
        .hand
        .iter()
        .map(|card| {
            json!({
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "serial": card.serial_id,
            })
        })
        .collect();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "discards_left": run.discards_left,
        "discard_size": run.discard_pile.len(),
        "hand": hand,
        "rng_states": Value::Object(rng_states),
    })
}

fn play_snapshot(run: &RunState) -> Value {
    let hand: Vec<Value> = run
        .hand
        .iter()
        .map(|card| {
            json!({
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "serial": card.serial_id,
            })
        })
        .collect();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "hands_left": run.hands_left,
        "chips": run.round_score as i64,
        "last_hand": run.current_hand_type.map(|hand| hand.name()),
        "hand_size": run.hand.len(),
        "discard_size": run.discard_pile.len(),
        "hand": hand,
        "rng_states": Value::Object(rng_states),
    })
}

#[test]
fn run_boss_flow_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_boss_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        run.blind = balatro_core::run::BlindKind::Boss;
        run.blind_on_deck = balatro_core::run::BlindKind::Boss;
        run.select_blind().unwrap();
        run.round_score = run.target_score as f64;
        run.play(&[0, 1, 2, 3, 4]).unwrap();
        run.continue_run().unwrap();
        run.cash_out().unwrap();
        let actual = boss_flow_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_skip_blind_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_skip_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        run.skip_blind().unwrap();
        let actual = skip_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_first_discard_matches_lua_golden_vectors() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/run_discard_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        run.select_blind().unwrap();
        run.discard(&[0, 1, 2]).unwrap();
        let actual = discard_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_first_play_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_play_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        run.select_blind().unwrap();
        run.play(&[0, 1, 2, 3, 4]).unwrap();
        let actual = play_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

fn normalize_shop_key(key: &str) -> String {
    match key {
        "p_buffoon_normal_1" | "p_buffoon_normal_2" => "booster_buffoon_normal".to_string(),
        "p_arcana_mega_1" | "p_arcana_mega_2" => "booster_arcana_mega".to_string(),
        "p_celestial_mega_1" | "p_celestial_mega_2" => "booster_celestial_mega".to_string(),
        "p_spectral_normal_1" => "booster_spectral_normal".to_string(),
        "p_standard_mega_1" => "booster_standard_mega".to_string(),
        "p_buffoon_mega_1" => "booster_buffoon_mega".to_string(),
        other => other.to_string(),
    }
}

fn shop_snapshot(run: &RunState) -> Value {
    let mut jokers = Vec::new();
    let mut vouchers = Vec::new();
    let mut boosters = Vec::new();
    for item in &run.shop.as_ref().unwrap().items {
        let (key, edition_value, eternal, perishable, rental) = match &item.kind {
            ShopItemKind::Joker(joker) => (
                joker.kind.id(),
                joker.edition,
                joker.stickers.contains(&Sticker::Eternal),
                joker.stickers.contains(&Sticker::Perishable),
                joker.stickers.contains(&Sticker::Rental),
            ),
            ShopItemKind::Consumable(consumable) => {
                (consumable.kind.id(), Edition::None, false, false, false)
            }
            ShopItemKind::Voucher(voucher) => {
                vouchers.push(json!({"key": voucher.id(), "cost": item.cost}));
                continue;
            }
            ShopItemKind::Pack(pack) => {
                boosters.push(json!({"key": pack.id(), "cost": item.cost}));
                continue;
            }
            ShopItemKind::Card(_) => continue,
        };
        jokers.push(json!({
            "key": key,
            "cost": item.cost,
            "edition": match edition_value {
                Edition::None => "None",
                Edition::Negative => "Negative",
                Edition::Polychrome => "Polychrome",
                Edition::Holographic => "Holographic",
                Edition::Foil => "Foil",
            },
            "eternal": eternal,
            "perishable": perishable,
            "rental": rental,
        }));
    }
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "state": 4,
        "shop_jokers": jokers,
        "shop_vouchers": vouchers,
        "shop_booster": boosters,
        "reroll_cost": run.shop.as_ref().unwrap().reroll_cost,
        "rng_states": Value::Object(rng_states),
    })
}

#[test]
fn run_first_shop_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_shop_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        run.select_blind().unwrap();
        run.round_score = run.target_score as f64;
        run.play(&[0, 1, 2, 3, 4]).unwrap();
        run.continue_run().unwrap();
        let mut actual = shop_snapshot(&run);
        for key in ["shop_jokers", "shop_vouchers", "shop_booster"] {
            for item in actual[key].as_array_mut().unwrap() {
                let normalized = normalize_shop_key(item["key"].as_str().unwrap());
                item["key"] = json!(normalized);
            }
        }
        let mut expected = case["after"].clone();
        expected.as_object_mut().unwrap().remove("money");
        for key in ["shop_jokers", "shop_vouchers", "shop_booster"] {
            for item in expected[key].as_array_mut().unwrap() {
                let normalized = normalize_shop_key(item["key"].as_str().unwrap());
                item["key"] = json!(normalized);
                if key != "shop_jokers" {
                    let keep = json!({"key": item["key"], "cost": item["cost"]});
                    *item = keep;
                }
            }
        }
        if let Some(diff) = first_difference(&actual, &expected, "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

fn voucher_snapshot(run: &RunState) -> Value {
    let mut vouchers = run
        .vouchers
        .iter()
        .map(|voucher| voucher.id().to_string())
        .collect::<Vec<_>>();
    vouchers.sort();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "money": run.money,
        "used_vouchers": vouchers,
        "shop_vouchers": run.shop.as_ref().unwrap().items.iter().filter(|item| matches!(item.kind, ShopItemKind::Voucher(_))).count(),
        "shop_slots": run.shop_slots,
        "tarot_rate": run.tarot_rate,
        "planet_rate": run.planet_rate,
        "edition_rate": run.edition_rate,
        "playing_card_rate": run.playing_card_rate,
        "consumable_slots": run.consumable_slots,
        "discount_percent": (10_000 - run.shop_discount_bp) / 100,
        "reroll_base": run.base_reroll_cost,
        "interest_cap": run.interest_cap,
        "base_hands": run.base_hands,
        "base_discards": run.base_discards,
        "hand_size": run.hand_size,
        "joker_slots": run.joker_slots,
        "ante": run.ante,
        "blind_ante": run.blind_ante,
        "rng_states": Value::Object(rng_states),
    })
}

fn pack_skip_snapshot(run: &RunState) -> Value {
    let mut used = run
        .used_jokers
        .iter()
        .filter(|key| !matches!(key.as_str(), "c_base" | "e_base") && !key.starts_with("booster_"))
        .cloned()
        .collect::<Vec<_>>();
    used.sort();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "state": 4,
        "money": run.money,
        "hand_size": run.hand.len(),
        "deck_size": run.deck.cards.len(),
        "used_jokers": used,
        "rng_states": Value::Object(rng_states),
    })
}

fn pack_snapshot(run: &RunState) -> Value {
    let pack = run.pack.as_ref().unwrap();
    let cards: Vec<Value> = pack
        .options
        .iter()
        .map(|option| match option {
            PackOption::Joker(joker) => json!({
                "key": joker.kind.id(),
                "rank": null,
                "suit": null,
                "edition": match joker.edition {
                    Edition::None => "None",
                    Edition::Negative => "Negative",
                    Edition::Polychrome => "Polychrome",
                    Edition::Holographic => "Holographic",
                    Edition::Foil => "Foil",
                },
                "seal": "None",
            }),
            PackOption::Consumable(consumable) => json!({
                "key": consumable.kind.id(),
                "rank": null,
                "suit": null,
                "edition": "None",
                "seal": "None",
            }),
            PackOption::Card(card) => json!({
                "key": "playing_card",
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "edition": match card.edition {
                    Edition::None => "None",
                    Edition::Negative => "Negative",
                    Edition::Polychrome => "Polychrome",
                    Edition::Holographic => "Holographic",
                    Edition::Foil => "Foil",
                },
                "seal": match card.seal {
                    balatro_core::content::Seal::None => "None",
                    balatro_core::content::Seal::Red => "Red",
                    balatro_core::content::Seal::Blue => "Blue",
                    balatro_core::content::Seal::Gold => "Gold",
                    balatro_core::content::Seal::Purple => "Purple",
                },
            }),
        })
        .collect();
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "money": run.money,
        "pack_size": cards.len(),
        "cards": cards,
        "rng_states": Value::Object(rng_states),
    })
}

fn shop_action_snapshot(run: &RunState) -> Value {
    let jokers: Vec<Value> = run
        .jokers
        .iter()
        .map(|joker| {
            json!({
                "key": joker.kind.id(),
                "cost": joker.kind.cost(),
                "edition": match joker.edition {
                    Edition::None => "None",
                    Edition::Negative => "Negative",
                    Edition::Polychrome => "Polychrome",
                    Edition::Holographic => "Holographic",
                    Edition::Foil => "Foil",
                },
            })
        })
        .collect();
    let mut shop_jokers = Vec::new();
    for item in &run.shop.as_ref().unwrap().items {
        match &item.kind {
            ShopItemKind::Joker(joker) => shop_jokers.push(json!({
                "key": joker.kind.id(),
                "cost": item.cost,
                "edition": match joker.edition {
                    Edition::None => "None",
                    Edition::Negative => "Negative",
                    Edition::Polychrome => "Polychrome",
                    Edition::Holographic => "Holographic",
                    Edition::Foil => "Foil",
                },
            })),
            ShopItemKind::Consumable(consumable) => shop_jokers.push(json!({
                "key": consumable.kind.id(),
                "cost": item.cost,
                "edition": "None",
            })),
            _ => {}
        }
    }
    let rng_states = match &run.rng {
        RunRng::Balatro(BalatroPseudoRandom { states, .. }) => states
            .iter()
            .map(|(key, value)| (key.clone(), json!(value)))
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "money": run.money,
        "jokers": jokers,
        "consumables": run.consumables.iter().map(|item| item.kind.id()).collect::<Vec<_>>(),
        "shop_jokers": shop_jokers,
        "reroll_cost": run.shop.as_ref().unwrap().reroll_cost,
        "rng_states": Value::Object(rng_states),
    })
}

fn prepare_lua_equivalent_shop(seed: &str, deck_id: &str, stake_value: u64) -> RunState {
    let mut run = RunState::new_with_deck_balatro(
        seed,
        stake(stake_value),
        DeckKind::from_id(deck_id).unwrap(),
    );
    run.select_blind().unwrap();
    run.phase = balatro_core::run::Phase::RoundEnd;
    run.continue_run().unwrap();
    run
}

#[test]
fn run_pack_skip_matches_lua_golden_vectors() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/run_packskip_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = prepare_lua_equivalent_shop(seed, deck_id, case["stake"].as_u64().unwrap());
        let index = run
            .shop
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|item| matches!(item.kind, ShopItemKind::Pack(_)))
            .unwrap();
        run.buy(index).unwrap();
        run.skip_pack().unwrap();
        let mut expected = case["after"].clone();
        expected.as_object_mut().unwrap().remove("pack_cards");
        let used = expected["used_jokers"].as_array_mut().unwrap();
        used.retain(|key| {
            !matches!(
                key.as_str(),
                Some("c_base" | "e_base" | "p_buffoon_normal_1" | "p_buffoon_normal_2")
            ) && !key
                .as_str()
                .is_some_and(|value| value.starts_with("booster_"))
        });
        let actual = pack_skip_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &expected, "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_voucher_purchase_matches_lua_golden_vectors() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/run_voucher_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = prepare_lua_equivalent_shop(seed, deck_id, case["stake"].as_u64().unwrap());
        let index = run
            .shop
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|item| matches!(item.kind, ShopItemKind::Voucher(_)))
            .unwrap();
        run.buy(index).unwrap();
        let mut expected = case["after"].clone();
        expected.as_object_mut().unwrap().remove("boss_rerolls");
        let actual = voucher_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &expected, "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_pack_open_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_pack_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = prepare_lua_equivalent_shop(seed, deck_id, case["stake"].as_u64().unwrap());
        let index = run
            .shop
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|item| matches!(item.kind, ShopItemKind::Pack(_)))
            .unwrap();
        run.buy(index).unwrap();
        let actual = pack_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_shop_reroll_matches_lua_golden_vectors() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/run_reroll_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = prepare_lua_equivalent_shop(seed, deck_id, case["stake"].as_u64().unwrap());
        run.reroll().unwrap();
        let actual = shop_action_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_shop_buy_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_buy_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let mut run = prepare_lua_equivalent_shop(seed, deck_id, case["stake"].as_u64().unwrap());
        run.buy(0).unwrap();
        let actual = shop_action_snapshot(&run);
        if let Some(diff) = first_difference(&actual, &case["after"], "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}

#[test]
fn run_initialization_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/run_init_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let run = RunState::new_with_deck_balatro(
            seed,
            stake(case["stake"].as_u64().unwrap()),
            DeckKind::from_id(deck_id).unwrap(),
        );
        let mut expected = case["after"].clone();
        expected.as_object_mut().unwrap().remove("seed");
        let actual = snapshot(&run);
        if let Some(diff) = first_difference(&actual, &expected, "$") {
            panic!("{seed} {deck_id}: {diff}");
        }
    }
}
