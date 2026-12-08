use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::content::{
    Consumable, ConsumableKind, DeckKind, Edition, Enhancement, Joker, JokerKind, Seal,
    SpectralKind, Sticker, TarotKind,
};
use balatro_core::poker::{HandLevels, PokerHand};
use balatro_core::run::{Phase, RunState};
use balatro_core::stake::Stake;
use serde_json::{Value, json};

fn consumable_kind(id: &str) -> ConsumableKind {
    if let Some(kind) = TarotKind::from_id(id) {
        return ConsumableKind::Tarot(kind);
    }
    if let Some(kind) = SpectralKind::from_id(id) {
        return ConsumableKind::Spectral(kind);
    }
    let hand = match id {
        "c_mercury" => PokerHand::Pair,
        "c_venus" => PokerHand::ThreeOfAKind,
        "c_earth" => PokerHand::FullHouse,
        "c_mars" => PokerHand::FourOfAKind,
        "c_jupiter" => PokerHand::Flush,
        "c_saturn" => PokerHand::Straight,
        "c_uranus" => PokerHand::TwoPair,
        "c_neptune" => PokerHand::StraightFlush,
        "c_pluto" => PokerHand::HighCard,
        "c_planet_x" => PokerHand::FiveOfAKind,
        "c_ceres" => PokerHand::FlushHouse,
        "c_eris" => PokerHand::FlushFive,
        other => panic!("unknown consumable {other}"),
    };
    ConsumableKind::Planet(hand)
}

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
        Edition::Negative => "Negative",
        Edition::Polychrome => "Polychrome",
        Edition::Holographic => "Holographic",
        Edition::Foil => "Foil",
    }
}

fn seal_name(value: Seal) -> &'static str {
    match value {
        Seal::None => "None",
        Seal::Red => "Red",
        Seal::Blue => "Blue",
        Seal::Gold => "Gold",
        Seal::Purple => "Purple",
    }
}

fn enhancement_name(value: Enhancement) -> &'static str {
    match value {
        Enhancement::None => "c_base",
        Enhancement::Bonus => "m_bonus",
        Enhancement::Mult => "m_mult",
        Enhancement::Wild => "m_wild",
        Enhancement::Glass => "m_glass",
        Enhancement::Steel => "m_steel",
        Enhancement::Stone => "m_stone",
        Enhancement::Gold => "m_gold",
        Enhancement::Lucky => "m_lucky",
    }
}

fn add_joker(run: &mut RunState, id: &str, edition_value: Edition, eternal: bool) {
    let mut joker = Joker::new(JokerKind::from_id(id).unwrap());
    joker.edition = edition_value;
    if eternal {
        joker.stickers.push(Sticker::Eternal);
    }
    run.jokers.push(joker);
    if !run.used_jokers.iter().any(|used| used == id) {
        run.used_jokers.push(id.to_string());
    }
}

fn prepare_run(id: &str, seed: &str) -> (RunState, Vec<usize>) {
    let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
    run.phase = Phase::Shop;
    run.money = 10;
    run.hand_size = 8;
    run.round_hand_size = 8;
    run.deck.cards.clear();
    run.discard_pile.clear();
    run.hand = vec![
        Card::new(Rank::Ace, Suit::Spades),
        Card::new(Rank::Ace, Suit::Hearts),
        Card::new(Rank::King, Suit::Clubs),
        Card::new(Rank::Queen, Suit::Diamonds),
        Card::new(Rank::Two, Suit::Spades),
        Card::new(Rank::Three, Suit::Hearts),
        Card::new(Rank::Four, Suit::Clubs),
        Card::new(Rank::Five, Suit::Diamonds),
    ];
    for (index, card) in run.hand.iter_mut().enumerate() {
        card.serial_id = index as u32 + 1;
    }
    run.next_card_id = 9;
    run.last_tarot_planet = Some(ConsumableKind::Tarot(TarotKind::Strength));
    run.hand_levels = HandLevels::new();
    run.used_jokers.push("c_base".to_string());

    let mut targets = Vec::new();
    match id {
        "c_magician" | "c_empress" | "c_heirophant" | "c_strength" | "c_hanged_man" | "c_death" => {
            targets.extend([0, 1]);
        }
        "c_star" | "c_moon" | "c_sun" | "c_world" => targets.extend([0, 1, 2]),
        "c_lovers" | "c_chariot" | "c_justice" | "c_devil" | "c_tower" | "c_talisman"
        | "c_aura" | "c_deja_vu" | "c_trance" | "c_medium" | "c_cryptid" => targets.push(0),
        _ => {}
    }
    match id {
        "c_wheel_of_fortune" | "c_ectoplasm" | "c_hex" => {
            add_joker(&mut run, "j_jolly", Edition::None, false);
            add_joker(&mut run, "j_blue_joker", Edition::None, false);
            add_joker(&mut run, "j_greedy_joker", Edition::Foil, false);
        }
        "c_ankh" => {
            add_joker(&mut run, "j_jolly", Edition::None, false);
            add_joker(&mut run, "j_blue_joker", Edition::None, false);
            add_joker(&mut run, "j_greedy_joker", Edition::None, true);
        }
        "c_temperance" => {
            add_joker(&mut run, "j_jolly", Edition::None, false);
            add_joker(&mut run, "j_blue_joker", Edition::None, false);
        }
        _ => {}
    }
    let kind = consumable_kind(id);
    run.consumables.push(Consumable::new(kind));
    if !run.used_jokers.iter().any(|used| used == id) {
        run.used_jokers.push(id.to_string());
    }
    (run, targets)
}

fn snapshot(run: &RunState, consumed_id: &str) -> Value {
    let hand: Vec<Value> = run
        .hand
        .iter()
        .map(|card| {
            json!({
                "rank": card.rank.value(),
                "suit": suit_name(card.suit),
                "center": enhancement_name(card.enhancement),
                "edition": edition_name(card.edition),
                "seal": seal_name(card.seal),
            })
        })
        .collect();
    let jokers: Vec<Value> = run
        .jokers
        .iter()
        .map(|joker| {
            json!({
                "key": joker.kind.id(),
                "edition": edition_name(joker.edition),
                "eternal": joker.stickers.contains(&Sticker::Eternal),
            })
        })
        .collect();
    let mut used = run
        .used_jokers
        .iter()
        .filter(|key| {
            key.as_str() != "c_base" && key.as_str() != "e_base" && key.as_str() != consumed_id
        })
        .cloned()
        .collect::<Vec<_>>();
    used.sort();
    let mut levels = serde_json::Map::new();
    for hand in PokerHand::ALL
        .into_iter()
        .filter(|hand| *hand != PokerHand::RoyalFlush)
    {
        levels.insert(hand.name().to_string(), json!(run.hand_levels.level(hand)));
    }
    json!({
        "money": run.money,
        "hand_size": run.hand_size,
        "hand": hand,
        "jokers": jokers,
        "consumables": run.consumables.iter().map(|item| item.kind.id()).collect::<Vec<_>>(),
        "levels": Value::Object(levels),
        "used_jokers": used,
    })
}

#[test]
fn consumable_effects_match_lua_golden_vectors() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/consumable_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let seed = if id == "c_wheel_of_fortune" {
            "WHEEL0001"
        } else {
            &format!("CONSUMABLE:{id}")
        };
        let (mut run, targets) = prepare_run(id, seed);
        run.use_consumable(0, &targets)
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        let mut expected = case["after"].clone();
        let expected_consumables = expected["consumables"].as_array_mut().unwrap();
        expected_consumables.retain(|key| key.as_str() != Some(id));
        let expected_used = expected["used_jokers"].as_array_mut().unwrap();
        expected_used.retain(|key| key.as_str() != Some("c_base") && key.as_str() != Some(id));
        assert_eq!(snapshot(&run, id), expected, "{id}");
    }
}
