//! Tensor dimensions, vocabulary IDs, and factored action schema for `balatro_env`.

use balatro_core::cards::{Rank, Suit};
use balatro_core::content::{
    BoosterKind, BossId, ConsumableKind, DeckKind, Edition, Enhancement, JokerKind, Seal,
    SpectralKind, TagKind, TarotKind, VoucherKind,
};
use balatro_core::poker::PokerHand;
use balatro_core::run::{BlindKind, Phase};

pub const MAX_HAND: usize = 16;
pub const MAX_JOKERS_OBS: usize = 16;
pub const MAX_CONSUMABLES_OBS: usize = 8;
pub const MAX_SHOP_ITEMS: usize = 16;
pub const MAX_PACK_OPTIONS: usize = 5;
pub const MAX_CARD_PICKS: usize = 5;

pub const CARD_STOP: i32 = MAX_HAND as i32; // 16
pub const CARD_ACTION_VOCAB: usize = MAX_HAND + 1; // 17

pub const NUM_OPS: usize = 16;

pub const OP_SELECT_BLIND: i32 = 0;
pub const OP_SKIP_BLIND: i32 = 1;
pub const OP_REROLL_BOSS: i32 = 2;
pub const OP_PLAY: i32 = 3;
pub const OP_DISCARD: i32 = 4;
pub const OP_BUY_SHOP: i32 = 5;
pub const OP_BUY_AND_USE_SHOP: i32 = 6;
pub const OP_SELL_JOKER: i32 = 7;
pub const OP_SELL_CONSUMABLE: i32 = 8;
pub const OP_MOVE_JOKER: i32 = 9;
pub const OP_USE_CONSUMABLE: i32 = 10;
pub const OP_REROLL_SHOP: i32 = 11;
pub const OP_CASH_OUT: i32 = 12;
pub const OP_PICK_PACK: i32 = 13;
pub const OP_SKIP_PACK: i32 = 14;
pub const OP_CONFIRM_PACK_TARGET: i32 = 15;

pub const GLOBAL_SCALARS_DIM: usize = 96;
pub const EXTRA_GLOBAL_SCALARS_DIM: usize = 40;
pub const DECK_SUMMARY_DIM: usize = 25;
pub const GLOBAL_IDS_DIM: usize = 4;
pub const EXTRA_GLOBAL_IDS_DIM: usize = 4;
pub const VOUCHERS_DIM: usize = 32;
pub const TAGS_DIM: usize = 24;

pub const HAND_IDS_DIM: usize = 5;
pub const HAND_SCALARS_DIM: usize = 6;
pub const HAND_EXTRA_SCALARS_DIM: usize = 4;

pub const JOKER_IDS_DIM: usize = 2;
pub const JOKER_TARGET_IDS_DIM: usize = 3;
pub const JOKER_SCALARS_DIM: usize = 10;

pub const CONS_IDS_DIM: usize = 2;
pub const CONS_SCALARS_DIM: usize = 5;

pub const SHOP_IDS_DIM: usize = 6;
pub const SHOP_SCALARS_DIM: usize = 7;

pub const PACK_IDS_DIM: usize = 6;
pub const PACK_SCALARS_DIM: usize = 4;

// Vocab sizes (0 = PAD/NONE, final index = HIDDEN where applicable)
pub const DECK_VOCAB: usize = 16; // 1 + 15
pub const BOSS_VOCAB: usize = 29; // 1 + 28
pub const TAG_VOCAB: usize = 25; // 1 + 24
pub const JOKER_VOCAB: usize = 152; // 0=pad, 1..=150, 151=hidden
pub const JOKER_HIDDEN_ID: i32 = 151;
pub const CONS_VOCAB: usize = 53; // 0=pad, 1..=22 tarot, 23..=34 planet, 35..=52 spectral
pub const VOUCHER_VOCAB: usize = 33; // 1 + 32
pub const BOOSTER_VOCAB: usize = 16; // 1 + 15
pub const RANK_VOCAB: usize = 15; // 0=pad, 1..=13 (2..A), 14=hidden
pub const RANK_HIDDEN_ID: i32 = 14;
pub const SUIT_VOCAB: usize = 6; // 0=pad, 1..=4, 5=hidden
pub const HAND_TYPE_VOCAB: usize = 14; // 0=none/unknown, 1..=13 poker hands
pub const SUIT_HIDDEN_ID: i32 = 5;
pub const ENH_VOCAB: usize = 10; // 0=none/pad, 1..=8, 9=hidden
pub const ENH_HIDDEN_ID: i32 = 9;
pub const EDITION_VOCAB: usize = 6; // 0=none/pad, 1..=4, 5=hidden
pub const EDITION_HIDDEN_ID: i32 = 5;
pub const SEAL_VOCAB: usize = 6; // 0=none/pad, 1..=4, 5=hidden
pub const SEAL_HIDDEN_ID: i32 = 5;
pub const SHOP_CAT_VOCAB: usize = 6; // 0=pad, 1=Joker, 2=Consumable, 3=Pack, 4=Voucher, 5=Card
pub const SHOP_CONTENT_VOCAB: usize = 152;

pub const SHOP_CAT_JOKER: i32 = 1;
pub const SHOP_CAT_CONSUMABLE: i32 = 2;
pub const SHOP_CAT_PACK: i32 = 3;
pub const SHOP_CAT_VOUCHER: i32 = 4;
pub const SHOP_CAT_CARD: i32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FactoredAction {
    pub op_type: i32,
    pub slot_primary: i32,
    pub slot_secondary: i32,
    pub cards: [i32; MAX_CARD_PICKS],
}

pub fn phase_index(phase: Phase) -> usize {
    match phase {
        Phase::BlindSelect => 0,
        Phase::Playing => 1,
        Phase::RoundEnd => 2,
        Phase::Shop => 3,
        Phase::PackOpen => 4,
        Phase::PackTarget => 5,
        Phase::CashOut => 6,
        Phase::GameOver => 7,
        Phase::Win => 8,
    }
}

pub fn blind_index(blind: BlindKind) -> usize {
    match blind {
        BlindKind::Small => 0,
        BlindKind::Big => 1,
        BlindKind::Boss => 2,
    }
}

pub fn deck_id(deck: DeckKind) -> i32 {
    (deck as i32) + 1
}

pub fn boss_id(boss: BossId) -> i32 {
    (boss as i32) + 1
}

pub fn tag_id(tag: TagKind) -> i32 {
    (tag as i32) + 1
}

pub fn tag_index(tag: TagKind) -> usize {
    tag as usize
}

pub fn voucher_id(voucher: VoucherKind) -> i32 {
    (voucher as i32) + 1
}

pub fn voucher_index(voucher: VoucherKind) -> usize {
    voucher as usize
}

pub fn booster_id(booster: BoosterKind) -> i32 {
    (booster as i32) + 1
}

pub fn joker_id(kind: JokerKind) -> i32 {
    (kind as i32) + 1
}

pub fn consumable_id(kind: ConsumableKind) -> i32 {
    match kind {
        ConsumableKind::Tarot(t) => (t as i32) + 1,
        ConsumableKind::Planet(hand) => {
            let idx = hand.canonical().index();
            let dense = if idx >= 10 { idx - 1 } else { idx };
            23 + dense as i32
        }
        ConsumableKind::Spectral(s) => 35 + (s as i32),
    }
}

pub fn rank_id(rank: Rank) -> i32 {
    (rank.value() - 1) as i32
}

pub fn suit_id(suit: Suit) -> i32 {
    (suit.index() + 1) as i32
}

pub fn enhancement_id(enh: Enhancement) -> i32 {
    match enh {
        Enhancement::None => 0,
        Enhancement::Bonus => 1,
        Enhancement::Mult => 2,
        Enhancement::Wild => 3,
        Enhancement::Glass => 4,
        Enhancement::Steel => 5,
        Enhancement::Stone => 6,
        Enhancement::Gold => 7,
        Enhancement::Lucky => 8,
    }
}

pub fn edition_id(ed: Edition) -> i32 {
    match ed {
        Edition::None => 0,
        Edition::Foil => 1,
        Edition::Holographic => 2,
        Edition::Polychrome => 3,
        Edition::Negative => 4,
    }
}

pub fn seal_id(seal: Seal) -> i32 {
    match seal {
        Seal::None => 0,
        Seal::Gold => 1,
        Seal::Red => 2,
        Seal::Blue => 3,
        Seal::Purple => 4,
    }
}

pub fn check_enum_ranges() {
    debug_assert_eq!(DeckKind::ALL.len(), 15);
    debug_assert_eq!(BossId::ALL.len(), 28);
    debug_assert_eq!(TagKind::ALL.len(), 24);
    debug_assert_eq!(JokerKind::ALL.len(), 150);
    debug_assert_eq!(TarotKind::ALL.len(), 22);
    debug_assert_eq!(SpectralKind::ALL.len(), 18);
    debug_assert_eq!(VoucherKind::ALL.len(), 32);
    debug_assert_eq!(BoosterKind::ALL.len(), 15);
    debug_assert_eq!(PokerHand::ALL.len(), 13);
}
