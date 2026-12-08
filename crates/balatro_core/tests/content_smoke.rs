use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::catalog::{
    BoosterKind, BossId, DeckKind, JokerKind, SpectralKind, TagKind, TarotKind, VoucherKind,
};
use balatro_core::content::{Consumable, ConsumableKind, Joker, apply_jokers};
use balatro_core::poker::HandLevels;
use balatro_core::rng::RunRng;
use balatro_core::run::{Phase, RunState};
use balatro_core::scoring::score_hand;
use balatro_core::stake::Stake;

#[test]
fn catalog_has_expected_content_counts() {
    assert_eq!(JokerKind::ALL.len(), 150);
    assert_eq!(TarotKind::ALL.len(), 22);
    assert_eq!(SpectralKind::ALL.len(), 18);
    assert_eq!(VoucherKind::ALL.len(), 32);
    assert_eq!(DeckKind::ALL.len(), 15);
    assert_eq!(TagKind::ALL.len(), 24);
    assert_eq!(BoosterKind::ALL.len(), 15);
    assert_eq!(BossId::ALL.len(), 28);
}

#[test]
fn catalog_ids_are_unique_and_non_empty() {
    for id in JokerKind::ALL.map(JokerKind::id) {
        assert!(!id.is_empty());
    }
    let joker_ids: std::collections::HashSet<_> =
        JokerKind::ALL.map(JokerKind::id).into_iter().collect();
    assert_eq!(joker_ids.len(), JokerKind::ALL.len());
    let voucher_ids: std::collections::HashSet<_> =
        VoucherKind::ALL.map(VoucherKind::id).into_iter().collect();
    assert_eq!(voucher_ids.len(), VoucherKind::ALL.len());
}

#[test]
fn every_deck_can_start_a_run() {
    for deck in DeckKind::ALL {
        let run = RunState::new_with_deck(7, Stake::White, deck);
        assert_eq!(run.deck_kind, deck);
        assert!(run.hand.is_empty());
        assert!(run.deck.len() >= 40);
    }
}

#[test]
fn every_voucher_can_be_applied() {
    for voucher in VoucherKind::ALL {
        let mut run = RunState::new(7);
        run.apply_voucher(voucher);
        assert!(run.vouchers.contains(&voucher));
    }
}

#[test]
fn every_tarot_can_be_used() {
    for tarot in TarotKind::ALL {
        let mut run = RunState::new(7);
        run.select_blind().unwrap();
        run.phase = Phase::Shop;
        run.jokers.push(Joker::new(JokerKind::Joker));
        if tarot == TarotKind::Fool {
            run.last_tarot_planet = Some(ConsumableKind::Tarot(TarotKind::Strength));
        }
        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(tarot)));
        let targets = if tarot == TarotKind::Death {
            vec![0, 1]
        } else {
            vec![0]
        };
        run.use_consumable(0, &targets)
            .unwrap_or_else(|error| panic!("{} failed: {error}", tarot.name()));
    }
}

#[test]
fn every_spectral_can_be_used() {
    for spectral in SpectralKind::ALL {
        let mut run = RunState::new(7);
        run.select_blind().unwrap();
        run.phase = Phase::Shop;
        run.jokers.push(Joker::new(JokerKind::Joker));
        if spectral == SpectralKind::Ankh {
            run.jokers.push(Joker::new(JokerKind::Joker));
        }
        run.consumables
            .push(Consumable::new(ConsumableKind::Spectral(spectral)));
        let targets = matches!(
            spectral,
            SpectralKind::Talisman
                | SpectralKind::Aura
                | SpectralKind::DejaVu
                | SpectralKind::Trance
                | SpectralKind::Medium
                | SpectralKind::Cryptid
        )
        .then(|| vec![0])
        .unwrap_or_default();
        run.use_consumable(0, &targets)
            .unwrap_or_else(|error| panic!("{} failed: {error}", spectral.name()));
    }
}

#[test]
fn every_joker_can_score_without_panicking() {
    let cards = [
        Card::new(Rank::Ace, Suit::Spades),
        Card::new(Rank::Ace, Suit::Hearts),
        Card::new(Rank::King, Suit::Clubs),
    ];
    for kind in JokerKind::ALL {
        let jokers = [Joker::new(kind)];
        let mut score = score_hand(&cards, &HandLevels::new());
        let mut rng = RunRng::new_native(1);
        apply_jokers(&mut score, &cards, &jokers, 2, 40, &mut rng);
        assert!(score.score > 0.0, "{} produced no score", kind.name());
    }
}

#[test]
fn every_boss_has_a_valid_target() {
    for boss in BossId::ALL {
        assert!(!boss.name().is_empty());
        assert!(boss.target_multiplier() >= 1);
        assert!(boss.definition().min_ante >= 1);
    }
}

#[test]
fn every_booster_has_options_and_choices() {
    for booster in BoosterKind::ALL {
        let definition = booster.definition();
        assert!(definition.cost > 0);
        assert!(definition.options > 0);
        assert!(definition.choose > 0);
        assert!(definition.choose <= definition.options);
    }
}
