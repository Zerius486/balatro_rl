use crate::content::{BoosterKind, DeckKind, Edition, TagKind};
use crate::poker::{HandLevels, PokerHand};
use crate::run::{Phase, RunState, ShopItemKind};
use crate::stake::Stake;
use serde_json::Value;

fn base_run(seed: &str) -> RunState {
    let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
    run.phase = Phase::Shop;
    run.money = 10;
    run.stats.skips = 2;
    run.stats.hands_played = 3;
    run.stats.unused_discards = 4;
    run.base_hands = 4;
    run.hands_left = 4;
    run.base_discards = 3;
    run.discards_left = 3;
    run.hand_size = 8;
    run.round_hand_size = 8;
    run.joker_slots = 5;
    run.consumable_slots = 2;
    run.base_reroll_cost = 5;
    run.hand_levels = HandLevels::new();
    run.pending_tags.clear();
    run.tags.clear();
    run.pack = None;
    run.boss_rerolls = 0;
    run.coupon_next_shop = false;
    run.coupon_stacks = 0;
    run.double_tag_next = false;
    run.double_tags = 0;
    run.d6_next_shop = false;
    run.d6_stacks = 0;
    run.juggle_next_round = false;
    run.juggle_stacks = 0;
    run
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

fn pack_id(kind: BoosterKind) -> &'static str {
    match kind {
        BoosterKind::ArcanaMega => "booster_arcana_mega",
        BoosterKind::CelestialMega => "booster_celestial_mega",
        BoosterKind::SpectralNormal => "booster_spectral_normal",
        BoosterKind::StandardMega => "booster_standard_mega",
        BoosterKind::BuffoonMega => "booster_buffoon_mega",
        _ => panic!("unexpected tag pack"),
    }
}

#[test]
fn tag_effects_match_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/tag_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let expected = &case["after"];
        let mut run = base_run(&format!("TAG:{id}"));
        let tag = TagKind::from_id(id).unwrap();
        match id {
            "tag_uncommon" | "tag_rare" => {
                run.shop_slots = 1;
                run.pending_tags.push(tag);
                let shop = run.generate_shop();
                let joker = shop
                    .items
                    .iter()
                    .find_map(|item| match &item.kind {
                        ShopItemKind::Joker(joker) => Some((joker, item.cost)),
                        _ => None,
                    })
                    .unwrap();
                let expected_joker = &expected["shop_jokers"][0];
                assert_eq!(
                    joker.0.kind.id(),
                    expected_joker["key"].as_str().unwrap(),
                    "{id}"
                );
                assert_eq!(
                    joker.0.kind.rarity() as u8,
                    expected_joker["rarity"].as_u64().unwrap() as u8,
                    "{id}"
                );
                assert_eq!(
                    edition_name(joker.0.edition),
                    expected_joker["edition"].as_str().unwrap(),
                    "{id}"
                );
                assert_eq!(joker.1, 0, "{id}");
            }
            "tag_negative" | "tag_foil" | "tag_holo" | "tag_polychrome" => {
                run.shop_slots = 1;
                run.joker_rate = 100.0;
                run.tarot_rate = 0.0;
                run.planet_rate = 0.0;
                run.playing_card_rate = 0.0;
                run.spectral_rate = 0.0;
                run.pending_tags.push(tag);
                let shop = run.generate_shop();
                let joker = shop
                    .items
                    .iter()
                    .find_map(|item| match &item.kind {
                        ShopItemKind::Joker(joker) => Some((joker, item.cost)),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(
                    edition_name(joker.0.edition),
                    expected["shop_jokers"][0]["edition"].as_str().unwrap(),
                    "{id}"
                );
                assert_eq!(joker.1, 0, "{id}");
            }
            "tag_investment" => {
                run.apply_tag(tag);
                assert_eq!(
                    run.pending_investment * 25,
                    expected["result_dollars"].as_u64().unwrap() as u32
                );
            }
            "tag_voucher" => {
                run.shop_slots = 0;
                run.voucher = None;
                run.pending_tags.push(tag);
                let shop = run.generate_shop();
                let added_vouchers = shop
                    .items
                    .iter()
                    .filter(|item| {
                        matches!(&item.kind, ShopItemKind::Voucher(_)) && item.cost == 10
                    })
                    .count();
                assert_eq!(
                    added_vouchers,
                    expected["shop_vouchers"].as_array().unwrap().len(),
                    "{id}"
                );
            }
            "tag_boss" => {
                let before_rng = run.rng.clone();
                run.apply_tag(tag);
                assert_ne!(run.rng, before_rng, "{id}");
                assert_eq!(run.boss_rerolls, 0, "{id}");
            }
            "tag_standard" | "tag_charm" | "tag_meteor" | "tag_buffoon" | "tag_ethereal" => {
                run.apply_tag(tag);
                let expected_pack = expected["used_pack"].as_str().unwrap();
                let expected_id = match expected_pack {
                    "p_standard_mega_1" => "booster_standard_mega",
                    "p_arcana_mega_1" => "booster_arcana_mega",
                    "p_celestial_mega_1" => "booster_celestial_mega",
                    "p_buffoon_mega_1" => "booster_buffoon_mega",
                    "p_spectral_normal_1" => "booster_spectral_normal",
                    other => panic!("unknown pack {other}"),
                };
                assert_eq!(pack_id(run.pack.unwrap().kind), expected_id, "{id}");
            }
            "tag_handy" | "tag_garbage" | "tag_skip" | "tag_economy" => {
                run.apply_tag(tag);
                assert_eq!(
                    run.money,
                    expected["money"].as_i64().unwrap() as i32,
                    "{id}"
                );
            }
            "tag_coupon" => {
                run.apply_tag(tag);
                let shop = run.generate_shop();
                for item in &shop.items {
                    if matches!(item.kind, ShopItemKind::Voucher(_)) {
                        assert!(item.cost > 0, "{id} voucher should not be free");
                    } else {
                        assert_eq!(item.cost, 0, "{id}");
                    }
                }
            }
            "tag_double" => {
                run.add_tag(tag);
                assert_eq!(run.double_tags, 1, "{id}");
                run.add_tag(TagKind::Handy);
                assert_eq!(run.money, 16, "{id}");
                assert_eq!(run.double_tags, 0, "{id}");
            }
            "tag_juggle" => {
                run.apply_tag(tag);
                run.phase = Phase::BlindSelect;
                run.start_round();
                assert_eq!(
                    run.round_hand_size,
                    expected["hand_size"].as_u64().unwrap() as usize,
                    "{id}"
                );
            }
            "tag_d_six" => {
                run.apply_tag(tag);
                let shop = run.generate_shop();
                assert_eq!(
                    shop.reroll_cost,
                    expected["reroll_current"].as_i64().unwrap() as i32,
                    "{id}"
                );
            }
            "tag_top_up" => {
                run.apply_tag(tag);
                let keys = run
                    .jokers
                    .iter()
                    .map(|joker| joker.kind.id())
                    .collect::<Vec<_>>();
                let expected_keys = expected["jokers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|joker| joker["key"].as_str().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(keys, expected_keys, "{id}");
            }
            "tag_orbital" => {
                run.apply_tag(tag);
                for hand in PokerHand::ALL
                    .into_iter()
                    .filter(|hand| *hand != PokerHand::RoyalFlush)
                {
                    assert_eq!(
                        run.hand_levels.level(hand),
                        expected["levels"][hand.name()].as_u64().unwrap() as u32,
                        "{id} {hand:?}"
                    );
                }
            }
            other => panic!("unhandled tag {other}"),
        }
    }
}
