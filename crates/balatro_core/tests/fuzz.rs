//! Deterministic long-run fuzzing, replay, and state-conservation checks.

use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::content::{
    Consumable, ConsumableKind, DeckKind, Edition, JokerKind, SpectralKind, Sticker, TarotKind,
};
use balatro_core::rng::{NativeRng, RngCore};
use balatro_core::run::{BlindKind, PackOption, Phase, RunAction, RunState, ShopItemKind};
use balatro_core::stake::Stake;

fn for_each_subset(
    hand_len: usize,
    minimum: usize,
    maximum: usize,
    mut visit: impl FnMut(&[usize]),
) {
    fn recurse(
        next: usize,
        hand_len: usize,
        minimum: usize,
        maximum: usize,
        current: &mut Vec<usize>,
        visit: &mut impl FnMut(&[usize]),
    ) {
        if (minimum..=maximum).contains(&current.len()) {
            visit(current);
        }
        if current.len() == maximum {
            return;
        }
        for index in next..hand_len {
            current.push(index);
            recurse(index + 1, hand_len, minimum, maximum, current, visit);
            current.pop();
        }
    }
    let mut current = Vec::with_capacity(maximum);
    recurse(0, hand_len, minimum, maximum, &mut current, &mut visit);
}

fn legal_actions(run: &RunState) -> Vec<RunAction> {
    let mut actions = Vec::new();
    match run.phase {
        Phase::BlindSelect => {
            actions.push(RunAction::SelectBlind);
            if run.blind != BlindKind::Boss {
                actions.push(RunAction::SkipBlind);
            }
            if run.boss_rerolls > 0 && can_afford_in_fuzz(run, 10) {
                actions.push(RunAction::RerollBoss);
            }
        }
        Phase::Playing => {
            let hand_len = run.hand.len().min(16);
            if run.hands_left > 0 {
                for_each_subset(hand_len, 1, 5, |indices| {
                    if run.play_indices_valid(indices) {
                        actions.push(RunAction::Play(indices.to_vec()));
                    }
                });
            }
            if run.discards_left > 0 {
                for_each_subset(hand_len, 1, 5, |indices| {
                    if run.play_indices_valid(indices) {
                        actions.push(RunAction::Discard(indices.to_vec()));
                    }
                });
            }
            if hand_len >= 2 {
                actions.push(RunAction::MoveHandCard { from: 0, to: 1 });
                actions.push(RunAction::SortHand {
                    by_suit: !run.sort_by_suit,
                });
            }
        }
        Phase::RoundEnd => actions.push(RunAction::Continue),
        Phase::Shop => {
            if let Some(shop) = &run.shop {
                for (index, item) in shop.items.iter().enumerate() {
                    let has_space = match &item.kind {
                        ShopItemKind::Joker(joker) => {
                            joker.edition == Edition::Negative || run.jokers.len() < run.joker_slots
                        }
                        ShopItemKind::Consumable(consumable) => {
                            consumable.edition == Edition::Negative
                                || run.consumable_slots_used() < run.consumable_slots
                        }
                        ShopItemKind::Pack(_) | ShopItemKind::Card(_) => true,
                        ShopItemKind::Voucher(voucher) => !run.vouchers.contains(voucher),
                    };
                    if can_afford_in_fuzz(run, item.cost) && has_space {
                        actions.push(RunAction::Buy(index));
                    }
                    if let ShopItemKind::Consumable(consumable) = &item.kind
                        && can_afford_in_fuzz(run, item.cost)
                        && RunState::consumable_target_range(consumable.kind).is_none()
                        && run.consumable_can_use(consumable.kind)
                    {
                        actions.push(RunAction::BuyAndUse {
                            index,
                            targets: Vec::new(),
                        });
                    }
                }
            }
            if let Some(shop) = &run.shop
                && (shop.free_rerolls > 0 || can_afford_in_fuzz(run, shop.effective_reroll_cost()))
            {
                actions.push(RunAction::Reroll);
            }
            actions.push(RunAction::CashOut);
        }
        Phase::PackOpen => {
            if let Some(pack) = &run.pack {
                for (index, option) in pack.options.iter().enumerate() {
                    if pack.picked.contains(&index) {
                        continue;
                    }
                    let has_space = match option {
                        PackOption::Consumable(consumable) => {
                            run.consumable_can_use(consumable.kind)
                                && RunState::consumable_target_range(consumable.kind)
                                    .is_none_or(|(minimum, _)| run.hand.len() >= minimum)
                        }
                        PackOption::Joker(joker) => {
                            joker.edition == Edition::Negative || run.jokers.len() < run.joker_slots
                        }
                        PackOption::Card(_) => true,
                    };
                    if has_space {
                        actions.push(RunAction::OpenPack(index));
                    }
                }
            }
            actions.push(RunAction::SkipPack);
        }
        Phase::PackTarget => {
            if let Some((_, consumable)) = run.pending_pack_consumable
                && let Some((minimum, maximum)) = RunState::consumable_target_range(consumable.kind)
            {
                let hand_len = run.hand.len().min(16);
                for_each_subset(hand_len, minimum, maximum, |targets| {
                    if run.consumable_targets_valid(consumable.kind, targets) {
                        actions.push(RunAction::UseConsumable {
                            index: 0,
                            targets: targets.to_vec(),
                        });
                    }
                });
            }
            actions.push(RunAction::SkipPack);
        }
        Phase::CashOut => actions.push(RunAction::CashOut),
        Phase::GameOver | Phase::Win => {}
    }
    if matches!(
        run.phase,
        Phase::BlindSelect | Phase::Playing | Phase::RoundEnd | Phase::Shop | Phase::PackOpen
    ) {
        for (index, joker) in run.jokers.iter().enumerate() {
            if !joker.stickers.contains(&Sticker::Eternal) {
                actions.push(RunAction::SellJoker(index));
            }
        }
        if run.jokers.len() >= 2 && !run.jokers[0].pinned && !run.jokers[1].pinned {
            actions.push(RunAction::MoveJoker { from: 0, to: 1 });
        }
        let hand_len = run.hand.len().min(16);
        for (index, consumable) in run.consumables.iter().enumerate() {
            actions.push(RunAction::SellConsumable(index));
            if let Some((minimum, maximum)) = RunState::consumable_target_range(consumable.kind) {
                if run.consumable_can_use_from_tray(index) {
                    for_each_subset(hand_len, minimum, maximum, |targets| {
                        if run.consumable_targets_valid(consumable.kind, targets) {
                            actions.push(RunAction::UseConsumable {
                                index,
                                targets: targets.to_vec(),
                            });
                        }
                    });
                }
            } else if run.consumable_can_use_from_tray(index) {
                actions.push(RunAction::UseConsumable {
                    index,
                    targets: Vec::new(),
                });
            }
        }
    }
    actions
}

fn can_afford_in_fuzz(run: &RunState, cost: i32) -> bool {
    if cost <= 0 {
        return true;
    }
    let credit_cards = run
        .jokers
        .iter()
        .filter(|joker| joker.kind == JokerKind::CreditCard && !joker.debuffed)
        .count() as i32;
    run.money - cost >= -20 * credit_cards
}

fn assert_invariants(run: &RunState) {
    assert!(run.hand.len() <= 64, "hand capacity invariant");
    assert!(run.jokers.len() <= run.joker_slots, "Joker slot invariant");
    assert!(
        run.consumable_slots_used() <= run.consumable_slots,
        "consumable slot invariant"
    );
    let cards = run.deck.len() + run.discard_pile.len() + run.hand.len();
    let expected = run.starting_deck_size as i64 + run.stats.cards_added as i64
        - run.stats.cards_destroyed as i64;
    assert_eq!(cards as i64, expected, "playing-card conservation");
    if run.phase == Phase::Playing {
        assert!(run.target_score > 0.0, "positive blind target");
    }
    assert!(matches!(
        run.phase,
        Phase::BlindSelect
            | Phase::Playing
            | Phase::RoundEnd
            | Phase::Shop
            | Phase::PackOpen
            | Phase::PackTarget
            | Phase::CashOut
            | Phase::GameOver
            | Phase::Win
    ));
}

fn fuzz_run(mut run: RunState, seed: u64, max_steps: usize) -> bool {
    let mut controller = NativeRng::new(seed);
    for step in 0..max_steps {
        assert_invariants(&run);
        if matches!(run.phase, Phase::GameOver | Phase::Win) {
            return true;
        }
        let legal = legal_actions(&run);
        assert!(!legal.is_empty(), "ready state without legal actions");
        let action = &legal[controller.below(legal.len() as u64) as usize];
        run.apply(action).unwrap_or_else(|error| {
            panic!("legal action {action:?} failed at step {step}: {error}")
        });
    }
    assert_invariants(&run);
    matches!(run.phase, Phase::GameOver | Phase::Win)
}

#[test]
fn random_standard_runs_reach_terminal_states_and_replay_exactly() {
    for seed in 0..4 {
        let run = RunState::new_with_deck(seed, Stake::White, DeckKind::Red);
        assert!(fuzz_run(run, 0x5EED_0000 + seed, 4_000));
    }
}

#[test]
fn random_challenge_runs_preserve_invariants() {
    let challenges = balatro_core::challenge::ChallengeDefinition::all();
    for (index, challenge) in challenges.iter().enumerate() {
        let run = RunState::new_challenge(index as u64 + 100, &challenge.id);
        fuzz_run(run, 0xC4A1_0000 + index as u64, 1_500);
    }
}

#[test]
fn endless_runs_can_cross_ante_eight_without_invariant_violations() {
    let mut run = RunState::new_endless(7, Stake::White, DeckKind::Red);
    run.ante = 8;
    run.blind = BlindKind::Boss;
    run.blind_on_deck = BlindKind::Boss;
    run.select_blind().unwrap();
    run.target_score = 1.0;
    run.play(&[0, 1, 2, 3, 4]).unwrap();
    run.continue_run().unwrap();
    run.cash_out().unwrap();
    assert_eq!(run.ante, 9);
    assert_invariants(&run);
}

#[test]
fn save_load_replay_matches_original_for_twenty_actions() {
    let mut original = RunState::new(99);
    let mut controller = NativeRng::new(0x5EED);
    for _ in 0..25 {
        if matches!(original.phase, Phase::GameOver | Phase::Win) {
            break;
        }
        let legal = legal_actions(&original);
        let action = &legal[controller.below(legal.len() as u64) as usize];
        original.apply(action).unwrap();
    }
    let mut restored = RunState::from_json(&original.to_json()).unwrap();
    for _ in 0..20 {
        if matches!(original.phase, Phase::GameOver | Phase::Win) {
            break;
        }
        let legal = legal_actions(&original);
        let action = &legal[controller.below(legal.len() as u64) as usize];
        original.apply(action).unwrap();
        restored.apply(action).unwrap();
        assert_eq!(original.to_json(), restored.to_json());
    }
}

#[test]
fn every_deck_and_stake_combination_starts_with_valid_invariants() {
    for deck in DeckKind::ALL {
        for stake in Stake::ALL {
            let run = RunState::new_with_deck(7, stake, deck);
            assert_invariants(&run);
        }
    }
}

#[test]
fn every_legal_consumable_action_applies_successfully() {
    fn check(kind: ConsumableKind) {
        let mut run = RunState::new(1);
        run.phase = Phase::Shop;
        run.money = 100;
        run.hand = vec![
            Card::new(Rank::Ace, Suit::Spades),
            Card::new(Rank::King, Suit::Hearts),
            Card::new(Rank::Queen, Suit::Clubs),
            Card::new(Rank::Jack, Suit::Diamonds),
            Card::new(Rank::Ten, Suit::Spades),
        ];
        run.consumables.push(Consumable::new(kind));
        for action in legal_actions(&run) {
            if matches!(action, RunAction::UseConsumable { .. }) {
                let mut copy = run.clone();
                assert!(copy.apply(&action).is_ok(), "{kind:?} {action:?}");
            }
        }
    }

    for tarot in TarotKind::ALL {
        check(ConsumableKind::Tarot(tarot));
    }
    for spectral in SpectralKind::ALL {
        check(ConsumableKind::Spectral(spectral));
    }
}
