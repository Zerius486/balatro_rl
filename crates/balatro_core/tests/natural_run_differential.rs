use balatro_core::cards::Suit;
use balatro_core::content::DeckKind;
use balatro_core::rng::{BalatroPseudoRandom, RunRng};
use balatro_core::run::{Phase, RunState};
use balatro_core::stake::Stake;
use serde_json::{Value, json};

fn suit_name(value: Suit) -> &'static str {
    match value {
        Suit::Clubs => "Clubs",
        Suit::Diamonds => "Diamonds",
        Suit::Hearts => "Hearts",
        Suit::Spades => "Spades",
    }
}

fn cards(cards: &[balatro_core::cards::Card]) -> Vec<Value> {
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

fn snapshot(run: &RunState) -> Value {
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
            .collect::<serde_json::Map<String, Value>>(),
        RunRng::Native(_) => serde_json::Map::new(),
    };
    json!({
        "state": state,
        "ante": run.ante,
        "blind_ante": run.blind_ante,
        "blind": match run.blind_on_deck {
            balatro_core::run::BlindKind::Small => "Small",
            balatro_core::run::BlindKind::Big => "Big",
            balatro_core::run::BlindKind::Boss => "Boss",
        },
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

#[test]
fn natural_run_matches_lua_frame_by_frame() {
    let golden: Value =
        serde_json::from_str(include_str!("../data/natural_run_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let seed = case["seed"].as_str().unwrap();
        let deck_id = case["deck_id"].as_str().unwrap();
        let stake_number = case["stake"].as_u64().unwrap() as usize;
        let mut run = RunState::new_with_deck_balatro(
            seed,
            Stake::ALL[stake_number - 1],
            DeckKind::from_id(deck_id).unwrap(),
        );
        let trace = case["trace"].as_array().unwrap();
        for (frame, expected) in trace.iter().enumerate() {
            let actual = snapshot(&run);
            if let Some(diff) = first_difference(&actual, expected, "$") {
                panic!("{seed}/{deck_id} frame {frame}: {diff}");
            }
            if frame + 1 == trace.len() {
                break;
            }
            match run.phase {
                Phase::BlindSelect => run.select_blind().unwrap(),
                Phase::Playing => {
                    let count = run.hand.len().min(5);
                    let indices: Vec<usize> = (0..count).collect();
                    run.play(&indices).unwrap();
                }
                Phase::RoundEnd | Phase::CashOut => run.continue_run().unwrap(),
                Phase::Shop => run.cash_out().unwrap(),
                Phase::GameOver | Phase::Win => break,
                Phase::PackOpen | Phase::PackTarget => panic!("unexpected pack in no-shop policy"),
            }
        }
    }
}
