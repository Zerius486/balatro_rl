//! Balatro 标准局状态机：盲注、经济、商店、补充包、Tag、Voucher 与 Boss 流程。

use crate::cards::{Card, Deck, Rank, Suit};
use crate::challenge::{ChallengeCardSpec, ChallengeDefinition};
use crate::content::{
    BoosterKind, BossId, Consumable, ConsumableKind, DeckKind, Edition, Enhancement, Joker,
    JokerContext, JokerEvent, JokerHook, JokerKind, Rarity, Seal, SpectralKind, Sticker, TagKind,
    TarotKind, VoucherKind, apply_held_card_jokers, apply_independent_jokers,
    apply_on_scored_card_jokers, card_is_face as content_card_is_face, card_is_rank, card_is_suit,
    card_nominal_value, joker_eternal_compat, joker_perishable_compat, joker_round_dollar_bonus,
    resolve_copy_target, trigger_jokers,
};
use crate::poker::{HandLevels, PokerHand, PokerRules, evaluate_with_rules};
use crate::rng::RunRng;
use crate::scoring::{ScoreResult, score_hand_with_rules};
use crate::stake::{Stake, StakeRules};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

pub const RUN_SCHEMA_VERSION: u16 = 16;
pub const MAX_JOKERS: usize = 5;
pub const MAX_CONSUMABLES: usize = 2;
pub const WIN_ANTE: u32 = 8;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RunError {
    #[error("action is not valid in phase {0}")]
    InvalidPhase(String),
    #[error("no hands remaining")]
    NoHands,
    #[error("no discards remaining")]
    NoDiscards,
    #[error("not enough money")]
    NotEnoughMoney,
    #[error("inventory is full")]
    InventoryFull,
    #[error("invalid index {0}")]
    InvalidIndex(usize),
    #[error("selection must contain at least one card")]
    EmptySelection,
    #[error("cannot select more than 5 cards")]
    TooManyCards,
    #[error("selection contains a duplicate index")]
    DuplicateIndex,
    #[error("selected index {0} is outside the hand")]
    IndexOutOfRange(usize),
    #[error("invalid saved run: {0}")]
    InvalidSavedState(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// 等待选择或跳过当前盲注。
    BlindSelect,
    /// 可以出牌或弃牌。
    Playing,
    /// 本回合结束，等待进入商店结算。
    RoundEnd,
    /// 商店购买、出售、reroll 和消耗品使用阶段。
    Shop,
    /// 补充包已打开，等待选择卡牌。
    PackOpen,
    /// 补充包消耗品需要选择目标，等待确认或取消。
    PackTarget,
    /// 现金结算阶段。
    CashOut,
    /// 本局失败。
    GameOver,
    /// 标准模式已通过 Ante 8。
    Win,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::BlindSelect => "blind_select",
            Phase::Playing => "playing",
            Phase::RoundEnd => "round_end",
            Phase::Shop => "shop",
            Phase::PackOpen => "pack_open",
            Phase::PackTarget => "pack_target",
            Phase::CashOut => "cash_out",
            Phase::GameOver => "game_over",
            Phase::Win => "win",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlindKind {
    Small,
    Big,
    Boss,
}

impl BlindKind {
    pub fn name(self) -> &'static str {
        match self {
            BlindKind::Small => "small",
            BlindKind::Big => "big",
            BlindKind::Boss => "boss",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShopItemKind {
    Joker(Joker),
    Consumable(Consumable),
    Pack(BoosterKind),
    Voucher(VoucherKind),
    Card(Card),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShopItem {
    pub kind: ShopItemKind,
    pub cost: i32,
    #[serde(default)]
    pub couponed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShopState {
    pub items: Vec<ShopItem>,
    pub reroll_cost: i32,
    #[serde(default)]
    pub free_rerolls: u32,
}

impl ShopState {
    pub fn effective_reroll_cost(&self) -> i32 {
        if self.free_rerolls > 0 {
            0
        } else {
            self.reroll_cost
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PackOption {
    Consumable(Consumable),
    Joker(Joker),
    Card(Card),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackState {
    pub kind: BoosterKind,
    pub options: Vec<PackOption>,
    pub picks_left: u8,
    pub picked: Vec<usize>,
}

fn shop_item_used_key(item: &ShopItem) -> Option<&'static str> {
    match &item.kind {
        ShopItemKind::Joker(joker) => Some(joker.kind.id()),
        ShopItemKind::Consumable(consumable) => Some(consumable.kind.id()),
        ShopItemKind::Voucher(voucher) => Some(voucher.id()),
        ShopItemKind::Pack(pack) => Some(pack.id()),
        ShopItemKind::Card(card) => Some(card.enhancement.id()),
    }
}

fn pack_option_used_key(option: &PackOption) -> Option<&'static str> {
    match option {
        PackOption::Joker(joker) => Some(joker.kind.id()),
        PackOption::Consumable(consumable) => Some(consumable.kind.id()),
        PackOption::Card(card) => Some(card.enhancement.id()),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunStats {
    pub hands_played: u32,
    pub discards_used: u32,
    pub total_score: f64,
    pub blinds_won: u32,
    pub highest_ante: u32,
    pub cards_added: u32,
    pub jokers_sold: u32,
    pub cards_sold: u32,
    pub cards_destroyed: u32,
    pub glass_broken: u32,
    pub tarots_used: u32,
    pub planets_used: u32,
    pub spectrals_used: u32,
    pub vouchers_redeemed: u32,
    pub skips: u32,
    pub rerolls: u32,
    pub rounds_played: u32,
    pub unused_discards: u32,
}

/// 一局 Balatro 的完整可序列化状态。
///
/// 字段按“牌桌与回合、经济与商店、内容效果状态、统计与临时标记”分组。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunState {
    /// 存档结构版本，字段发生不兼容变化时递增。
    pub schema_version: u16,
    pub seed: u64,
    pub endless: bool,
    pub challenge: Option<ChallengeDefinition>,
    pub stake: Stake,
    pub deck_kind: DeckKind,
    pub rng: RunRng,
    // 牌桌：牌堆、弃牌堆和当前手牌共同守恒全部扑克牌。
    pub deck: Deck,
    pub starting_deck_size: usize,
    pub next_card_id: u32,
    pub discard_pile: Vec<Card>,
    pub hand: Vec<Card>,
    pub hand_size: usize,
    pub round_hand_size: usize,
    pub hand_levels: HandLevels,
    // 回合状态：phase 决定当前合法动作，ante/blind 决定目标和 Boss。
    pub phase: Phase,
    pub ante: u32,
    #[serde(default)]
    pub blind_ante: u32,
    pub blind: BlindKind,
    pub blind_on_deck: BlindKind,
    pub boss: BossId,
    // 经济与商店参数。
    pub money: i32,
    pub base_hands: u32,
    pub base_discards: u32,
    pub hands_left: u32,
    pub discards_left: u32,
    pub round_score: f64,
    pub target_score: f64,
    // 已拥有内容；used_jokers 还包含商店/补充包中生成但未购买的卡牌中心。
    pub jokers: Vec<Joker>,
    pub consumables: Vec<Consumable>,
    pub vouchers: Vec<VoucherKind>,
    pub joker_slots: usize,
    pub consumable_slots: usize,
    pub shop_slots: usize,
    pub shop_discount_bp: i32,
    pub observatory: bool,
    pub magic_trick: bool,
    pub illusion: bool,
    pub interest_cap: i32,
    pub base_reroll_cost: i32,
    pub joker_rate: f32,
    pub tarot_rate: f32,
    pub planet_rate: f32,
    pub spectral_rate: f32,
    pub edition_rate: f32,
    pub playing_card_rate: f32,
    pub no_interest: bool,
    pub money_per_hand: i32,
    pub money_per_discard: i32,
    pub ante_scaling_bp: i32,
    pub no_face_cards: bool,
    pub double_tag_on_boss: bool,
    pub boss_rerolls: u32,
    #[serde(default)]
    pub bosses_used: BTreeMap<BossId, u32>,
    #[serde(default)]
    pub used_jokers: Vec<String>,
    pub seen_hands: Vec<PokerHand>,
    pub current_hand_type: Option<PokerHand>,
    pub first_played_card: Option<Card>,
    pub debuffed_card_ids: Vec<u8>,
    #[serde(default)]
    pub challenge_debuffed_card_ids: Vec<u8>,
    pub inflation: i32,
    pub ecto_minus: i32,
    pub last_tarot_planet: Option<ConsumableKind>,
    pub pending_tags: Vec<TagKind>,
    #[serde(default)]
    pub small_tag: Option<TagKind>,
    #[serde(default)]
    pub big_tag: Option<TagKind>,
    #[serde(default)]
    pub voucher: Option<VoucherKind>,
    #[serde(default)]
    pub visible_hands: Vec<PokerHand>,
    pub coupon_next_shop: bool,
    pub double_tag_next: bool,
    pub d6_next_shop: bool,
    pub juggle_next_round: bool,
    pub pending_investment: u32,
    pub forced_card_id: Option<u8>,
    #[serde(default)]
    pub hidden_card_ids: Vec<u8>,
    pub boss_disabled_by_joker: bool,
    pub round_discards_used: u32,
    // 商店、补充包和 pending-target 状态。
    pub shop: Option<ShopState>,
    pub pack: Option<PackState>,
    #[serde(default)]
    pub pending_pack_consumable: Option<(usize, Consumable)>,
    #[serde(default)]
    pub pack_return_phase: Option<Phase>,
    #[serde(default)]
    pub queued_packs: Vec<BoosterKind>,
    #[serde(default)]
    pub sort_by_suit: bool,
    #[serde(default)]
    pub first_shop_buffoon: bool,
    #[serde(default)]
    pub gros_michel_extinct: bool,
    #[serde(default)]
    pub saved_by_mr_bones: bool,
    #[serde(default)]
    pub pending_cashout: Option<i32>,
    #[serde(default)]
    pub last_blind_was_showdown: bool,
    #[serde(default)]
    pub ox_target_hand: Option<PokerHand>,
    #[serde(default)]
    pub joker_sold_this_blind: bool,
    #[serde(default)]
    pub crimson_heart_joker_index: Option<usize>,
    #[serde(default)]
    pub jokers_flipped: bool,
    #[serde(default)]
    pub fish_prepped: bool,
    #[serde(default)]
    pub boss_hands_sub: u32,
    #[serde(default)]
    pub boss_discards_sub: u32,
    #[serde(default)]
    pub forced_card_serial: Option<u32>,
    #[serde(default)]
    pub hidden_card_serials: Vec<u32>,
    #[serde(default)]
    pub challenge_hidden_serials: Vec<u32>,
    #[serde(default)]
    pub challenge_debuffed_serials: Vec<u32>,
    #[serde(default)]
    pub double_tags: u32,
    #[serde(default)]
    pub juggle_stacks: u32,
    #[serde(default)]
    pub round_juggle_bonus: usize,
    #[serde(default)]
    pub coupon_stacks: u32,
    #[serde(default)]
    pub d6_stacks: u32,
    pub tags: Vec<TagKind>,
    pub played_hands: Vec<PlayedHand>,
    pub planet_hands_used: Vec<PokerHand>,
    #[serde(default)]
    pub hand_play_counts: [u32; 13],
    // 全局统计用于对局记录、存档和部分 Joker 效果。
    pub stats: RunStats,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayedHand {
    pub cards: Vec<Card>,
    pub score: ScoreResult,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunAction {
    SelectBlind,
    SkipBlind,
    Play(Vec<usize>),
    Discard(Vec<usize>),
    Continue,
    Buy(usize),
    BuyAndUse { index: usize, targets: Vec<usize> },
    SellJoker(usize),
    SellConsumable(usize),
    MoveJoker { from: usize, to: usize },
    MoveHandCard { from: usize, to: usize },
    SortHand { by_suit: bool },
    Reroll,
    UseConsumable { index: usize, targets: Vec<usize> },
    OpenPack(usize),
    SkipPack,
    CashOut,
    RerollBoss,
    EnterEndless,
}

impl RunState {
    /// 创建标准模式运行状态，默认 native RNG。
    pub fn new(seed: u64) -> Self {
        Self::new_with_stake(seed, Stake::White)
    }

    pub fn new_with_stake(seed: u64, stake: Stake) -> Self {
        Self::new_with_deck(seed, stake, DeckKind::Red)
    }

    pub fn new_with_deck(seed: u64, stake: Stake, deck_kind: DeckKind) -> Self {
        Self::new_with_mode_rng(
            seed,
            stake,
            deck_kind,
            RunRng::new_native(seed),
            false,
            None,
        )
    }

    /// 创建使用官方 Balatro RNG 的模式，seed 为字符串。
    pub fn new_with_deck_balatro(seed: &str, stake: Stake, deck_kind: DeckKind) -> Self {
        Self::new_with_mode_rng(0, stake, deck_kind, RunRng::new_balatro(seed), false, None)
    }

    /// 创建 Endless 模式运行状态。
    pub fn new_endless(seed: u64, stake: Stake, deck_kind: DeckKind) -> Self {
        Self::new_with_mode_rng(seed, stake, deck_kind, RunRng::new_native(seed), true, None)
    }

    pub fn new_endless_balatro(seed: &str, stake: Stake, deck_kind: DeckKind) -> Self {
        Self::new_with_mode_rng(0, stake, deck_kind, RunRng::new_balatro(seed), true, None)
    }

    /// 创建指定官方挑战的运行状态。
    pub fn new_challenge(seed: u64, challenge_id: &str) -> Self {
        Self::new_challenge_rng(seed, challenge_id, RunRng::new_native(seed))
    }

    pub fn new_challenge_balatro(seed: &str, challenge_id: &str) -> Self {
        Self::new_challenge_rng(0, challenge_id, RunRng::new_balatro(seed))
    }

    fn new_challenge_rng(seed: u64, challenge_id: &str, rng: RunRng) -> Self {
        let challenge = ChallengeDefinition::find(challenge_id)
            .unwrap_or_else(|| panic!("unknown challenge '{challenge_id}'"));
        Self::new_with_mode_rng(
            seed,
            Stake::White,
            DeckKind::Red,
            rng,
            false,
            Some(challenge),
        )
    }

    fn new_with_mode_rng(
        seed: u64,
        stake: Stake,
        deck_kind: DeckKind,
        mut rng: RunRng,
        endless: bool,
        challenge: Option<ChallengeDefinition>,
    ) -> Self {
        let mut deck = Deck::standard();
        let mut hand_size = 8_usize;
        let mut money = 4_i32;
        let mut base_hands = 4_u32;
        let mut base_discards = if matches!(
            stake,
            Stake::Blue | Stake::Purple | Stake::Orange | Stake::Gold
        ) {
            2
        } else {
            3
        };
        let mut joker_slots = MAX_JOKERS;
        let mut consumable_slots = MAX_CONSUMABLES;
        let mut base_reroll_cost = 5;
        let mut joker_rate = 20.0_f32;
        let mut vouchers = Vec::new();
        let mut consumables = Vec::new();
        let tags = Vec::new();
        let mut no_interest = false;
        let mut money_per_hand = 0;
        let mut money_per_discard = 0;
        let mut ante_scaling_bp = 10_000_i32;
        let mut no_face_cards = false;
        let mut double_tag_on_boss = false;
        let mut spectral_rate = 0.0_f32;

        if let Some(challenge) = challenge.as_ref() {
            if challenge.deck.cards.is_empty() {
                deck.cards.retain(|card| {
                    let rank = Self::rank_code(card.rank);
                    let suit = Self::suit_code(card.suit);
                    (challenge.deck.yes_ranks.is_empty()
                        || challenge.deck.yes_ranks.iter().any(|value| value == &rank))
                        && !challenge.deck.no_ranks.iter().any(|value| value == &rank)
                        && (challenge.deck.yes_suits.is_empty()
                            || challenge.deck.yes_suits.iter().any(|value| value == &suit))
                        && !challenge.deck.no_suits.iter().any(|value| value == &suit)
                });
                if let Some(enhancement) = challenge.deck.enhancement.as_deref() {
                    let enhancement = Self::enhancement_from_id(enhancement);
                    for card in &mut deck.cards {
                        card.enhancement = enhancement;
                    }
                }
                if let Some(edition) = challenge.deck.edition.as_deref() {
                    let edition = Self::edition_from_code(edition);
                    for card in &mut deck.cards {
                        card.edition = edition;
                    }
                }
                if challenge.deck.gold_seal {
                    for card in &mut deck.cards {
                        card.seal = Seal::Gold;
                    }
                }
            } else {
                deck.cards = challenge
                    .deck
                    .cards
                    .iter()
                    .map(Self::card_from_challenge_spec)
                    .collect();
            }
            if let Some(value) = challenge.modifier("dollars") {
                money = value;
            }
            if let Some(value) = challenge.modifier("hands") {
                base_hands = value as u32;
            }
            if let Some(value) = challenge.modifier("discards") {
                base_discards = value as u32;
            }
            if let Some(value) = challenge.modifier("reroll_cost") {
                base_reroll_cost = value;
            }
            if let Some(value) = challenge.modifier("joker_slots") {
                joker_slots = value as usize;
            }
            if let Some(value) = challenge.modifier("consumable_slots") {
                consumable_slots = value as usize;
            }
            if let Some(value) = challenge.modifier("hand_size") {
                hand_size = value as usize;
            }
            if challenge.has_custom("no_interest") {
                no_interest = true;
            }
            if challenge.has_custom("no_shop_jokers") {
                joker_rate = 0.0;
            }
        } else {
            match deck_kind {
                DeckKind::Red => base_discards += 1,
                DeckKind::Blue => base_hands += 1,
                DeckKind::Yellow => money += 10,
                DeckKind::Green => {
                    no_interest = true;
                    money_per_hand = 2;
                    money_per_discard = 1;
                }
                DeckKind::Black => {
                    joker_slots += 1;
                    base_hands = base_hands.saturating_sub(1);
                }
                DeckKind::Magic => {
                    vouchers.push(VoucherKind::CrystalBall);
                    consumables.push(Consumable::new(ConsumableKind::Tarot(TarotKind::Fool)));
                    consumables.push(Consumable::new(ConsumableKind::Tarot(TarotKind::Fool)));
                }
                DeckKind::Nebula => {
                    vouchers.push(VoucherKind::Telescope);
                    consumable_slots = consumable_slots.saturating_sub(1);
                }
                DeckKind::Ghost => {
                    spectral_rate = 2.0;
                    consumables.push(Consumable::new(ConsumableKind::Spectral(SpectralKind::Hex)));
                }
                DeckKind::Abandoned => no_face_cards = true,
                DeckKind::Checkered => {
                    for card in &mut deck.cards {
                        if card.suit == Suit::Clubs {
                            card.suit = Suit::Spades;
                        } else if card.suit == Suit::Diamonds {
                            card.suit = Suit::Hearts;
                        }
                    }
                }
                DeckKind::Zodiac => vouchers.extend([
                    VoucherKind::TarotMerchant,
                    VoucherKind::PlanetMerchant,
                    VoucherKind::OverstockNorm,
                ]),
                DeckKind::Painted => {
                    hand_size += 2;
                    joker_slots = joker_slots.saturating_sub(1);
                }
                DeckKind::Anaglyph => double_tag_on_boss = true,
                DeckKind::Plasma => ante_scaling_bp = 20_000,
                DeckKind::Erratic => {
                    let fronts = Deck::standard().cards;
                    let mut selected = Vec::with_capacity(fronts.len());
                    for _ in 0..fronts.len() {
                        selected.push(fronts[rng.below("erratic", fronts.len() as u64) as usize]);
                    }
                    let rank_order = |rank: Rank| {
                        [
                            Rank::Two,
                            Rank::Three,
                            Rank::Four,
                            Rank::Five,
                            Rank::Six,
                            Rank::Seven,
                            Rank::Eight,
                            Rank::Nine,
                            Rank::Ace,
                            Rank::Jack,
                            Rank::King,
                            Rank::Queen,
                            Rank::Ten,
                        ]
                        .iter()
                        .position(|candidate| *candidate == rank)
                        .unwrap()
                    };
                    selected.sort_by_key(|card| (card.suit.index(), rank_order(card.rank)));
                    deck.cards = selected;
                }
            }
        }

        if no_face_cards {
            deck.cards
                .retain(|card| !matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King));
        }

        for (index, card) in deck.cards.iter_mut().enumerate() {
            card.serial_id = index as u32 + 1;
        }
        let next_card_id = deck.len() as u32 + 1;
        rng.shuffle("shuffle", &mut deck.cards);
        let starting_deck_size = deck.len();
        let hand = Vec::new();
        let mut bosses_used = BTreeMap::new();
        let boss = Self::random_boss(&mut rng, 1, challenge.as_ref(), &mut bosses_used);
        let mut state = Self {
            schema_version: RUN_SCHEMA_VERSION,
            seed,
            endless,
            challenge,
            stake,
            deck_kind,
            rng,
            deck,
            starting_deck_size,
            next_card_id,
            discard_pile: Vec::new(),
            hand,
            hand_size,
            round_hand_size: hand_size,
            hand_levels: HandLevels::new(),
            phase: Phase::BlindSelect,
            ante: 1,
            blind_ante: 1,
            blind: BlindKind::Small,
            blind_on_deck: BlindKind::Small,
            boss,
            money,
            base_hands,
            base_discards,
            hands_left: base_hands,
            discards_left: base_discards,
            round_score: 0.0,
            target_score: 0.0,
            jokers: Vec::new(),
            consumables,
            vouchers,
            joker_slots,
            consumable_slots,
            shop_slots: 2,
            shop_discount_bp: 10_000,
            observatory: false,
            magic_trick: false,
            illusion: false,
            interest_cap: 25,
            base_reroll_cost,
            joker_rate,
            tarot_rate: 4.0,
            planet_rate: 4.0,
            spectral_rate,
            edition_rate: 1.0,
            playing_card_rate: 0.0,
            no_interest,
            money_per_hand,
            money_per_discard,
            ante_scaling_bp,
            no_face_cards,
            double_tag_on_boss,
            boss_rerolls: 0,
            bosses_used,
            used_jokers: vec!["c_base".to_string()],
            seen_hands: Vec::new(),
            current_hand_type: None,
            first_played_card: None,
            debuffed_card_ids: Vec::new(),
            challenge_debuffed_card_ids: Vec::new(),
            inflation: 0,
            ecto_minus: 1,
            last_tarot_planet: None,
            pending_tags: Vec::new(),
            small_tag: None,
            big_tag: None,
            voucher: None,
            visible_hands: vec![
                PokerHand::StraightFlush,
                PokerHand::FourOfAKind,
                PokerHand::FullHouse,
                PokerHand::Flush,
                PokerHand::Straight,
                PokerHand::ThreeOfAKind,
                PokerHand::TwoPair,
                PokerHand::Pair,
                PokerHand::HighCard,
            ],
            coupon_next_shop: false,
            double_tag_next: false,
            d6_next_shop: false,
            juggle_next_round: false,
            pending_investment: 0,
            forced_card_id: None,
            hidden_card_ids: Vec::new(),
            boss_disabled_by_joker: false,
            round_discards_used: 0,
            shop: None,
            pack: None,
            pending_pack_consumable: None,
            pack_return_phase: None,
            queued_packs: Vec::new(),
            sort_by_suit: false,
            first_shop_buffoon: false,
            gros_michel_extinct: false,
            saved_by_mr_bones: false,
            pending_cashout: None,
            last_blind_was_showdown: false,
            ox_target_hand: None,
            joker_sold_this_blind: false,
            crimson_heart_joker_index: None,
            jokers_flipped: false,
            fish_prepped: false,
            boss_hands_sub: 0,
            boss_discards_sub: 0,
            forced_card_serial: None,
            hidden_card_serials: Vec::new(),
            challenge_hidden_serials: Vec::new(),
            challenge_debuffed_serials: Vec::new(),
            double_tags: 0,
            juggle_stacks: 0,
            round_juggle_bonus: 0,
            coupon_stacks: 0,
            d6_stacks: 0,
            tags,
            played_hands: Vec::new(),
            planet_hands_used: Vec::new(),
            hand_play_counts: [0; 13],
            stats: RunStats {
                highest_ante: 1,
                ..RunStats::default()
            },
        };
        state.apply_starting_vouchers();
        state.apply_challenge_start();
        state.sync_used_jokers_with_inventory();
        state.voucher = state.random_voucher();
        state.small_tag = Some(state.random_tag());
        state.big_tag = Some(state.random_tag());
        state
    }

    fn rank_code(rank: Rank) -> String {
        match rank {
            Rank::Ten => "T".to_string(),
            Rank::Jack => "J".to_string(),
            Rank::Queen => "Q".to_string(),
            Rank::King => "K".to_string(),
            Rank::Ace => "A".to_string(),
            _ => rank.value().to_string(),
        }
    }

    fn suit_code(suit: Suit) -> String {
        match suit {
            Suit::Clubs => "C".to_string(),
            Suit::Diamonds => "D".to_string(),
            Suit::Hearts => "H".to_string(),
            Suit::Spades => "S".to_string(),
        }
    }

    fn rank_from_code(code: &str) -> Rank {
        match code {
            "T" => Rank::Ten,
            "J" => Rank::Jack,
            "Q" => Rank::Queen,
            "K" => Rank::King,
            "A" => Rank::Ace,
            _ => Rank::from_value(code.parse().unwrap_or(2)).unwrap_or(Rank::Two),
        }
    }

    fn suit_from_code(code: &str) -> Suit {
        match code {
            "C" => Suit::Clubs,
            "D" => Suit::Diamonds,
            "H" => Suit::Hearts,
            "S" => Suit::Spades,
            _ => Suit::Spades,
        }
    }

    fn enhancement_from_id(id: &str) -> Enhancement {
        match id {
            "m_bonus" => Enhancement::Bonus,
            "m_mult" => Enhancement::Mult,
            "m_wild" => Enhancement::Wild,
            "m_glass" => Enhancement::Glass,
            "m_steel" => Enhancement::Steel,
            "m_stone" => Enhancement::Stone,
            "m_gold" => Enhancement::Gold,
            "m_lucky" => Enhancement::Lucky,
            _ => Enhancement::None,
        }
    }

    fn edition_from_code(code: &str) -> Edition {
        match code {
            "foil" => Edition::Foil,
            "holo" => Edition::Holographic,
            "polychrome" => Edition::Polychrome,
            "negative" => Edition::Negative,
            _ => Edition::None,
        }
    }

    fn seal_from_code(code: &str) -> Seal {
        match code {
            "Gold" => Seal::Gold,
            "Red" => Seal::Red,
            "Blue" => Seal::Blue,
            "Purple" => Seal::Purple,
            _ => Seal::None,
        }
    }

    fn card_from_challenge_spec(spec: &ChallengeCardSpec) -> Card {
        let mut card = Card::new(Self::rank_from_code(&spec.r), Self::suit_from_code(&spec.s));
        if let Some(enhancement) = spec.e.as_deref() {
            card.enhancement = Self::enhancement_from_id(enhancement);
        }
        if let Some(edition) = spec.d.as_deref() {
            card.edition = Self::edition_from_code(edition);
        }
        if let Some(seal) = spec.g.as_deref() {
            card.seal = Self::seal_from_code(seal);
        }
        card
    }

    fn apply_challenge_start(&mut self) {
        let Some(challenge) = self.challenge.clone() else {
            return;
        };
        for spec in &challenge.jokers {
            let Some(kind) = JokerKind::from_id(&spec.id) else {
                continue;
            };
            let mut joker = Joker::new(kind);
            if let Some(edition) = spec.edition.as_deref() {
                joker.edition = Self::edition_from_code(edition);
            }
            if spec.eternal || challenge.has_custom("all_eternal") {
                joker.stickers.push(Sticker::Eternal);
            }
            joker.pinned = spec.pinned;
            self.add_joker(joker);
        }
        for spec in &challenge.consumables {
            let kind = TarotKind::from_id(&spec.id)
                .map(ConsumableKind::Tarot)
                .or_else(|| SpectralKind::from_id(&spec.id).map(ConsumableKind::Spectral));
            if let Some(kind) = kind {
                self.consumables.push(Consumable::new(kind));
            }
        }
        for spec in &challenge.vouchers {
            if let Some(voucher) = VoucherKind::from_id(&spec.id) {
                self.apply_voucher(voucher);
            }
        }
    }

    pub fn stake_rules(&self) -> StakeRules {
        self.stake.rules()
    }

    pub fn apply_starting_vouchers(&mut self) {
        let vouchers = self.vouchers.clone();
        for voucher in vouchers {
            self.apply_voucher_effect(voucher);
        }
    }

    pub fn apply_voucher(&mut self, voucher: VoucherKind) {
        if self.vouchers.contains(&voucher) {
            return;
        }
        self.vouchers.push(voucher);
        self.stats.vouchers_redeemed += 1;
        self.apply_voucher_effect(voucher);
    }

    fn apply_voucher_effect(&mut self, voucher: VoucherKind) {
        match voucher {
            VoucherKind::OverstockNorm | VoucherKind::OverstockPlus => {
                self.shop_slots += 1;
                if self.shop.is_some() {
                    let candidate = self.random_shop_main_kind();
                    let cost = self.compute_shop_item_cost(&candidate, false);
                    let new_item = ShopItem {
                        kind: candidate,
                        cost,
                        couponed: false,
                    };
                    if let Some(shop) = self.shop.as_mut() {
                        let insert_pos = shop
                            .items
                            .iter()
                            .position(|item| {
                                matches!(
                                    item.kind,
                                    ShopItemKind::Pack(_) | ShopItemKind::Voucher(_)
                                )
                            })
                            .unwrap_or(shop.items.len());
                        shop.items.insert(insert_pos, new_item);
                    }
                }
            }
            VoucherKind::ClearanceSale => {
                self.shop_discount_bp = 7_500;
                self.reprice_shop();
            }
            VoucherKind::Liquidation => {
                self.shop_discount_bp = 5_000;
                self.reprice_shop();
            }
            VoucherKind::Hone => self.edition_rate = 2.0,
            VoucherKind::GlowUp => self.edition_rate = 4.0,
            VoucherKind::RerollSurplus | VoucherKind::RerollGlut => {
                self.base_reroll_cost = self.base_reroll_cost.saturating_sub(2);
                if let Some(shop) = self.shop.as_mut() {
                    shop.reroll_cost = shop.reroll_cost.saturating_sub(2);
                }
            }
            VoucherKind::CrystalBall => self.consumable_slots += 1,
            VoucherKind::OmenGlobe | VoucherKind::Telescope => {}
            VoucherKind::Grabber | VoucherKind::NachoTong => {
                self.base_hands += 1;
                self.hands_left = self.hands_left.saturating_add(1);
            }
            VoucherKind::Wasteful | VoucherKind::Recyclomancy => {
                self.base_discards += 1;
                self.discards_left = self.discards_left.saturating_add(1);
            }
            VoucherKind::TarotMerchant => self.tarot_rate = 9.6,
            VoucherKind::TarotTycoon => self.tarot_rate = 32.0,
            VoucherKind::PlanetMerchant => self.planet_rate = 9.6,
            VoucherKind::PlanetTycoon => self.planet_rate = 32.0,
            VoucherKind::SeedMoney => self.interest_cap = 50,
            VoucherKind::MoneyTree => self.interest_cap = 100,
            VoucherKind::Blank => {}
            VoucherKind::MagicTrick => {
                self.magic_trick = true;
                self.playing_card_rate = 4.0;
            }
            VoucherKind::Hieroglyph | VoucherKind::Petroglyph => {
                self.ante = self.ante.saturating_sub(1);
                self.blind_ante = self.blind_ante.saturating_sub(1);
                if voucher == VoucherKind::Hieroglyph {
                    self.base_hands = self.base_hands.saturating_sub(1).max(1);
                    self.hands_left = self.hands_left.saturating_sub(1).max(1);
                } else {
                    self.base_discards = self.base_discards.saturating_sub(1);
                    self.discards_left = self.discards_left.saturating_sub(1);
                }
            }
            VoucherKind::DirectorsCut => self.boss_rerolls += 1,
            VoucherKind::Retcon => self.boss_rerolls = u32::MAX,
            VoucherKind::PaintBrush | VoucherKind::Palette => {
                self.hand_size += 1;
                self.round_hand_size = self.hand_size;
            }
            VoucherKind::Antimatter => self.joker_slots += 1,
            VoucherKind::Observatory => self.observatory = true,
            VoucherKind::Illusion => {
                self.illusion = true;
                self.playing_card_rate = 4.0;
            }
        }
    }

    fn play_context(&self, played_indices: &[usize]) -> JokerContext {
        let mut context = self.joker_context();
        let held: Vec<Card> = self
            .hand
            .iter()
            .enumerate()
            .filter(|(index, _)| !played_indices.contains(index))
            .map(|(_, card)| *card)
            .collect();
        context.lowest_rank = held
            .iter()
            .filter(|card| card.enhancement != Enhancement::Stone && !card.debuffed)
            .min_by_key(|card| card.rank.value())
            .map(|card| card_nominal_value(*card))
            .unwrap_or(0);
        context.face_cards_in_hand = held
            .iter()
            .filter(|card| !card.debuffed && self.card_is_face(**card))
            .count();
        context.kings_in_hand = held
            .iter()
            .filter(|card| !card.debuffed && card_is_rank(**card, Rank::King))
            .count();
        context.queens_in_hand = held
            .iter()
            .filter(|card| !card.debuffed && card_is_rank(**card, Rank::Queen))
            .count();
        context.all_cards_black = held.iter().all(|card| {
            card.enhancement != Enhancement::Stone
                && ((card.enhancement == Enhancement::Wild && !card.debuffed)
                    || matches!(card.suit, Suit::Spades | Suit::Clubs))
        });
        context.all_cards_hearts = held.iter().all(|card| {
            card.enhancement != Enhancement::Stone
                && ((card.enhancement == Enhancement::Wild && !card.debuffed)
                    || card.suit == Suit::Hearts)
        });
        context
    }

    fn joker_context(&self) -> JokerContext {
        let lowest_rank = self
            .hand
            .iter()
            .filter(|card| card.enhancement != Enhancement::Stone && !card.debuffed)
            .min_by_key(|card| card.rank.value())
            .map(|card| card_nominal_value(*card))
            .unwrap_or(0);
        JokerContext {
            money: self.money,
            hands_left: self.hands_left,
            discards_left: self.discards_left,
            deck_len: self.deck.len(),
            full_deck_len: self.deck.len() + self.discard_pile.len() + self.hand.len(),
            hand_len: self.hand.len(),
            joker_count: self.jokers.len(),
            joker_slots: self.joker_slots,
            consumable_slots: self.consumable_slots,
            hands_played: self.stats.hands_played,
            discards_used: self.stats.discards_used,
            cards_added: self.stats.cards_added,
            jokers_sold: self.stats.jokers_sold,
            cards_sold: self.stats.cards_sold,
            cards_destroyed: self.stats.cards_destroyed,
            glass_broken: self.stats.glass_broken,
            tarots_used: self.stats.tarots_used,
            planets_used: self.stats.planets_used,
            unique_planets_used: self.planet_hands_used.len(),
            spectrals_used: self.stats.spectrals_used,
            vouchers_redeemed: self.stats.vouchers_redeemed,
            skips: self.stats.skips,
            rerolls: self.stats.rerolls,
            rounds_played: self.stats.rounds_played,
            lowest_rank,
            face_cards_in_hand: self
                .hand
                .iter()
                .filter(|card| !card.debuffed && self.card_is_face(**card))
                .count(),
            kings_in_hand: self
                .hand
                .iter()
                .filter(|card| !card.debuffed && card_is_rank(**card, Rank::King))
                .count(),
            queens_in_hand: self
                .hand
                .iter()
                .filter(|card| !card.debuffed && card_is_rank(**card, Rank::Queen))
                .count(),
            steel_cards_in_deck: self
                .hand
                .iter()
                .chain(self.discard_pile.iter())
                .chain(self.deck.cards.iter())
                .filter(|card| card.enhancement == Enhancement::Steel)
                .count(),
            stone_cards_in_deck: self
                .hand
                .iter()
                .chain(self.discard_pile.iter())
                .chain(self.deck.cards.iter())
                .filter(|card| card.enhancement == Enhancement::Stone)
                .count(),
            nine_cards_in_deck: self
                .hand
                .iter()
                .chain(self.discard_pile.iter())
                .chain(self.deck.cards.iter())
                .filter(|card| card_is_rank(**card, Rank::Nine))
                .count(),
            enhanced_cards_in_deck: self
                .hand
                .iter()
                .chain(self.discard_pile.iter())
                .chain(self.deck.cards.iter())
                .filter(|card| card.enhancement != Enhancement::None)
                .count(),
            first_played_card: self.first_played_card,
            last_hand_type: self.current_hand_type,
            hands_played_this_round: self.seen_hands.len(),
            current_hand_played_this_round: 0,
            current_hand_played_total: 0,
            last_hand_card_count: self
                .played_hands
                .last()
                .map(|hand| hand.cards.len())
                .unwrap_or(0),
            last_hand_had_ace: self
                .played_hands
                .last()
                .map(|hand| hand.cards.iter().any(|card| card_is_rank(*card, Rank::Ace)))
                .unwrap_or(false),
            last_hand_had_face: self
                .played_hands
                .last()
                .map(|hand| hand.cards.iter().any(|card| self.card_is_face(*card)))
                .unwrap_or(false),
            discarded_jacks: 0,
            boss_blind: self.blind == BlindKind::Boss,
            hand_repeated: false,
            probability_multiplier: self.probability_multiplier() as f64,
            all_cards_black: self.hand.iter().all(|card| {
                card.enhancement != Enhancement::Stone
                    && ((card.enhancement == Enhancement::Wild && !card.debuffed)
                        || matches!(card.suit, Suit::Spades | Suit::Clubs))
            }),
            all_cards_hearts: self.hand.iter().all(|card| {
                card.enhancement != Enhancement::Stone
                    && ((card.enhancement == Enhancement::Wild && !card.debuffed)
                        || card.suit == Suit::Hearts)
            }),
            pareidolia: self.has_pareidolia(),
            smeared: self.has_smeared(),
            starting_deck_size: self.starting_deck_size,
            round_discards_used: self.round_discards_used,
            played_is_most_played: false,
            retrigger_counts: [1; 5],
            first_hand: self.stats.hands_played == 0,
            last_hand: self.hands_left == 1,
            most_played_hand: self.most_played_hand(),
        }
    }

    fn most_played_hand(&self) -> PokerHand {
        const ORDER: [PokerHand; 12] = [
            PokerHand::FlushFive,
            PokerHand::FlushHouse,
            PokerHand::FiveOfAKind,
            PokerHand::StraightFlush,
            PokerHand::FourOfAKind,
            PokerHand::FullHouse,
            PokerHand::Flush,
            PokerHand::Straight,
            PokerHand::ThreeOfAKind,
            PokerHand::TwoPair,
            PokerHand::Pair,
            PokerHand::HighCard,
        ];
        let mut best = PokerHand::HighCard;
        let mut best_count = 0_u32;
        for hand in ORDER {
            let count = self.hand_play_counts[hand.index() as usize];
            if count > best_count {
                best = hand;
                best_count = count;
            }
        }
        best
    }

    fn is_most_played_hand_for_obelisk(&self, hand: PokerHand) -> bool {
        let canonical = hand.canonical();
        let current_before = self.hand_play_counts[canonical.index() as usize];
        let max_other_before = self
            .visible_hands
            .iter()
            .copied()
            .filter(|candidate| candidate.canonical() != canonical)
            .map(|candidate| self.hand_play_counts[candidate.canonical().index() as usize])
            .max()
            .unwrap_or(0);
        // After incrementing current_before by 1, current > max_other <=> current_before >= max_other.
        current_before >= max_other_before
    }

    pub fn consumable_slots_used(&self) -> usize {
        self.consumables
            .iter()
            .filter(|consumable| consumable.edition != Edition::Negative)
            .count()
    }

    fn on_playing_card_added(&mut self) {
        for joker in &mut self.jokers {
            if joker.kind == JokerKind::Hologram && !joker.debuffed {
                joker.x_mult += 0.25;
            }
        }
    }

    fn full_deck_non_stone_cards(&self) -> Vec<Card> {
        let mut cards: Vec<Card> = self
            .deck
            .cards
            .iter()
            .chain(self.discard_pile.iter())
            .chain(self.hand.iter())
            .copied()
            .filter(|card| card.enhancement != Enhancement::Stone)
            .collect();
        cards.sort_by_key(|card| card.serial_id);
        cards
    }

    fn roll_mail_rank(&mut self) -> i64 {
        let cards = self.full_deck_non_stone_cards();
        if !cards.is_empty() {
            let key = format!("mail{}", self.ante);
            let chosen = cards[self.rng.below(&key, cards.len() as u64) as usize];
            i64::from(chosen.rank.value())
        } else {
            i64::from(Rank::Ace.value())
        }
    }

    fn roll_castle_suit(&mut self) -> i64 {
        let cards = self.full_deck_non_stone_cards();
        if !cards.is_empty() {
            let key = format!("cas{}", self.ante);
            let chosen = cards[self.rng.below(&key, cards.len() as u64) as usize];
            i64::from(chosen.suit.index()) + 1
        } else {
            i64::from(Suit::Spades.index()) + 1
        }
    }

    fn roll_idol_card(&mut self) -> i64 {
        let cards = self.full_deck_non_stone_cards();
        if !cards.is_empty() {
            let key = format!("idol{}", self.ante);
            let chosen = cards[self.rng.below(&key, cards.len() as u64) as usize];
            i64::from((chosen.rank.value() - 2) * 4 + chosen.suit.index()) + 1
        } else {
            i64::from((Rank::Ace.value() - 2) * 4 + Suit::Spades.index()) + 1
        }
    }

    fn roll_ancient_suit(&mut self, current_state: i64) -> i64 {
        let current_suit = if current_state > 0 {
            Suit::from_index((current_state - 1) as u8).unwrap_or(Suit::Spades)
        } else {
            Suit::Spades
        };
        let others: Vec<Suit> = [Suit::Spades, Suit::Hearts, Suit::Clubs, Suit::Diamonds]
            .into_iter()
            .filter(|&suit| suit != current_suit)
            .collect();
        let next_suit = others[self
            .rng
            .below(&format!("anc{}", self.ante), others.len() as u64)
            as usize];
        i64::from(next_suit.index()) + 1
    }

    fn roll_todo_hand(&mut self, current_state: i64) -> i64 {
        let candidates: Vec<PokerHand> = self
            .visible_hands
            .iter()
            .copied()
            .filter(|hand| hand.canonical().index() as i64 + 1 != current_state)
            .collect();
        let pool = if candidates.is_empty() {
            &self.visible_hands
        } else {
            &candidates
        };
        let hand = pool[self.rng.below("to_do", pool.len() as u64) as usize];
        hand.canonical().index() as i64 + 1
    }

    fn initialize_joker(&mut self, joker: &mut Joker) {
        if joker.state != 0 && joker.kind != JokerKind::Castle {
            return;
        }
        match joker.kind {
            JokerKind::TodoList if joker.state == 0 => {
                joker.state = self.roll_todo_hand(0);
            }
            JokerKind::Mail if joker.state == 0 => {
                joker.state = self.roll_mail_rank();
            }
            JokerKind::Castle if joker.aux_state == 0 => {
                joker.aux_state = self.roll_castle_suit();
            }
            JokerKind::Idol if joker.state == 0 => {
                joker.state = self.roll_idol_card();
            }
            JokerKind::Ancient if joker.state == 0 => {
                joker.state = self.roll_ancient_suit(0);
            }
            _ => {}
        }
    }

    pub fn can_afford(&self, cost: i32) -> bool {
        if cost <= 0 {
            return true;
        }
        let credit_cards = self
            .jokers
            .iter()
            .filter(|joker| joker.kind == JokerKind::CreditCard && !joker.debuffed)
            .count() as i32;
        self.money - cost >= -20 * credit_cards
    }

    pub fn can_add_joker(&self, joker: &Joker) -> bool {
        joker.edition == Edition::Negative || self.jokers.len() < self.joker_slots
    }

    fn apply_joker_passive_addition(&mut self, joker: &Joker) {
        match joker.kind {
            JokerKind::Juggler => self.hand_size += 1,
            JokerKind::Drunkard => self.base_discards += 1,
            JokerKind::Troubadour => {
                self.hand_size += 2;
                self.base_hands = self.base_hands.saturating_sub(1).max(1);
            }
            JokerKind::MerryAndy => {
                self.base_discards += 3;
                self.hand_size = self.hand_size.saturating_sub(1);
            }
            JokerKind::Stuntman => self.hand_size = self.hand_size.saturating_sub(2),
            JokerKind::TurtleBean => self.hand_size += joker.state.max(0) as usize,
            _ => {}
        }
        if joker.edition == Edition::Negative {
            self.joker_slots += 1;
        }
        self.sync_dynamic_hand_size();
        if joker.kind == JokerKind::Chaos
            && let Some(shop) = &mut self.shop
        {
            shop.free_rerolls = shop.free_rerolls.saturating_add(1);
        }
    }

    fn add_joker(&mut self, mut joker: Joker) -> bool {
        if !self.can_add_joker(&joker) {
            return false;
        }
        if self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.has_custom("all_eternal"))
            && joker_eternal_compat(joker.kind)
            && !joker.stickers.contains(&Sticker::Eternal)
        {
            joker.stickers.push(Sticker::Eternal);
        }
        self.apply_joker_passive_addition(&joker);
        self.initialize_joker(&mut joker);
        self.mark_used_joker(joker.kind.id());
        let added_astronomer = joker.kind == JokerKind::Astronomer && !joker.debuffed;
        self.jokers.push(joker);
        if added_astronomer {
            self.reprice_shop();
        }
        true
    }

    fn apply_joker_passive_removal(&mut self, joker: &Joker) {
        if joker.kind == JokerKind::Chaos
            && let Some(shop) = &mut self.shop
        {
            shop.free_rerolls = shop.free_rerolls.saturating_sub(1);
        }
        match joker.kind {
            JokerKind::Juggler => self.hand_size = self.hand_size.saturating_sub(1),
            JokerKind::Drunkard => self.base_discards = self.base_discards.saturating_sub(1),
            JokerKind::Troubadour => {
                self.hand_size = self.hand_size.saturating_sub(2);
                self.base_hands = self.base_hands.saturating_add(1);
            }
            JokerKind::MerryAndy => {
                self.base_discards = self.base_discards.saturating_sub(3);
                self.hand_size = self.hand_size.saturating_add(1);
            }
            JokerKind::Stuntman => self.hand_size = self.hand_size.saturating_add(2),
            JokerKind::TurtleBean => {
                self.hand_size = self.hand_size.saturating_sub(joker.state.max(0) as usize)
            }
            _ => {}
        }
        self.round_hand_size = self.hand_size;
    }

    fn apply_joker_removal_effects(&mut self, joker: &Joker) {
        if !joker.debuffed {
            self.apply_joker_passive_removal(joker);
        }
        if joker.edition == Edition::Negative {
            self.joker_slots = self.joker_slots.saturating_sub(1);
        }
        if joker.kind == JokerKind::Astronomer {
            self.reprice_shop();
        }
    }

    fn process_joker_events(&mut self, events: Vec<JokerEvent>) {
        let mut destroy_indices: Vec<usize> = Vec::new();
        for event in events {
            match event {
                JokerEvent::Money(amount) => self.money += amount,
                JokerEvent::AddTarot(append) => {
                    if self.consumable_slots_used() < self.consumable_slots {
                        let consumable =
                            Consumable::new(self.random_tarot_with_append(append, false));
                        self.consumables.push(consumable);
                    }
                }
                JokerEvent::AddPlanet => {
                    if self.consumable_slots_used() < self.consumable_slots {
                        let consumable =
                            Consumable::new(ConsumableKind::Planet(self.random_hand()));
                        self.consumables.push(consumable);
                    }
                }
                JokerEvent::AddSpectral(append) => {
                    if self.consumable_slots_used() < self.consumable_slots {
                        let consumable =
                            Consumable::new(self.random_spectral_with_append(append, false));
                        self.consumables.push(consumable);
                    }
                }
                JokerEvent::CopyRandomConsumableNegative => {
                    if !self.consumables.is_empty()
                        && let Some(index) = self
                            .consumables
                            .get(self.rng.below("perkeo", self.consumables.len() as u64) as usize)
                    {
                        let mut copy = *index;
                        copy.edition = Edition::Negative;
                        self.consumables.push(copy);
                    }
                }
                JokerEvent::IncreaseSellValues => {
                    for joker in &mut self.jokers {
                        joker.sell_bonus += 1;
                    }
                    for consumable in &mut self.consumables {
                        consumable.sell_bonus += 1;
                    }
                }
                JokerEvent::AddJoker(kind) => {
                    self.add_joker(Joker::new(kind));
                }
                JokerEvent::AddRandomJokerOfRarity { rarity, append } => {
                    if self.jokers.len() >= self.joker_slots {
                        continue;
                    }
                    let kind = match rarity {
                        Rarity::Common => {
                            self.random_joker_with_append(Some(append), Some(0.0), false)
                        }
                        Rarity::Uncommon => {
                            self.random_joker_with_append(Some(append), Some(0.8), false)
                        }
                        Rarity::Rare => {
                            self.random_joker_with_append(Some(append), Some(0.99), false)
                        }
                        Rarity::Legendary => {
                            self.random_joker_with_append(Some(append), None, true)
                        }
                    };
                    let mut joker = Joker::new(kind);
                    if let Some(edition) = self.poll_edition(&format!("edi{append}{}", self.ante)) {
                        joker.edition = edition;
                    }
                    self.add_joker(joker);
                }
                JokerEvent::DestroyJoker(index) => {
                    if index < self.jokers.len()
                        && !self.jokers[index].stickers.contains(&Sticker::Eternal)
                    {
                        destroy_indices.push(index);
                    }
                }
                JokerEvent::GrosMichelExtinct => {
                    self.gros_michel_extinct = true;
                }
                JokerEvent::AddHandSize(amount) => {
                    self.hand_size = (self.hand_size as i32 + amount).max(1) as usize;
                    self.round_hand_size = self.hand_size;
                }
                JokerEvent::AddRoundHands(amount) => {
                    self.hands_left = (self.hands_left as i32 + amount).max(0) as u32;
                }
                JokerEvent::AddHands(amount) => {
                    self.base_hands = (self.base_hands as i32 + amount).max(0) as u32;
                    self.hands_left = (self.hands_left as i32 + amount).max(0) as u32;
                }
                JokerEvent::AddDiscards(amount) => {
                    self.base_discards = (self.base_discards as i32 + amount).max(0) as u32;
                    self.discards_left = (self.discards_left as i32 + amount).max(0) as u32;
                }
                JokerEvent::ClearDiscards => {
                    self.discards_left = 0;
                }
                JokerEvent::AddJokerSlots(amount) => {
                    self.joker_slots = (self.joker_slots as i32 + amount).max(1) as usize;
                }
                JokerEvent::AddConsumableSlots(amount) => {
                    self.consumable_slots = (self.consumable_slots as i32 + amount).max(1) as usize;
                }
                JokerEvent::AddTag(tag) => self.add_tag(tag),
                JokerEvent::AddCardToHand(mut card) => {
                    card.serial_id = self.next_card_id;
                    self.next_card_id += 1;
                    card.played_this_ante = false;
                    card.debuffed = self.boss_debuffs_card(card);
                    self.stats.cards_added += 1;
                    self.hand.push(card);
                    self.on_playing_card_added();
                }
                JokerEvent::AddCardToDeck(mut card) => {
                    card.serial_id = self.next_card_id;
                    self.next_card_id += 1;
                    card.played_this_ante = false;
                    self.stats.cards_added += 1;
                    self.deck.cards.push(card);
                    self.on_playing_card_added();
                }
            }
        }
        destroy_indices.sort_unstable_by(|a, b| b.cmp(a));
        destroy_indices.dedup();
        for index in destroy_indices {
            if index < self.jokers.len() && !self.jokers[index].stickers.contains(&Sticker::Eternal)
            {
                let joker = self.jokers.remove(index);
                self.apply_joker_removal_effects(&joker);
                self.refresh_used_joker(joker.kind.id());
            }
        }
    }

    fn apply_stake_stickers(&mut self, joker: &mut Joker, pack: bool) {
        let ante = self.ante.to_string();
        let sticker_key = if pack {
            format!("packetper{ante}")
        } else {
            format!("etperpoll{ante}")
        };
        let poll = self.rng.random(&sticker_key);
        if self.stake.index() >= crate::stake::Stake::Black.index() && poll > 0.7 {
            if joker_eternal_compat(joker.kind) {
                joker.stickers.push(Sticker::Eternal);
            }
        } else if self.stake.index() >= crate::stake::Stake::Orange.index()
            && poll > 0.4
            && poll <= 0.7
            && joker_perishable_compat(joker.kind)
        {
            joker.stickers.push(Sticker::Perishable);
            joker.perishable_left = 5;
        }
        if self.stake == crate::stake::Stake::Gold {
            let rental_key = if pack {
                format!("packssjr{ante}")
            } else {
                format!("ssjr{ante}")
            };
            if self.rng.random(&rental_key) > 0.7 {
                joker.stickers.push(Sticker::Rental);
            }
        }
    }

    fn probability_multiplier(&self) -> u64 {
        let oops_count = self
            .jokers
            .iter()
            .filter(|joker| joker.kind == JokerKind::Oops && !joker.debuffed)
            .count() as u32;
        1_u64.checked_shl(oops_count).unwrap_or(u64::MAX)
    }

    fn chance(&mut self, key: &str, numerator: u64, denominator: u64) -> bool {
        let multiplier = self.probability_multiplier();
        self.rng
            .chance(key, (numerator * multiplier).min(denominator), denominator)
    }

    /// 选择当前盲注、初始化回合资源并抽取起手牌。
    pub fn select_blind(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::BlindSelect)?;
        self.blind = self.blind_on_deck;
        self.blind_ante = self.ante;
        self.start_round();
        Ok(())
    }

    /// 支付 10 金币并重新随机当前 Boss。
    pub fn reroll_boss(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::BlindSelect)?;
        if self.boss_rerolls == 0 {
            return Err(RunError::InvalidPhase("no boss rerolls remain".to_string()));
        }
        if !self.can_afford(10) {
            return Err(RunError::NotEnoughMoney);
        }
        self.money -= 10;
        if self.boss_rerolls != u32::MAX {
            self.boss_rerolls -= 1;
        }
        let challenge = self.challenge.clone();
        self.boss = Self::random_boss(
            &mut self.rng,
            self.ante,
            challenge.as_ref(),
            &mut self.bosses_used,
        );
        Ok(())
    }

    pub(crate) fn add_tag(&mut self, tag: TagKind) {
        self.tags.push(tag);
        if tag == TagKind::Double {
            self.double_tags = self.double_tags.saturating_add(1);
            self.double_tag_next = true;
            return;
        }
        let copies = if self.double_tags > 0 {
            let n = self.double_tags;
            self.double_tags = 0;
            self.double_tag_next = false;
            n
        } else if self.double_tag_next {
            self.double_tag_next = false;
            1
        } else {
            0
        };
        if tag == TagKind::Orbital {
            let hand = self.random_orbital_hand();
            for _ in 0..(1 + copies) {
                for _ in 0..3 {
                    self.hand_levels.level_up(hand);
                }
            }
        } else {
            for _ in 0..(1 + copies) {
                self.apply_tag(tag);
            }
        }
    }

    /// 跳过非 Boss 盲注，获得对应 Tag 并推进盲注。
    pub fn skip_blind(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::BlindSelect)?;
        if self.blind == BlindKind::Boss {
            return Err(RunError::InvalidPhase(
                "cannot skip a boss blind".to_string(),
            ));
        }
        let tag = match self.blind {
            BlindKind::Small => self.small_tag.take(),
            BlindKind::Big => self.big_tag.take(),
            BlindKind::Boss => None,
        }
        .unwrap_or_else(|| self.random_tag());
        self.stats.skips += 1;
        let skip_ctx = self.joker_context();
        let skip_events =
            trigger_jokers(&mut self.jokers, JokerHook::Skip, &skip_ctx, &mut self.rng);
        self.process_joker_events(skip_events);
        self.add_tag(tag);
        self.blind_on_deck = match self.blind {
            BlindKind::Small => BlindKind::Big,
            BlindKind::Big => BlindKind::Boss,
            BlindKind::Boss => unreachable!(),
        };
        self.blind = self.blind_on_deck;
        self.phase = Phase::BlindSelect;
        self.prepare_next_round();
        if let Some(pack_kind) = self.pack.as_ref().map(|pack| pack.kind) {
            self.pack_return_phase = Some(Phase::BlindSelect);
            self.phase = Phase::PackOpen;
            self.on_pack_opened(pack_kind);
        }
        Ok(())
    }

    pub fn poker_rules(&self) -> PokerRules {
        PokerRules {
            four_fingers: self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::FourFingers && !joker.debuffed),
            shortcut: self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::Shortcut && !joker.debuffed),
            smeared: self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::Smeared && !joker.debuffed),
            splash: self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::Splash && !joker.debuffed),
            pareidolia: self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::Pareidolia && !joker.debuffed),
        }
    }

    fn selection_includes_forced_card(&self, indices: &[usize]) -> bool {
        if !self.boss_active() {
            return true;
        }
        if let Some(serial) = self.forced_card_serial {
            if self.hand.iter().any(|card| card.serial_id == serial) {
                return indices
                    .iter()
                    .any(|&index| self.hand[index].serial_id == serial);
            }
            return true;
        }
        if let Some(forced_id) = self.forced_card_id
            && self.hand.iter().any(|card| card.id() == forced_id)
        {
            return indices
                .iter()
                .any(|&index| self.hand[index].id() == forced_id);
        }
        true
    }

    pub fn play_indices_valid(&self, indices: &[usize]) -> bool {
        if indices.is_empty()
            || indices.len() > 5
            || indices.iter().any(|index| *index >= self.hand.len())
            || {
                let mut sorted = indices.to_vec();
                sorted.sort_unstable();
                sorted.windows(2).any(|pair| pair[0] == pair[1])
            }
        {
            return false;
        }
        self.selection_includes_forced_card(indices)
    }

    /// 打出指定手牌，完成计分、Joker 效果、补牌和回合结束判定。
    pub fn play(&mut self, indices: &[usize]) -> Result<ScoreResult, RunError> {
        self.require_phase(Phase::Playing)?;
        if self.hands_left == 0 {
            return Err(RunError::NoHands);
        }
        let _ = self.validate_selection(indices)?;
        if !self.selection_includes_forced_card(indices) {
            return Err(RunError::InvalidPhase(
                "Cerulean Bell forces a specific card to be selected".to_string(),
            ));
        }
        for hand_index in 0..self.hand.len() {
            let card = self.hand[hand_index];
            self.hand[hand_index].debuffed = self.boss_debuffs_card(card);
        }
        let mut cards: Vec<Card> = indices.iter().map(|&index| self.hand[index]).collect();
        self.remove_indices(indices);
        for card in &cards {
            self.clear_card_hidden(card.serial_id);
        }

        // press_play 阶段（在计分前执行：The Hook、The Tooth、The Fish、Crimson Heart）
        let mut boss_ability_triggered = false;
        let mut hooked_discarded: Vec<Card> = Vec::new();
        if self.boss_active() {
            match self.boss {
                BossId::Hook if !self.hand.is_empty() => {
                    boss_ability_triggered = true;
                    let count = self.hand.len().min(2);
                    let mut hooked = Vec::with_capacity(count);
                    for _ in 0..count {
                        let index = self.rng.below("hook", self.hand.len() as u64) as usize;
                        let mut card = self.hand.remove(index);
                        self.clear_card_hidden(card.serial_id);
                        card.debuffed = self.boss_debuffs_card(card);
                        hooked.push(card);
                    }
                    let destroyed = self.process_discarded_cards(&hooked, false);
                    for (offset, card) in hooked.into_iter().enumerate() {
                        if destroyed.contains(&offset) {
                            self.on_card_destroyed(card);
                        } else {
                            hooked_discarded.push(card);
                        }
                    }
                    self.discard_pile.extend(hooked_discarded.iter().copied());
                }
                BossId::Tooth => {
                    boss_ability_triggered = true;
                    self.money -= cards.len() as i32;
                }
                BossId::Fish => {
                    self.fish_prepped = true;
                }
                BossId::FinalHeart if !self.jokers.is_empty() => {
                    boss_ability_triggered = true;
                }
                _ => {}
            }
        }

        let rules = self.poker_rules();
        let mut score = score_hand_with_rules(&cards, &self.hand_levels, rules);
        let canonical_hand = score.hand.canonical();
        let most_played_before = self.most_played_hand();
        let ox_target = self.ox_target_hand.unwrap_or(most_played_before);
        let played_is_most_played = self.is_most_played_hand_for_obelisk(canonical_hand);

        // debuff_hand 阶段（The Psychic / The Eye / The Mouth 令本手 0 分但不阻止出牌；The Arm / The Ox 在计分前生效）
        let mut hand_debuffed = false;
        if self.boss_active() {
            match self.boss {
                BossId::Psychic if cards.len() < 5 => {
                    hand_debuffed = true;
                    boss_ability_triggered = true;
                }
                BossId::Eye if self.seen_hands.contains(&canonical_hand) => {
                    hand_debuffed = true;
                    boss_ability_triggered = true;
                }
                BossId::Mouth
                    if self
                        .current_hand_type
                        .is_some_and(|only| only.canonical() != canonical_hand) =>
                {
                    hand_debuffed = true;
                    boss_ability_triggered = true;
                }
                BossId::Arm if score.level > 1 => {
                    boss_ability_triggered = true;
                    self.hand_levels.level_down(canonical_hand);
                }
                BossId::Ox if canonical_hand == ox_target => {
                    boss_ability_triggered = true;
                    self.money = 0;
                }
                _ => {}
            }
        }

        if hand_debuffed {
            score.card_chips = 0;
            score.total_chips = 0.0;
            score.total_mult = 0.0;
            score.score = 0.0;
            self.hands_left -= 1;
            self.stats.hands_played += 1;
            for card in &mut cards {
                card.played_this_ante = true;
            }
            let played_cards = cards.clone();
            self.discard_pile.extend(cards);
            self.played_hands.push(PlayedHand {
                cards: played_cards,
                score: score.clone(),
            });
            if boss_ability_triggered {
                for joker in &self.jokers {
                    if joker.kind == JokerKind::Matador && !joker.debuffed {
                        self.money += 8;
                    }
                }
            }
            if self.round_score >= self.target_score {
                self.saved_by_mr_bones = false;
                self.complete_blind();
            } else if self.hands_left == 0 {
                if let Some(index) = self
                    .jokers
                    .iter()
                    .position(|joker| joker.kind == JokerKind::MrBones && !joker.debuffed)
                    && self.round_score >= self.target_score * 0.25
                {
                    let joker = self.jokers.remove(index);
                    self.apply_joker_removal_effects(&joker);
                    self.refresh_used_joker(joker.kind.id());
                    self.saved_by_mr_bones = true;
                    self.complete_blind();
                } else {
                    self.phase = Phase::GameOver;
                }
            } else {
                self.draw_cards_after_action(true);
                if self.hand.is_empty() {
                    self.phase = Phase::GameOver;
                }
            }
            return Ok(score);
        }

        if score.scoring_indices.iter().any(|&idx| cards[idx].debuffed) {
            boss_ability_triggered = true;
        }

        // context.before 阶段（按 1.0.1o 顺序：Midas/Vampire 从左到右 -> Space -> TodoList -> RideTheBus -> BeforeHand Jokers）
        let pareidolia = self.has_pareidolia();
        for joker_index in 0..self.jokers.len() {
            if self.jokers[joker_index].debuffed {
                continue;
            }
            match self.jokers[joker_index].kind {
                JokerKind::MidasMask => {
                    for &idx in &score.scoring_indices {
                        if !cards[idx].debuffed && content_card_is_face(cards[idx], pareidolia) {
                            cards[idx].enhancement = Enhancement::Gold;
                        }
                    }
                }
                JokerKind::Vampire => {
                    let mut enhanced = 0_i64;
                    for &idx in &score.scoring_indices {
                        if !cards[idx].debuffed && cards[idx].enhancement != Enhancement::None {
                            enhanced += 1;
                            cards[idx].enhancement = Enhancement::None;
                        }
                    }
                    self.jokers[joker_index].x_mult += 0.1 * enhanced as f64;
                }
                _ => {}
            }
        }

        let space_triggers = (0..self.jokers.len())
            .filter(|&i| {
                resolve_copy_target(&self.jokers, i)
                    .is_some_and(|t| self.jokers[t].kind == JokerKind::Space)
            })
            .count();
        for _ in 0..space_triggers {
            if self.chance("space", 1, 4) {
                self.hand_levels.level_up(canonical_hand);
            }
        }

        let todo_payout: i32 = (0..self.jokers.len())
            .filter_map(|i| resolve_copy_target(&self.jokers, i))
            .filter(|&t| {
                let joker = &self.jokers[t];
                joker.kind == JokerKind::TodoList
                    && joker.state > 0
                    && canonical_hand.index() as i64 + 1 == joker.state
            })
            .count() as i32
            * 4;
        self.money += todo_payout;

        let current_hand_had_face = score
            .scoring_indices
            .iter()
            .any(|&idx| !cards[idx].debuffed && self.card_is_face(cards[idx]));
        for joker in &mut self.jokers {
            if joker.kind == JokerKind::RideTheBus && !joker.debuffed {
                if current_hand_had_face {
                    joker.state = 0;
                } else {
                    joker.state += 1;
                }
            }
        }

        let mut before_ctx = self.play_context(&[]);
        before_ctx.last_hand_type = Some(canonical_hand);
        before_ctx.hands_played_this_round = self.seen_hands.len() + 1;
        before_ctx.last_hand_card_count = cards.len();
        before_ctx.first_played_card = cards.first().copied();
        before_ctx.played_is_most_played = played_is_most_played;
        before_ctx.last_hand_had_ace = cards.iter().any(|card| card_is_rank(*card, Rank::Ace));
        before_ctx.last_hand_had_face = cards.iter().any(|card| self.card_is_face(*card));
        let before_events = trigger_jokers(
            &mut self.jokers,
            JokerHook::BeforeHand,
            &before_ctx,
            &mut self.rng,
        );
        self.process_joker_events(before_events);

        // 重新读取牌型基础 Chips/Mult（Space Joker 与 The Arm 均已在 Flint 之前生效）
        score.level = self.hand_levels.level(canonical_hand);
        score.base_chips = self.hand_levels.chips(canonical_hand);
        score.base_mult = self.hand_levels.mult(canonical_hand);
        if self.boss_active() && self.boss == BossId::Flint {
            boss_ability_triggered = true;
            (score.base_chips, score.base_mult) =
                Self::flint_base_values(score.base_chips, score.base_mult);
        }
        score.card_chips = 0;
        score.total_chips = score.base_chips as f64;
        score.total_mult = score.base_mult as f64;

        let retrigger_counts = self.compute_retrigger_counts(&cards, &score.scoring_indices);

        // 1. 逐张计分牌交错计分（牌面筹码 -> 增强 -> 版本 -> 金蜡封 -> 牌面触发 Joker，支持重触发）
        let first_face_index = score
            .scoring_indices
            .iter()
            .copied()
            .find(|&idx| !cards[idx].debuffed && self.card_is_face(cards[idx]));
        let mut lucky_successes = 0_usize;
        let scoring_indices = score.scoring_indices.clone();
        for &idx in &scoring_indices {
            if cards[idx].debuffed {
                continue;
            }
            for _ in 0..retrigger_counts[idx] {
                let card = cards[idx];
                let card_chips = card.chips();
                score.card_chips += card_chips;
                score.total_chips += card_chips as f64;
                match card.enhancement {
                    Enhancement::Bonus => score.total_chips += 30.0,
                    Enhancement::Mult => score.total_mult += 4.0,
                    Enhancement::Glass => score.total_mult *= 2.0,
                    Enhancement::Stone => score.total_chips += 50.0,
                    Enhancement::Lucky => {
                        let mut triggered = false;
                        if self.chance("lucky_mult", 1, 5) {
                            score.total_mult += 20.0;
                            triggered = true;
                        }
                        if self.chance("lucky_money", 1, 15) {
                            self.money += 20;
                            triggered = true;
                        }
                        if triggered {
                            lucky_successes += 1;
                        }
                    }
                    Enhancement::None
                    | Enhancement::Wild
                    | Enhancement::Steel
                    | Enhancement::Gold => {}
                }
                match card.edition {
                    Edition::Foil => score.total_chips += 50.0,
                    Edition::Holographic => score.total_mult += 10.0,
                    Edition::Polychrome => score.total_mult *= 1.5,
                    Edition::Negative | Edition::None => {}
                }
                if card.seal == Seal::Gold {
                    self.money += 3;
                }
                let card_ctx = self.play_context(&[]);
                let fx = apply_on_scored_card_jokers(
                    &mut score,
                    card,
                    first_face_index == Some(idx),
                    &self.jokers,
                    &card_ctx,
                    &mut self.rng,
                );
                self.money += fx.money;
                if fx.hiker_chips > 0 {
                    cards[idx].bonus_chips += fx.hiker_chips;
                }
                for _ in 0..fx.eight_ball_tarots {
                    if self.consumable_slots_used() < self.consumable_slots {
                        let consumable =
                            Consumable::new(self.random_tarot_with_append("8ba", false));
                        self.consumables.push(consumable);
                    }
                }
                for wee_index in fx.wee_joker_indices {
                    if let Some(joker) = self.jokers.get_mut(wee_index) {
                        joker.state += 8;
                    }
                }
            }
        }
        if lucky_successes > 0 {
            for joker in &mut self.jokers {
                if joker.kind == JokerKind::LuckyCat && !joker.debuffed {
                    joker.x_mult += 0.25 * lucky_successes as f64;
                }
            }
        }

        // 2. 逐张留存手牌交错计分（此时 self.hand 仅剩留存手牌，含 DNA 复制卡且已排除 Hook 弃牌）
        let mime_copies = (0..self.jokers.len())
            .filter(|&i| {
                resolve_copy_target(&self.jokers, i)
                    .is_some_and(|t| self.jokers[t].kind == JokerKind::Mime)
            })
            .count();
        let mut raised_fist_hand_index: Option<usize> = None;
        let mut min_rank_val = u8::MAX;
        for (hand_idx, card) in self.hand.iter().enumerate() {
            if card.enhancement == Enhancement::Stone {
                continue;
            }
            if card.rank.value() <= min_rank_val {
                min_rank_val = card.rank.value();
                raised_fist_hand_index = Some(hand_idx);
            }
        }
        let hand_snapshot = self.hand.clone();
        for (hand_idx, &card) in hand_snapshot.iter().enumerate() {
            if card.debuffed {
                continue;
            }
            let held_reps = 1 + usize::from(card.seal == Seal::Red) + mime_copies;
            for _ in 0..held_reps {
                if card.enhancement == Enhancement::Steel {
                    score.total_mult *= 1.5;
                }
                let held_ctx = self.play_context(&[]);
                let earned = apply_held_card_jokers(
                    &mut score,
                    card,
                    raised_fist_hand_index == Some(hand_idx),
                    &self.jokers,
                    &held_ctx,
                    &mut self.rng,
                );
                self.money += earned;
            }
        }

        // 3. 独立 Joker 计分阶段（Foil/Holo -> 主效果 -> Baseball -> Polychrome）
        let mut context = self.play_context(&[]);
        context.retrigger_counts = retrigger_counts;
        context.hand_repeated = self.seen_hands.contains(&canonical_hand);
        context.current_hand_played_this_round = self
            .seen_hands
            .iter()
            .filter(|hand| hand.canonical() == canonical_hand)
            .count()
            + 1;
        context.current_hand_played_total =
            self.hand_play_counts[canonical_hand.index() as usize] as usize + 1;
        context.last_hand_type = Some(canonical_hand);
        context.hands_played_this_round = self.seen_hands.len() + 1;
        context.last_hand_card_count = cards.len();
        context.last_hand_had_ace = cards.iter().any(|card| card_is_rank(*card, Rank::Ace));
        context.last_hand_had_face = cards.iter().any(|card| self.card_is_face(*card));
        context.played_is_most_played = played_is_most_played;
        apply_independent_jokers(&mut score, &cards, &self.jokers, &context, &mut self.rng);

        // 4. Observatory（每个匹配星球卡独立 ×1.5）、chips_dollar_cap 与 Plasma Deck 均衡
        if self.observatory {
            let matching_planets = self
                .consumables
                .iter()
                .filter(|consumable| {
                    matches!(consumable.kind, ConsumableKind::Planet(planet) if planet.canonical() == canonical_hand)
                })
                .count();
            if matching_planets > 0 {
                score.total_mult *= 1.5_f64.powi(matching_planets as i32);
            }
        }
        let has_chips_dollar_cap = self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.has_custom("chips_dollar_cap"));
        if has_chips_dollar_cap {
            score.total_chips = score.total_chips.min(f64::from(self.money.max(0)));
        }
        if self.deck_kind == DeckKind::Plasma {
            let balanced = ((score.total_chips + score.total_mult) / 2.0).floor();
            score.total_chips = balanced;
            score.total_mult = balanced;
        }
        if has_chips_dollar_cap {
            score.total_chips = score.total_chips.min(f64::from(self.money.max(0)));
        }
        score.recalculate();

        // 5. 计分后卡牌销毁判定（Sixth Sense 与 Glass 1/4 破碎，每张 Glass 牌仅检定一次）
        let mut shattered: Vec<usize> = Vec::new();
        if self.seen_hands.is_empty()
            && cards.len() == 1
            && !cards[0].debuffed
            && card_is_rank(cards[0], Rank::Six)
            && self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::SixthSense && !joker.debuffed)
        {
            if self.consumable_slots_used() < self.consumable_slots {
                let consumable = Consumable::new(self.random_spectral_with_append("sixth", false));
                self.consumables.push(consumable);
            }
            shattered.push(0);
        }
        for &idx in &scoring_indices {
            if !cards[idx].debuffed
                && cards[idx].enhancement == Enhancement::Glass
                && !shattered.contains(&idx)
                && self.chance("glass", 1, 4)
            {
                shattered.push(idx);
            }
        }

        self.round_score += score.score;
        self.hands_left -= 1;
        self.stats.hands_played += 1;
        self.hand_play_counts[canonical_hand.index() as usize] += 1;
        if !self.visible_hands.contains(&canonical_hand) {
            self.visible_hands.push(canonical_hand);
        }
        self.stats.total_score += score.score.floor();
        self.seen_hands.push(canonical_hand);
        self.current_hand_type = Some(canonical_hand);
        if self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.has_custom("debuff_played_cards"))
        {
            for &idx in &scoring_indices {
                let serial = cards[idx].serial_id;
                if !self.challenge_debuffed_serials.contains(&serial) {
                    self.challenge_debuffed_serials.push(serial);
                }
                let id = cards[idx].id();
                if !self.challenge_debuffed_card_ids.contains(&id) {
                    self.challenge_debuffed_card_ids.push(id);
                }
            }
        }
        if self.boss_active() && self.boss == BossId::Pillar {
            for card in &cards {
                let id = card.id();
                if !self.debuffed_card_ids.contains(&id) {
                    self.debuffed_card_ids.push(id);
                }
            }
        }

        for card in &mut cards {
            card.played_this_ante = true;
        }
        let played_cards = cards.clone();
        if self.first_played_card.is_none() {
            self.first_played_card = cards.first().copied();
        }
        for (offset, card) in cards.into_iter().enumerate() {
            if shattered.contains(&offset) {
                self.on_card_destroyed(card);
            } else {
                self.discard_pile.push(card);
            }
        }
        self.played_hands.push(PlayedHand {
            cards: played_cards,
            score: score.clone(),
        });

        if boss_ability_triggered {
            for joker in &self.jokers {
                if joker.kind == JokerKind::Matador && !joker.debuffed {
                    self.money += 8;
                }
            }
        }
        let mut after_ctx = self.joker_context();
        after_ctx.last_hand_type = Some(canonical_hand);
        after_ctx.last_hand_card_count = indices.len();
        after_ctx.last_hand_had_ace = self
            .played_hands
            .last()
            .is_some_and(|hand| hand.cards.iter().any(|card| card_is_rank(*card, Rank::Ace)));
        after_ctx.last_hand_had_face = self
            .played_hands
            .last()
            .is_some_and(|hand| hand.cards.iter().any(|card| self.card_is_face(*card)));
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::AfterHand,
            &after_ctx,
            &mut self.rng,
        );
        self.process_joker_events(events);

        if self.round_score >= self.target_score {
            self.saved_by_mr_bones = false;
            self.complete_blind();
        } else if self.hands_left == 0 {
            if let Some(index) = self
                .jokers
                .iter()
                .position(|joker| joker.kind == JokerKind::MrBones && !joker.debuffed)
                && self.round_score >= self.target_score * 0.25
            {
                let joker = self.jokers.remove(index);
                self.apply_joker_removal_effects(&joker);
                self.refresh_used_joker(joker.kind.id());
                self.saved_by_mr_bones = true;
                self.complete_blind();
            } else {
                self.phase = Phase::GameOver;
            }
        } else {
            self.draw_cards_after_action(true);
            if self.hand.is_empty() {
                self.phase = Phase::GameOver;
            }
        }
        Ok(score)
    }

    pub fn boss_disabled(&self) -> bool {
        self.boss_disabled_by_joker
            || self
                .jokers
                .iter()
                .any(|joker| joker.kind == JokerKind::Chicot && !joker.debuffed)
    }

    pub fn boss_active(&self) -> bool {
        self.blind == BlindKind::Boss && !self.boss_disabled()
    }

    fn has_pareidolia(&self) -> bool {
        self.jokers
            .iter()
            .any(|joker| joker.kind == JokerKind::Pareidolia && !joker.debuffed)
    }

    fn has_smeared(&self) -> bool {
        self.jokers
            .iter()
            .any(|joker| joker.kind == JokerKind::Smeared && !joker.debuffed)
    }

    fn card_is_face(&self, card: Card) -> bool {
        content_card_is_face(card, self.has_pareidolia())
    }

    fn on_card_destroyed(&mut self, card: Card) {
        self.stats.cards_destroyed += 1;
        if card.enhancement == Enhancement::Glass {
            self.stats.glass_broken += 1;
            for joker in &mut self.jokers {
                if joker.kind == JokerKind::Glass && !joker.debuffed {
                    joker.x_mult += 0.75;
                }
            }
        }
        if !card.debuffed && self.card_is_face(card) {
            for joker in &mut self.jokers {
                if joker.kind == JokerKind::Caino && !joker.debuffed {
                    joker.x_mult += 1.0;
                }
            }
        }
    }

    pub fn is_card_hidden(&self, card: Card) -> bool {
        self.hidden_card_serials.contains(&card.serial_id)
            || self.challenge_hidden_serials.contains(&card.serial_id)
            || self.hidden_card_ids.contains(&card.id())
    }

    fn clear_card_hidden(&mut self, serial_id: u32) {
        self.hidden_card_serials.retain(|&id| id != serial_id);
        self.challenge_hidden_serials.retain(|&id| id != serial_id);
    }

    fn maybe_flip_drawn_card(&mut self, card: Card) {
        let mut boss_flip = false;
        if self.boss_active() {
            match self.boss {
                BossId::Wheel => {
                    if self.chance("wheel", 1, 7) {
                        boss_flip = true;
                    }
                }
                BossId::House if self.seen_hands.is_empty() && self.round_discards_used == 0 => {
                    boss_flip = true;
                }
                BossId::Mark if self.card_is_face(card) => {
                    boss_flip = true;
                }
                BossId::Fish if self.fish_prepped => {
                    boss_flip = true;
                }
                _ => {}
            }
        }
        if boss_flip && !self.hidden_card_serials.contains(&card.serial_id) {
            self.hidden_card_serials.push(card.serial_id);
        }
        if let Some(divisor) = self
            .challenge
            .as_ref()
            .and_then(|challenge| challenge.custom_value("flipped_cards"))
            .and_then(|value| value.as_u64())
            .filter(|value| *value > 0)
            && self.chance("flipped_card", 1, divisor)
            && !self.challenge_hidden_serials.contains(&card.serial_id)
        {
            self.challenge_hidden_serials.push(card.serial_id);
        }
    }

    fn sync_forced_card_for_bell(&mut self) {
        if !self.boss_active() || self.boss != BossId::FinalBell {
            self.forced_card_serial = None;
            self.forced_card_id = None;
            return;
        }
        if let Some(serial) = self.forced_card_serial
            && self.hand.iter().any(|card| card.serial_id == serial)
        {
            return;
        }
        if !self.hand.is_empty() {
            let index = self.rng.below("cerulean_bell", self.hand.len() as u64) as usize;
            self.forced_card_serial = Some(self.hand[index].serial_id);
            self.forced_card_id = Some(self.hand[index].id());
        } else {
            self.forced_card_serial = None;
            self.forced_card_id = None;
        }
    }

    fn clear_crimson_heart_debuff(&mut self) {
        if let Some(index) = self.crimson_heart_joker_index.take()
            && let Some(joker) = self.jokers.get_mut(index)
        {
            let perishable_expired =
                joker.stickers.contains(&Sticker::Perishable) && joker.perishable_left == 0;
            if !perishable_expired {
                joker.debuffed = false;
            }
        }
    }

    fn apply_crimson_heart_debuff(&mut self) {
        if !self.boss_active() || self.boss != BossId::FinalHeart || self.jokers.is_empty() {
            return;
        }
        let eligible: Vec<usize> = (0..self.jokers.len())
            .filter(|&i| !self.jokers[i].debuffed || self.jokers.len() < 2)
            .collect();
        self.clear_crimson_heart_debuff();
        let pool = if eligible.is_empty() {
            (0..self.jokers.len()).collect::<Vec<_>>()
        } else {
            eligible
        };
        let chosen = pool[self.rng.below("crimson_heart", pool.len() as u64) as usize];
        self.jokers[chosen].debuffed = true;
        self.crimson_heart_joker_index = Some(chosen);
    }

    fn disable_active_boss(&mut self) {
        if !self.boss_active() {
            return;
        }
        self.boss_disabled_by_joker = true;
        self.jokers_flipped = false;
        self.fish_prepped = false;
        match self.boss {
            BossId::TheWater => {
                self.discards_left += self.boss_discards_sub;
                self.boss_discards_sub = 0;
            }
            BossId::TheNeedle => {
                self.hands_left += self.boss_hands_sub;
                self.boss_hands_sub = 0;
            }
            BossId::TheManacle => {
                self.round_hand_size += 1;
                if let Some(card) = self.deck.draw() {
                    self.hand.push(card);
                    self.sort_hand_cards();
                }
            }
            BossId::Wall => {
                self.target_score = (self.target_score / 2.0).floor();
            }
            BossId::FinalVessel => {
                self.target_score = (self.target_score / 3.0).floor();
            }
            BossId::FinalBell => {
                self.forced_card_serial = None;
                self.forced_card_id = None;
            }
            BossId::Wheel | BossId::House | BossId::Mark | BossId::Fish => {
                self.hidden_card_serials.clear();
                self.hidden_card_ids.clear();
            }
            BossId::FinalHeart => {
                self.clear_crimson_heart_debuff();
            }
            _ => {}
        }
        for hand_index in 0..self.hand.len() {
            let card = self.hand[hand_index];
            self.hand[hand_index].debuffed = self.boss_debuffs_card(card);
        }
        if self.phase == Phase::Playing && self.round_score >= self.target_score {
            self.saved_by_mr_bones = false;
            self.complete_blind();
        }
    }

    fn draw_cards_after_action(&mut self, after_play: bool) {
        self.sync_dynamic_hand_size();
        let mut drawn: Vec<Card> = Vec::new();
        if self.boss_active()
            && self.boss == BossId::Serpent
            && (!self.seen_hands.is_empty() || self.round_discards_used > 0)
        {
            for _ in 0..3 {
                if let Some(mut card) = self.deck.draw() {
                    card.debuffed = self.boss_debuffs_card(card);
                    drawn.push(card);
                    self.hand.push(card);
                } else {
                    break;
                }
            }
        } else {
            while self.hand.len() < self.round_hand_size {
                if let Some(mut card) = self.deck.draw() {
                    card.debuffed = self.boss_debuffs_card(card);
                    drawn.push(card);
                    self.hand.push(card);
                } else {
                    break;
                }
            }
        }
        for card in drawn {
            self.maybe_flip_drawn_card(card);
        }
        self.sort_hand_cards();
        self.fish_prepped = false;
        self.sync_forced_card_for_bell();
        if after_play && self.boss_active() && self.boss == BossId::FinalHeart {
            self.apply_crimson_heart_debuff();
        }
    }

    fn sync_dynamic_hand_size(&mut self) {
        let mut size = self.hand_size as i32;
        if self.phase == Phase::Playing && self.boss_active() && self.boss == BossId::TheManacle {
            size -= 1;
        }
        if self.phase == Phase::Playing {
            size += self.round_juggle_bonus as i32;
        }
        if let Some(divisor) = self
            .challenge
            .as_ref()
            .and_then(|challenge| challenge.custom_value("minus_hand_size_per_X_dollar"))
            .and_then(|value| value.as_i64())
            .filter(|value| *value > 0)
        {
            let delta = i64::from(self.money).div_euclid(divisor) as i32;
            size -= delta;
        }
        self.round_hand_size = size.max(0) as usize;
    }

    fn boss_debuffs_card(&self, card: Card) -> bool {
        if self.challenge_debuffed_serials.contains(&card.serial_id)
            || (self.challenge_debuffed_serials.is_empty()
                && self.challenge_debuffed_card_ids.contains(&card.id()))
        {
            return true;
        }
        if self.blind != BlindKind::Boss || self.boss_disabled() {
            return false;
        }
        let smeared = self.has_smeared();
        match self.boss {
            BossId::Club => card_is_suit(card, Suit::Clubs, smeared),
            BossId::Goad => card_is_suit(card, Suit::Spades, smeared),
            BossId::Window => card_is_suit(card, Suit::Diamonds, smeared),
            BossId::Head => card_is_suit(card, Suit::Hearts, smeared),
            BossId::Plant => self.card_is_face(card),
            BossId::FinalLeaf => !self.joker_sold_this_blind,
            BossId::Pillar => card.played_this_ante,
            _ => false,
        }
    }

    fn compute_retrigger_counts(&self, cards: &[Card], scoring_indices: &[usize]) -> [usize; 5] {
        let mut counts = [1_usize; 5];
        for (index, card) in cards.iter().enumerate() {
            if card.seal == Seal::Red {
                counts[index] += 1;
            }
            for joker_index in 0..self.jokers.len() {
                let Some(target) = resolve_copy_target(&self.jokers, joker_index) else {
                    continue;
                };
                let joker = &self.jokers[target];
                match joker.kind {
                    JokerKind::Hack
                        if card.enhancement != Enhancement::Stone && card.rank.value() <= 5 =>
                    {
                        counts[index] += 1;
                    }
                    JokerKind::SockAndBuskin if self.card_is_face(*card) => {
                        counts[index] += 1;
                    }
                    JokerKind::HangingChad if scoring_indices.first() == Some(&index) => {
                        counts[index] += 2;
                    }
                    JokerKind::Dusk if self.hands_left == 1 => {
                        counts[index] += 1;
                    }
                    JokerKind::Selzer if joker.state > 0 => {
                        counts[index] += 1;
                    }
                    _ => {}
                }
            }
        }
        counts
    }

    fn process_discarded_cards(&mut self, cards: &[Card], is_manual_discard: bool) -> Vec<usize> {
        let smeared = self.has_smeared();
        let discarded_jacks = cards
            .iter()
            .filter(|card| !card.debuffed && card_is_rank(**card, Rank::Jack))
            .count();

        if is_manual_discard && self.round_discards_used == 0 {
            let burnt_copies = (0..self.jokers.len())
                .filter(|&i| {
                    resolve_copy_target(&self.jokers, i)
                        .is_some_and(|t| self.jokers[t].kind == JokerKind::Burnt)
                })
                .count();
            if burnt_copies > 0 {
                let hand = evaluate_with_rules(cards, self.poker_rules())
                    .hand
                    .canonical();
                for _ in 0..burnt_copies {
                    self.hand_levels.level_up(hand);
                }
            }
        }

        let mut destroyed = Vec::new();
        if self.round_discards_used == 0 && cards.len() == 1 {
            let trading_count = self
                .jokers
                .iter()
                .filter(|joker| joker.kind == JokerKind::Trading && !joker.debuffed)
                .count();
            if trading_count > 0 {
                self.money += 3 * trading_count as i32;
                destroyed.push(0);
            }
        }

        let discarded_faces = cards
            .iter()
            .filter(|card| !card.debuffed && self.card_is_face(**card))
            .count();
        if discarded_faces >= 3 {
            let faceless_copies = (0..self.jokers.len())
                .filter(|&i| {
                    resolve_copy_target(&self.jokers, i)
                        .is_some_and(|t| self.jokers[t].kind == JokerKind::Faceless)
                })
                .count();
            self.money += 5 * faceless_copies as i32;
        }

        let mut mail_payout = 0_i32;
        for joker_index in 0..self.jokers.len() {
            let Some(target) = resolve_copy_target(&self.jokers, joker_index) else {
                continue;
            };
            let joker = &self.jokers[target];
            if joker.kind == JokerKind::Mail {
                for card in cards {
                    if !card.debuffed
                        && card.enhancement != Enhancement::Stone
                        && i64::from(card.rank.value()) == joker.state
                    {
                        mail_payout += 5;
                    }
                }
            }
        }
        self.money += mail_payout;

        for joker in &mut self.jokers {
            if joker.kind == JokerKind::Castle && !joker.debuffed {
                let target_suit = Suit::from_index((joker.aux_state.saturating_sub(1)) as u8);
                if let Some(target_suit) = target_suit {
                    for card in cards {
                        if !card.debuffed && card_is_suit(*card, target_suit, smeared) {
                            joker.state += 3;
                        }
                    }
                }
            }
        }

        for card in cards {
            if !card.debuffed
                && card.seal == Seal::Purple
                && self.consumable_slots_used() < self.consumable_slots
            {
                let consumable = Consumable::new(self.random_tarot_with_append("8ba", false));
                self.consumables.push(consumable);
            }
        }

        let mut context = self.joker_context();
        context.discarded_jacks = discarded_jacks;
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::Discard { count: cards.len() },
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        destroyed
    }

    /// 弃掉指定手牌并补牌，消耗一次弃牌机会。
    pub fn discard(&mut self, indices: &[usize]) -> Result<(), RunError> {
        self.require_phase(Phase::Playing)?;
        if self.discards_left == 0 {
            return Err(RunError::NoDiscards);
        }
        let _ = self.validate_selection(indices)?;
        if !self.selection_includes_forced_card(indices) {
            return Err(RunError::InvalidPhase(
                "Cerulean Bell forces a specific card to be selected".to_string(),
            ));
        }
        for hand_index in 0..self.hand.len() {
            let card = self.hand[hand_index];
            self.hand[hand_index].debuffed = self.boss_debuffs_card(card);
        }
        let cards: Vec<Card> = indices.iter().map(|&index| self.hand[index]).collect();
        if let Some(cost) = self
            .challenge
            .as_ref()
            .and_then(|challenge| challenge.custom_value("discard_cost"))
            .and_then(|value| value.as_i64())
        {
            self.money -= cost as i32;
        }
        let destroyed = self.process_discarded_cards(&cards, true);
        self.remove_indices(indices);
        for card in &cards {
            self.clear_card_hidden(card.serial_id);
        }
        for (offset, card) in cards.into_iter().enumerate() {
            if destroyed.contains(&offset) {
                self.on_card_destroyed(card);
            } else {
                self.discard_pile.push(card);
            }
        }
        self.discards_left -= 1;
        self.stats.discards_used += 1;
        self.round_discards_used += 1;
        self.draw_cards_after_action(false);
        if self.hand.is_empty() {
            self.phase = Phase::GameOver;
        }
        Ok(())
    }

    fn compute_round_cashout(&mut self) -> i32 {
        let joker_bonus = joker_round_dollar_bonus(&self.jokers, &self.joker_context());
        let interest = if self.no_interest || self.money < 5 {
            0
        } else {
            let per_five = 1 + self
                .jokers
                .iter()
                .filter(|joker| joker.kind == JokerKind::ToTheMoon && !joker.debuffed)
                .count() as i32;
            per_five * (self.money / 5).min(self.interest_cap / 5)
        };
        let no_extra_hand_money = self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.has_custom("no_extra_hand_money"));
        let remaining = if no_extra_hand_money {
            0
        } else {
            let per_hand = if self.money_per_hand > 0 {
                self.money_per_hand
            } else {
                1
            };
            self.hands_left as i32 * per_hand + self.discards_left as i32 * self.money_per_discard
        };
        let investment = if self.blind == BlindKind::Boss {
            let payout = 25 * self.pending_investment as i32;
            self.pending_investment = 0;
            payout
        } else {
            0
        };
        self.blind_reward() + interest + remaining + investment + joker_bonus
    }

    /// 结算回合奖励、利息、剩余手牌和下一阶段商店生成。
    pub fn continue_run(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::RoundEnd)?;
        let payout = self
            .pending_cashout
            .take()
            .unwrap_or_else(|| self.compute_round_cashout());
        self.money += payout;
        self.saved_by_mr_bones = false;
        self.hands_left = self.base_hands.max(1);
        self.discards_left = self.base_discards;
        self.round_score = 0.0;
        self.target_score = 0.0;
        self.deck.cards.sort_by_key(|card| card.serial_id);
        self.rng
            .shuffle(&format!("cashout{}", self.ante), &mut self.deck.cards);
        self.advance_after_blind(false);
        self.shop = Some(self.generate_shop());
        self.phase = Phase::Shop;
        Ok(())
    }

    /// 结束商店，触发 ShopEnd 效果并进入下一盲注选择。
    pub fn cash_out(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::Shop)?;
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::ShopEnd,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        if let Some(shop) = self.shop.take() {
            for item in &shop.items {
                if let Some(key) = shop_item_used_key(item) {
                    self.refresh_used_joker(key);
                }
            }
        }
        self.phase = Phase::BlindSelect;
        self.prepare_next_round();
        Ok(())
    }

    pub(crate) fn start_round(&mut self) {
        self.phase = Phase::Playing;
        self.round_score = 0.0;
        self.saved_by_mr_bones = false;
        self.pending_cashout = None;
        self.last_blind_was_showdown =
            self.blind == BlindKind::Boss && self.boss.definition().showdown;
        if self.boss_active() && self.boss == BossId::Ox && self.ox_target_hand.is_none() {
            self.ox_target_hand = Some(self.most_played_hand());
        }
        self.joker_sold_this_blind = false;
        self.forced_card_serial = None;
        self.forced_card_id = None;
        self.fish_prepped = false;
        self.jokers_flipped = false;
        self.boss_hands_sub = 0;
        self.boss_discards_sub = 0;
        self.clear_crimson_heart_debuff();
        self.round_discards_used = 0;
        if self.boss_active() && self.boss == BossId::FinalAcorn && !self.jokers.is_empty() {
            self.jokers_flipped = true;
            if self.jokers.len() > 1 {
                for _ in 0..3 {
                    self.rng.shuffle("aajk", &mut self.jokers);
                }
            }
        }
        let juggle_count = if self.juggle_stacks > 0 {
            let n = self.juggle_stacks;
            self.juggle_stacks = 0;
            self.juggle_next_round = false;
            n
        } else if self.juggle_next_round {
            self.juggle_next_round = false;
            1
        } else {
            0
        };
        self.round_juggle_bonus = 3 * juggle_count as usize;
        self.sync_dynamic_hand_size();
        while self.hand.len() > self.round_hand_size {
            if let Some(card) = self.hand.pop() {
                self.discard_pile.push(card);
            }
        }
        let normal_hands = self.base_hands.max(1);
        if self.boss_active() && self.boss == BossId::TheNeedle {
            self.boss_hands_sub = normal_hands.saturating_sub(1);
            self.hands_left = 1;
        } else {
            self.hands_left = normal_hands;
        }
        if self.boss_active() && self.boss == BossId::TheWater {
            self.boss_discards_sub = self.base_discards;
            self.discards_left = 0;
        } else {
            self.discards_left = self.base_discards;
        }
        self.seen_hands.clear();
        self.current_hand_type = None;
        self.first_played_card = None;
        self.target_score = self.compute_target_score();
        self.deck.cards.sort_by_key(|card| card.serial_id);
        self.rng
            .shuffle(&format!("nr{}", self.ante), &mut self.deck.cards);
        self.refill_hand();
        for hand_index in 0..self.hand.len() {
            let card = self.hand[hand_index];
            self.hand[hand_index].debuffed = self.boss_debuffs_card(card);
        }
        self.hidden_card_ids.clear();
        self.hidden_card_serials.clear();
        self.challenge_hidden_serials.clear();
        let initial_hand = self.hand.clone();
        for card in initial_hand {
            self.maybe_flip_drawn_card(card);
        }
        self.sync_forced_card_for_bell();
        if self.boss_active() && self.boss == BossId::FinalHeart {
            self.apply_crimson_heart_debuff();
        }
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::BlindSelected,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        if self.hand.is_empty() {
            self.phase = Phase::GameOver;
        }
    }

    fn blind_reward(&self) -> i32 {
        if self.saved_by_mr_bones {
            return 0;
        }
        let blind_name = match self.blind {
            BlindKind::Small => "Small",
            BlindKind::Big => "Big",
            BlindKind::Boss => "Boss",
        };
        let challenge_no_reward = self.challenge.as_ref().is_some_and(|challenge| {
            challenge.has_custom("no_reward")
                || challenge.rules.custom.iter().any(|rule| {
                    rule.id == "no_reward_specific"
                        && rule.value.as_ref().and_then(|value| value.as_str()) == Some(blind_name)
                })
        });
        if challenge_no_reward {
            0
        } else {
            match self.blind {
                BlindKind::Small => {
                    if self.stake.rules().small_blind_reward {
                        3
                    } else {
                        0
                    }
                }
                BlindKind::Big => 4,
                BlindKind::Boss if self.last_blind_was_showdown => 8,
                BlindKind::Boss => 5,
            }
        }
    }

    fn complete_blind(&mut self) {
        self.stats.blinds_won += 1;
        self.stats.rounds_played += 1;
        self.stats.unused_discards += self.discards_left;
        self.last_blind_was_showdown =
            self.blind == BlindKind::Boss && self.boss.definition().showdown;
        self.jokers_flipped = false;
        self.fish_prepped = false;
        self.forced_card_serial = None;
        self.forced_card_id = None;
        self.hidden_card_serials.clear();
        self.challenge_hidden_serials.clear();
        self.hidden_card_ids.clear();
        if self.blind == BlindKind::Boss {
            self.boss_disabled_by_joker = false;
        }

        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::EndRound,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        self.clear_crimson_heart_debuff();

        if self.blind == BlindKind::Boss {
            let context = self.joker_context();
            let events = trigger_jokers(
                &mut self.jokers,
                JokerHook::BossDefeated,
                &context,
                &mut self.rng,
            );
            self.process_joker_events(events);
        }

        let mut expired_passives: Vec<Joker> = Vec::new();
        for joker in &mut self.jokers {
            if joker.stickers.contains(&Sticker::Rental) {
                self.money -= 3;
            }
            if joker.stickers.contains(&Sticker::Perishable) && !joker.debuffed {
                joker.perishable_left = joker.perishable_left.saturating_sub(1);
                if joker.perishable_left == 0 {
                    joker.debuffed = true;
                    expired_passives.push(joker.clone());
                }
            }
        }
        for joker in &expired_passives {
            self.apply_joker_passive_removal(joker);
        }
        let mime_copies = (0..self.jokers.len())
            .filter(|&i| {
                resolve_copy_target(&self.jokers, i)
                    .is_some_and(|t| self.jokers[t].kind == JokerKind::Mime)
            })
            .count();
        let last_hand = self
            .current_hand_type
            .unwrap_or(PokerHand::HighCard)
            .canonical();
        let hand_snapshot = self.hand.clone();
        for card in &hand_snapshot {
            if card.debuffed {
                continue;
            }
            let reps = 1 + usize::from(card.seal == Seal::Red) + mime_copies;
            if card.enhancement == Enhancement::Gold {
                self.money += 3 * reps as i32;
            }
            if card.seal == Seal::Blue {
                for _ in 0..reps {
                    if self.consumable_slots_used() < self.consumable_slots {
                        let consumable = Consumable::new(ConsumableKind::Planet(last_hand));
                        self.mark_used_joker(consumable.kind.id());
                        self.consumables.push(consumable);
                    }
                }
            }
        }
        let joker_kinds: Vec<(usize, JokerKind, i64)> = self
            .jokers
            .iter()
            .enumerate()
            .map(|(i, j)| (i, j.kind, j.state))
            .collect();
        for (index, kind, state) in joker_kinds {
            if kind == JokerKind::TodoList {
                let next = self.roll_todo_hand(state);
                self.jokers[index].state = next;
            }
        }
        self.round_juggle_bonus = 0;
        if self.blind == BlindKind::Boss && self.double_tag_on_boss {
            self.add_tag(TagKind::Double);
        }
        let cashout = self.compute_round_cashout();
        self.pending_cashout = Some(cashout);
        if self.blind != BlindKind::Boss {
            self.blind_on_deck = match self.blind {
                BlindKind::Small => BlindKind::Big,
                BlindKind::Big => BlindKind::Boss,
                BlindKind::Boss => unreachable!(),
            };
        }
        self.discard_pile.append(&mut self.hand);
        self.hand.clear();
        let mut next_deck = std::mem::take(&mut self.discard_pile);
        next_deck.append(&mut self.deck.cards);
        self.deck.cards = next_deck;
        self.target_score = 0.0;
        if self.blind == BlindKind::Boss {
            if let Some(challenge) = self.challenge.as_ref() {
                if challenge
                    .custom_value("set_eternal_ante")
                    .and_then(|value| value.as_u64())
                    == Some(u64::from(self.ante))
                {
                    for joker in &mut self.jokers {
                        if joker_eternal_compat(joker.kind)
                            && !joker.stickers.contains(&Sticker::Eternal)
                        {
                            joker.stickers.push(Sticker::Eternal);
                        }
                    }
                }
                if challenge
                    .custom_value("set_joker_slots_ante")
                    .and_then(|value| value.as_u64())
                    == Some(u64::from(self.ante))
                {
                    self.joker_slots = 0;
                }
            }
            self.ante += 1;
            self.ox_target_hand = Some(self.most_played_hand());
            if self.vouchers.contains(&VoucherKind::DirectorsCut)
                && !self.vouchers.contains(&VoucherKind::Retcon)
            {
                self.boss_rerolls = 1;
            }
            self.voucher = self.random_voucher();
            self.debuffed_card_ids.clear();
            for card in self
                .deck
                .cards
                .iter_mut()
                .chain(self.discard_pile.iter_mut())
                .chain(self.hand.iter_mut())
            {
                card.played_this_ante = false;
            }
        }
        let reset_jokers: Vec<(usize, JokerKind, i64)> = self
            .jokers
            .iter()
            .enumerate()
            .map(|(i, j)| (i, j.kind, j.state))
            .collect();
        for (index, kind, state) in reset_jokers {
            match kind {
                JokerKind::Idol => {
                    let next = self.roll_idol_card();
                    self.jokers[index].state = next;
                }
                JokerKind::Mail => {
                    let next = self.roll_mail_rank();
                    self.jokers[index].state = next;
                }
                JokerKind::Ancient => {
                    let next = self.roll_ancient_suit(state);
                    self.jokers[index].state = next;
                }
                JokerKind::Castle => {
                    let next = self.roll_castle_suit();
                    self.jokers[index].aux_state = next;
                }
                _ => {}
            }
        }
        if self.blind == BlindKind::Boss && !self.endless && self.ante > WIN_ANTE {
            self.phase = Phase::Win;
            return;
        }
        self.phase = Phase::RoundEnd;
    }

    fn advance_after_blind(&mut self, prepare_next: bool) {
        if self.blind == BlindKind::Boss {
            self.blind = BlindKind::Small;
            self.blind_on_deck = BlindKind::Small;
            self.blind_ante = self.ante;
            let challenge = self.challenge.clone();
            self.boss = Self::random_boss(
                &mut self.rng,
                self.ante,
                challenge.as_ref(),
                &mut self.bosses_used,
            );
            self.small_tag = Some(self.random_tag());
            self.big_tag = Some(self.random_tag());
        } else {
            self.blind = self.blind_on_deck;
        }
        self.stats.highest_ante = self.stats.highest_ante.max(self.ante);
        self.phase = Phase::BlindSelect;
        if prepare_next {
            self.prepare_next_round();
        }
    }

    fn prepare_next_round(&mut self) {
        self.deck.cards.append(&mut self.discard_pile);
        self.deck.cards.append(&mut self.hand);
        self.hand.clear();
        self.round_hand_size = self.hand_size;
    }

    fn flint_base_values(chips: i64, mult: i64) -> (i64, i64) {
        (
            (chips as f64 * 0.5 + 0.5).floor() as i64,
            (mult as f64 * 0.5 + 0.5).floor().max(1.0) as i64,
        )
    }

    fn compute_target_score(&self) -> f64 {
        let base = Self::ante_base_chips(self.blind_ante, self.stake.rules().score_scaling_tier);
        let blind_multiplier = match self.blind {
            BlindKind::Small => 1.0,
            BlindKind::Big => 1.5,
            BlindKind::Boss if self.boss_disabled() => 2.0,
            BlindKind::Boss => self.boss.target_multiplier() as f64,
        };
        let scaling = f64::from(self.ante_scaling_bp) / 10_000.0;
        let value = base * blind_multiplier * scaling;
        if value.is_finite() {
            value.floor()
        } else {
            f64::INFINITY
        }
    }

    fn ante_base_chips(ante: u32, scaling_tier: u8) -> f64 {
        if ante == 0 {
            return 100.0;
        }
        let amounts = match scaling_tier {
            0 => [
                300.0, 800.0, 2_000.0, 5_000.0, 11_000.0, 20_000.0, 35_000.0, 50_000.0,
            ],
            1 => [
                300.0, 900.0, 2_600.0, 8_000.0, 20_000.0, 36_000.0, 60_000.0, 100_000.0,
            ],
            _ => [
                300.0, 1_000.0, 3_200.0, 9_000.0, 25_000.0, 60_000.0, 110_000.0, 200_000.0,
            ],
        };
        if ante <= 8 {
            return amounts[(ante - 1) as usize];
        }
        let a = amounts[7];
        let c = (ante - 8) as f64;
        let d = 1.0 + 0.2 * c;
        let amount = (a * (1.6_f64 + (0.75_f64 * c).powf(d)).powf(c)).floor();
        if !amount.is_finite() {
            return f64::INFINITY;
        }
        let modulus = 10_f64.powf(amount.log10().floor() - 1.0);
        if !modulus.is_finite() || modulus <= 0.0 {
            return amount;
        }
        amount - amount % modulus
    }

    fn random_boss(
        rng: &mut RunRng,
        ante: u32,
        challenge: Option<&ChallengeDefinition>,
        bosses_used: &mut BTreeMap<BossId, u32>,
    ) -> BossId {
        let effective_ante = ante.max(1);
        let showdown = ante >= 2 && ante.is_multiple_of(WIN_ANTE);
        let mut pool: Vec<BossId> = BossId::ALL
            .into_iter()
            .filter(|boss| {
                if challenge.is_some_and(|challenge| challenge.bans_blind(boss.id())) {
                    return false;
                }
                let definition = boss.definition();
                if showdown {
                    definition.showdown
                } else {
                    !definition.showdown && effective_ante >= u32::from(definition.min_ante)
                }
            })
            .collect();
        if pool.is_empty() {
            pool = BossId::ALL
                .into_iter()
                .filter(|boss| {
                    !challenge.is_some_and(|challenge| challenge.bans_blind(boss.id()))
                        && boss.definition().showdown == showdown
                })
                .collect();
        }
        if pool.is_empty() {
            pool = BossId::ALL
                .into_iter()
                .filter(|boss| !challenge.is_some_and(|challenge| challenge.bans_blind(boss.id())))
                .collect();
        }
        if pool.is_empty() {
            return BossId::Hook;
        }
        pool.sort_by_key(|boss| boss.id());
        let min_use = pool
            .iter()
            .map(|boss| bosses_used.get(boss).copied().unwrap_or(0))
            .min()
            .unwrap_or(0);
        pool.retain(|boss| bosses_used.get(boss).copied().unwrap_or(0) == min_use);
        let boss = pool[rng.below("boss", pool.len() as u64) as usize];
        *bosses_used.entry(boss).or_default() += 1;
        boss
    }

    fn random_tag(&mut self) -> TagKind {
        let mut tags: Vec<TagKind> = TagKind::ALL.into_iter().collect();
        tags.sort_by_key(|tag| tag.order());
        let challenge = self.challenge.clone();
        let pool: Vec<Option<TagKind>> = tags
            .into_iter()
            .map(|tag| {
                let available = self.ante >= u32::from(tag.definition().min_ante)
                    && !challenge
                        .as_ref()
                        .is_some_and(|challenge| challenge.bans_tag(tag.id()));
                available.then_some(tag)
            })
            .collect();
        self.pick_available(&pool, &format!("Tag{}", self.ante), TagKind::Handy)
    }

    pub(crate) fn apply_tag(&mut self, tag: TagKind) {
        match tag {
            TagKind::Uncommon
            | TagKind::Rare
            | TagKind::Negative
            | TagKind::Foil
            | TagKind::Holo
            | TagKind::Polychrome
            | TagKind::Voucher => self.pending_tags.push(tag),
            TagKind::Investment => self.pending_investment += 1,
            TagKind::Boss => {
                let challenge = self.challenge.clone();
                self.boss = Self::random_boss(
                    &mut self.rng,
                    self.ante,
                    challenge.as_ref(),
                    &mut self.bosses_used,
                );
            }
            TagKind::Standard => self.enqueue_tag_pack(BoosterKind::StandardMega),
            TagKind::Charm => self.enqueue_tag_pack(BoosterKind::ArcanaMega),
            TagKind::Meteor => self.enqueue_tag_pack(BoosterKind::CelestialMega),
            TagKind::Buffoon => self.enqueue_tag_pack(BoosterKind::BuffoonMega),
            TagKind::Ethereal => self.enqueue_tag_pack(BoosterKind::SpectralNormal),
            TagKind::Handy => self.money += self.stats.hands_played as i32,
            TagKind::Garbage => self.money += self.stats.unused_discards as i32,
            TagKind::Coupon => {
                self.coupon_stacks = self.coupon_stacks.saturating_add(1);
                self.coupon_next_shop = true;
            }
            TagKind::Double => {
                self.double_tags = self.double_tags.saturating_add(1);
                self.double_tag_next = true;
            }
            TagKind::Juggle => {
                self.juggle_stacks = self.juggle_stacks.saturating_add(1);
                self.juggle_next_round = true;
            }
            TagKind::DSix => {
                self.d6_stacks = self.d6_stacks.saturating_add(1);
                self.d6_next_shop = true;
            }
            TagKind::TopUp => {
                for _ in 0..2 {
                    if self.jokers.len() >= self.joker_slots {
                        break;
                    }
                    let kind = self.random_joker_with_append(Some("top"), Some(0.0), false);
                    let mut joker = Joker::new(kind);
                    if let Some(edition) = self.poll_edition(&format!("editop{}", self.ante)) {
                        joker.edition = edition;
                    }
                    self.add_joker(joker);
                }
            }
            TagKind::Skip => self.money += self.stats.skips as i32 * 5,
            TagKind::Orbital => {
                let hand = self.random_orbital_hand();
                for _ in 0..3 {
                    self.hand_levels.level_up(hand);
                }
            }
            TagKind::Economy => self.money += self.money.clamp(0, 40),
        }
    }

    fn enqueue_tag_pack(&mut self, kind: BoosterKind) {
        if self.pack.is_none() {
            self.pack = Some(self.generate_pack(kind));
        } else {
            self.queued_packs.push(kind);
        }
    }

    fn require_phase(&self, expected: Phase) -> Result<(), RunError> {
        if self.phase == expected {
            Ok(())
        } else {
            Err(RunError::InvalidPhase(format!("{expected:?}")))
        }
    }

    fn validate_selection(&self, indices: &[usize]) -> Result<Vec<Card>, RunError> {
        if indices.is_empty() {
            return Err(RunError::EmptySelection);
        }
        if indices.len() > 5 {
            return Err(RunError::TooManyCards);
        }
        let mut sorted = indices.to_vec();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(RunError::DuplicateIndex);
        }
        for index in indices {
            if *index >= self.hand.len() {
                return Err(RunError::IndexOutOfRange(*index));
            }
        }
        Ok(indices.iter().map(|index| self.hand[*index]).collect())
    }

    fn remove_indices(&mut self, indices: &[usize]) {
        let mut sorted = indices.to_vec();
        sorted.sort_unstable_by_key(|index| std::cmp::Reverse(*index));
        for index in sorted {
            self.hand.remove(index);
        }
    }

    fn card_nominal(card: &Card) -> f64 {
        let rank = match card.rank {
            Rank::Ace => 11.0,
            Rank::Ten | Rank::Jack | Rank::Queen | Rank::King => 10.0,
            other => f64::from(other.value()),
        };
        let suit = match card.suit {
            Suit::Diamonds => 0.01,
            Suit::Clubs => 0.02,
            Suit::Hearts => 0.03,
            Suit::Spades => 0.04,
        };
        let face = match card.rank {
            Rank::Jack => 0.1,
            Rank::Queen => 0.2,
            Rank::King => 0.3,
            Rank::Ace => 0.4,
            _ => 0.0,
        };
        let unique = 1.0 - f64::from(card.serial_id) / 1_603_301.0;
        let nominal = rank + suit + suit * 0.0001 + face + unique * 0.000001;
        if card.enhancement == Enhancement::Stone {
            -1000.0 * nominal
        } else {
            nominal
        }
    }

    fn card_suit_nominal(card: Card) -> f64 {
        let rank = match card.rank {
            Rank::Ace => 11.0,
            Rank::Ten | Rank::Jack | Rank::Queen | Rank::King => 10.0,
            other => f64::from(other.value()),
        };
        let suit = match card.suit {
            Suit::Diamonds => 1.0,
            Suit::Clubs => 2.0,
            Suit::Hearts => 3.0,
            Suit::Spades => 4.0,
        };
        let face = match card.rank {
            Rank::Jack => 0.1,
            Rank::Queen => 0.2,
            Rank::King => 0.3,
            Rank::Ace => 0.4,
            _ => 0.0,
        };
        let unique = 1.0 - f64::from(card.serial_id) / 1_603_301.0;
        let nominal = suit * 1000.0 + rank + face + unique * 0.000001;
        if card.enhancement == Enhancement::Stone {
            -1000.0 * nominal
        } else {
            nominal
        }
    }

    fn sort_hand_cards(&mut self) {
        if self.sort_by_suit {
            self.hand.sort_by(|left, right| {
                Self::card_suit_nominal(*right).total_cmp(&Self::card_suit_nominal(*left))
            });
        } else {
            self.hand.sort_by(|left, right| {
                Self::card_nominal(right).total_cmp(&Self::card_nominal(left))
            });
        }
    }

    fn refill_hand(&mut self) {
        while self.hand.len() < self.round_hand_size {
            if let Some(card) = self.deck.draw() {
                self.hand.push(card);
            } else {
                break;
            }
        }
        self.sort_hand_cards();
    }
}

impl RunState {
    fn pick_available<T: Copy>(&mut self, pool: &[Option<T>], key: &str, fallback: T) -> T {
        if pool.is_empty() || !pool.iter().any(Option::is_some) {
            let _ = self.rng.below(key, 1);
            return fallback;
        }
        let mut attempt = 1;
        loop {
            let poll_key = if attempt == 1 {
                key.to_string()
            } else {
                format!("{key}_resample{attempt}")
            };
            if let Some(Some(value)) =
                pool.get(self.rng.below(&poll_key, pool.len() as u64) as usize)
            {
                return *value;
            }
            attempt += 1;
        }
    }

    fn showman_active(&self) -> bool {
        self.jokers
            .iter()
            .any(|joker| joker.kind == JokerKind::RingMaster && !joker.debuffed)
    }

    fn mark_used_joker(&mut self, id: &str) {
        if !self.used_jokers.iter().any(|used| used == id) {
            self.used_jokers.push(id.to_string());
        }
    }

    fn used_joker(&self, id: &str) -> bool {
        self.used_jokers.iter().any(|used| used == id)
    }

    fn sync_used_jokers_with_inventory(&mut self) {
        let ids: Vec<String> = self
            .jokers
            .iter()
            .map(|joker| joker.kind.id().to_string())
            .chain(
                self.consumables
                    .iter()
                    .map(|consumable| consumable.kind.id().to_string()),
            )
            .collect();
        for id in ids {
            self.mark_used_joker(&id);
        }
    }

    fn refresh_used_joker(&mut self, id: &str) {
        if !self.jokers.iter().any(|joker| joker.kind.id() == id)
            && !self
                .consumables
                .iter()
                .any(|consumable| consumable.kind.id() == id)
        {
            self.used_jokers.retain(|used| used != id);
        }
    }

    fn random_joker_with_append(
        &mut self,
        append: Option<&str>,
        rarity_override: Option<f64>,
        legendary: bool,
    ) -> JokerKind {
        let append = append.unwrap_or("");
        let rarity = if legendary {
            Rarity::Legendary
        } else if let Some(rarity) = rarity_override {
            if rarity > 0.95 {
                Rarity::Rare
            } else if rarity > 0.7 {
                Rarity::Uncommon
            } else {
                Rarity::Common
            }
        } else {
            let roll = self.rng.random(&format!("rarity{}{append}", self.ante));
            if roll > 0.95 {
                Rarity::Rare
            } else if roll > 0.7 {
                Rarity::Uncommon
            } else {
                Rarity::Common
            }
        };
        let number = match rarity {
            Rarity::Common => 1,
            Rarity::Uncommon => 2,
            Rarity::Rare => 3,
            Rarity::Legendary => 4,
        };
        let mut kinds: Vec<JokerKind> = JokerKind::ALL
            .into_iter()
            .filter(|kind| kind.rarity() == rarity)
            .collect();
        kinds.sort_by_key(|kind| kind.order());
        let showman = self.showman_active();
        let challenge = self.challenge.clone();
        let has_enhancement = |target: Enhancement| -> bool {
            self.deck
                .cards
                .iter()
                .chain(self.discard_pile.iter())
                .chain(self.hand.iter())
                .any(|card| card.enhancement == target)
        };
        let has_steel = has_enhancement(Enhancement::Steel);
        let has_stone = has_enhancement(Enhancement::Stone);
        let has_lucky = has_enhancement(Enhancement::Lucky);
        let has_gold = has_enhancement(Enhancement::Gold);
        let has_glass = has_enhancement(Enhancement::Glass);
        let gros_michel_extinct = self.gros_michel_extinct;
        let pool: Vec<Option<JokerKind>> = kinds
            .into_iter()
            .map(|kind| {
                let banned = challenge
                    .as_ref()
                    .is_some_and(|challenge| challenge.bans_card(kind.id()));
                let used = !showman && self.used_joker(kind.id());
                let gated = match kind {
                    JokerKind::SteelJoker => !has_steel,
                    JokerKind::Stone => !has_stone,
                    JokerKind::LuckyCat => !has_lucky,
                    JokerKind::Ticket => !has_gold,
                    JokerKind::Glass => !has_glass,
                    JokerKind::GrosMichel => gros_michel_extinct,
                    JokerKind::Cavendish => !gros_michel_extinct,
                    _ => false,
                };
                (!banned && !used && !gated).then_some(kind)
            })
            .collect();
        let key = if legendary {
            "Joker4".to_string()
        } else {
            format!("Joker{number}{append}{}", self.ante)
        };
        let kind = self.pick_available(&pool, &key, JokerKind::Joker);
        self.mark_used_joker(kind.id());
        kind
    }

    fn consumable_available_for_soul(&self, id: &str) -> bool {
        let banned = self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.bans_card(id));
        let used = !self.showman_active() && self.used_joker(id);
        !banned && !used
    }

    fn random_planet_with_append(&mut self, append: &str, soulable: bool) -> ConsumableKind {
        if soulable
            && self.consumable_available_for_soul("c_black_hole")
            && self.rng.random(&format!("soul_Planet{}", self.ante)) > 0.997
        {
            let kind = ConsumableKind::Spectral(SpectralKind::BlackHole);
            self.mark_used_joker(kind.id());
            return kind;
        }
        let hands = [
            PokerHand::Pair,
            PokerHand::ThreeOfAKind,
            PokerHand::FullHouse,
            PokerHand::FourOfAKind,
            PokerHand::Flush,
            PokerHand::Straight,
            PokerHand::TwoPair,
            PokerHand::StraightFlush,
            PokerHand::HighCard,
            PokerHand::FiveOfAKind,
            PokerHand::FlushHouse,
            PokerHand::FlushFive,
        ];
        let showman = self.showman_active();
        let pool: Vec<Option<PokerHand>> = hands
            .into_iter()
            .map(|hand| {
                let used = !showman && self.used_joker(ConsumableKind::Planet(hand).id());
                let softlocked = matches!(
                    hand,
                    PokerHand::FiveOfAKind | PokerHand::FlushHouse | PokerHand::FlushFive
                ) && self.hand_play_counts[hand.index() as usize] == 0;
                (!used && !softlocked).then_some(hand)
            })
            .collect();
        let kind = ConsumableKind::Planet(self.pick_available(
            &pool,
            &format!("Planet{append}{}", self.ante),
            PokerHand::HighCard,
        ));
        self.mark_used_joker(kind.id());
        kind
    }

    fn random_hand(&mut self) -> PokerHand {
        match self.random_planet_with_append("", false) {
            ConsumableKind::Planet(hand) => hand,
            _ => unreachable!(),
        }
    }

    fn random_orbital_hand(&mut self) -> PokerHand {
        let all_hands = [
            PokerHand::HighCard,
            PokerHand::Pair,
            PokerHand::TwoPair,
            PokerHand::ThreeOfAKind,
            PokerHand::Straight,
            PokerHand::Flush,
            PokerHand::FullHouse,
            PokerHand::FourOfAKind,
            PokerHand::StraightFlush,
            PokerHand::FiveOfAKind,
            PokerHand::FlushHouse,
            PokerHand::FlushFive,
        ];
        let visible: Vec<PokerHand> = all_hands
            .into_iter()
            .filter(|hand| self.visible_hands.contains(hand))
            .collect();
        let pool = if visible.is_empty() {
            all_hands.as_slice()
        } else {
            visible.as_slice()
        };
        pool[self.rng.below("orbital", pool.len() as u64) as usize]
    }

    fn random_tarot_with_append(&mut self, append: &str, soulable: bool) -> ConsumableKind {
        if soulable
            && self.consumable_available_for_soul("c_soul")
            && self.rng.random(&format!("soul_Tarot{}", self.ante)) > 0.997
        {
            let kind = ConsumableKind::Spectral(SpectralKind::Soul);
            self.mark_used_joker(kind.id());
            return kind;
        }
        let mut kinds: Vec<TarotKind> = TarotKind::ALL.into_iter().collect();
        kinds.sort_by_key(|kind| kind.order());
        let showman = self.showman_active();
        let challenge = self.challenge.clone();
        let pool: Vec<Option<TarotKind>> = kinds
            .into_iter()
            .map(|kind| {
                let banned = challenge
                    .as_ref()
                    .is_some_and(|challenge| challenge.bans_card(kind.id()));
                let used = !showman && self.used_joker(ConsumableKind::Tarot(kind).id());
                (!banned && !used).then_some(kind)
            })
            .collect();
        let kind = ConsumableKind::Tarot(self.pick_available(
            &pool,
            &format!("Tarot{append}{}", self.ante),
            TarotKind::Strength,
        ));
        self.mark_used_joker(kind.id());
        kind
    }

    fn random_spectral_with_append(&mut self, append: &str, soulable: bool) -> ConsumableKind {
        if soulable {
            if self.consumable_available_for_soul("c_soul")
                && self.rng.random(&format!("soul_Spectral{}", self.ante)) > 0.997
            {
                let kind = ConsumableKind::Spectral(SpectralKind::Soul);
                self.mark_used_joker(kind.id());
                return kind;
            }
            if self.consumable_available_for_soul("c_black_hole")
                && self.rng.random(&format!("soul_Spectral{}", self.ante)) > 0.997
            {
                let kind = ConsumableKind::Spectral(SpectralKind::BlackHole);
                self.mark_used_joker(kind.id());
                return kind;
            }
        }
        let mut kinds: Vec<SpectralKind> = SpectralKind::ALL.into_iter().collect();
        kinds.sort_by_key(|kind| kind.order());
        let showman = self.showman_active();
        let challenge = self.challenge.clone();
        let pool: Vec<Option<SpectralKind>> = kinds
            .into_iter()
            .map(|kind| {
                let banned = challenge
                    .as_ref()
                    .is_some_and(|challenge| challenge.bans_card(kind.id()));
                let soul_only = matches!(kind, SpectralKind::Soul | SpectralKind::BlackHole);
                let used = !showman && self.used_joker(ConsumableKind::Spectral(kind).id());
                (!banned && !soul_only && !used).then_some(kind)
            })
            .collect();
        let kind = ConsumableKind::Spectral(self.pick_available(
            &pool,
            &format!("Spectral{append}{}", self.ante),
            SpectralKind::Incantation,
        ));
        self.mark_used_joker(kind.id());
        kind
    }

    fn random_booster(&mut self) -> BoosterKind {
        let kinds: Vec<BoosterKind> = BoosterKind::ALL.into_iter().collect();
        let challenge = self.challenge.clone();
        let pool: Vec<(BoosterKind, f64)> = kinds
            .into_iter()
            .filter(|kind| {
                !challenge
                    .as_ref()
                    .is_some_and(|challenge| challenge.bans_card(kind.id()))
            })
            .map(|kind| (kind, kind.weight()))
            .collect();
        let total: f64 = pool.iter().map(|(_, weight)| weight).sum();
        let poll = self.rng.random(&format!("shop_pack{}", self.ante)) * total;
        let mut cumulative = 0.0;
        let mut selected = BoosterKind::ArcanaNormal;
        for (kind, weight) in pool {
            cumulative += weight;
            if poll <= cumulative {
                selected = kind;
                break;
            }
        }
        self.mark_used_joker(selected.id());
        selected
    }

    fn voucher_available(&self, voucher: VoucherKind) -> bool {
        let requirement = match voucher {
            VoucherKind::OverstockPlus => Some(VoucherKind::OverstockNorm),
            VoucherKind::Liquidation => Some(VoucherKind::ClearanceSale),
            VoucherKind::GlowUp => Some(VoucherKind::Hone),
            VoucherKind::RerollGlut => Some(VoucherKind::RerollSurplus),
            VoucherKind::OmenGlobe => Some(VoucherKind::CrystalBall),
            VoucherKind::Observatory => Some(VoucherKind::Telescope),
            VoucherKind::MoneyTree => Some(VoucherKind::SeedMoney),
            VoucherKind::NachoTong => Some(VoucherKind::Grabber),
            VoucherKind::Recyclomancy => Some(VoucherKind::Wasteful),
            VoucherKind::TarotTycoon => Some(VoucherKind::TarotMerchant),
            VoucherKind::PlanetTycoon => Some(VoucherKind::PlanetMerchant),
            VoucherKind::Antimatter => Some(VoucherKind::Blank),
            VoucherKind::Illusion => Some(VoucherKind::MagicTrick),
            VoucherKind::Petroglyph => Some(VoucherKind::Hieroglyph),
            VoucherKind::Retcon => Some(VoucherKind::DirectorsCut),
            VoucherKind::Palette => Some(VoucherKind::PaintBrush),
            _ => None,
        };
        requirement.is_none_or(|required| self.vouchers.contains(&required))
    }

    fn random_voucher_with_key(&mut self, key: &str, tier_one_only: bool) -> Option<VoucherKind> {
        let vouchers: Vec<VoucherKind> = VoucherKind::ALL.into_iter().collect();
        let challenge = self.challenge.clone();
        let pool: Vec<Option<VoucherKind>> = vouchers
            .into_iter()
            .map(|voucher| {
                let available = !self.vouchers.contains(&voucher)
                    && self.voucher_available(voucher)
                    && (!self.used_joker(voucher.id()) || self.showman_active())
                    && (!tier_one_only || voucher.cost() == 10)
                    && !challenge
                        .as_ref()
                        .is_some_and(|challenge| challenge.bans_card(voucher.id()));
                available.then_some(voucher)
            })
            .collect();
        if pool.iter().any(Option::is_some) {
            Some(self.pick_available(&pool, key, VoucherKind::Blank))
        } else {
            None
        }
    }

    fn random_voucher(&mut self) -> Option<VoucherKind> {
        self.random_voucher_with_key(&format!("Voucher{}", self.ante), false)
    }

    fn discounted_cost_with_extra(&self, base_cost: i32, extra_cost: i32) -> i32 {
        let discount_factor = f64::from(self.shop_discount_bp) / 10_000.0;
        ((f64::from(base_cost + extra_cost + self.inflation) + 0.5) * discount_factor)
            .floor()
            .max(1.0) as i32
    }

    fn discounted_cost(&self, cost: i32) -> i32 {
        self.discounted_cost_with_extra(cost, 0)
    }

    fn compute_shop_item_cost(&self, kind: &ShopItemKind, couponed: bool) -> i32 {
        if couponed {
            return 0;
        }
        let astronomer = self
            .jokers
            .iter()
            .any(|joker| joker.kind == JokerKind::Astronomer && !joker.debuffed);
        match kind {
            ShopItemKind::Joker(joker) => {
                if joker.stickers.contains(&Sticker::Rental) {
                    1
                } else {
                    self.discounted_cost_with_extra(joker.kind.cost(), joker.edition.extra_cost())
                }
            }
            ShopItemKind::Consumable(consumable) => {
                if astronomer && matches!(consumable.kind, ConsumableKind::Planet(_)) {
                    0
                } else {
                    self.discounted_cost_with_extra(
                        consumable.kind.cost(),
                        consumable.edition.extra_cost(),
                    )
                }
            }
            ShopItemKind::Card(card) => {
                self.discounted_cost_with_extra(1, card.edition.extra_cost())
            }
            ShopItemKind::Pack(pack_kind) => {
                if astronomer
                    && matches!(
                        pack_kind,
                        BoosterKind::CelestialNormal
                            | BoosterKind::CelestialJumbo
                            | BoosterKind::CelestialMega
                    )
                {
                    0
                } else {
                    self.discounted_cost(pack_kind.cost())
                }
            }
            ShopItemKind::Voucher(voucher) => self.discounted_cost(voucher.cost()),
        }
    }

    fn reprice_shop(&mut self) {
        let Some(shop) = self.shop.as_ref() else {
            return;
        };
        let new_costs: Vec<i32> = shop
            .items
            .iter()
            .map(|item| self.compute_shop_item_cost(&item.kind, item.couponed))
            .collect();
        if let Some(shop) = self.shop.as_mut() {
            for (item, cost) in shop.items.iter_mut().zip(new_costs) {
                item.cost = cost;
            }
        }
    }

    fn poll_edition_with_options(
        &mut self,
        key: &str,
        modifier: f64,
        no_negative: bool,
    ) -> Option<Edition> {
        let roll = self.rng.random(key);
        if !no_negative && roll > 1.0 - 0.003 * modifier {
            Some(Edition::Negative)
        } else if roll > 1.0 - 0.006 * f64::from(self.edition_rate) * modifier {
            Some(Edition::Polychrome)
        } else if roll > 1.0 - 0.02 * f64::from(self.edition_rate) * modifier {
            Some(Edition::Holographic)
        } else if roll > 1.0 - 0.04 * f64::from(self.edition_rate) * modifier {
            Some(Edition::Foil)
        } else {
            None
        }
    }

    fn poll_edition(&mut self, key: &str) -> Option<Edition> {
        self.poll_edition_with_options(key, 1.0, false)
    }

    fn poll_guaranteed_edition(&mut self, key: &str, no_negative: bool) -> Option<Edition> {
        let roll = self.rng.random(key);
        if !no_negative && roll > 1.0 - 0.003 * 25.0 {
            Some(Edition::Negative)
        } else if roll > 1.0 - 0.006 * 25.0 {
            Some(Edition::Polychrome)
        } else if roll > 1.0 - 0.02 * 25.0 {
            Some(Edition::Holographic)
        } else if roll > 0.0 {
            Some(Edition::Foil)
        } else {
            None
        }
    }

    fn random_shop_main_kind(&mut self) -> ShopItemKind {
        let joker_weight = (self.joker_rate * 100.0) as u64;
        let tarot_weight = (self.tarot_rate * 100.0) as u64;
        let planet_weight = (self.planet_rate * 100.0) as u64;
        let card_weight = (self.playing_card_rate * 100.0) as u64;
        let spectral_weight = (self.spectral_rate * 100.0) as u64;
        let total = joker_weight + tarot_weight + planet_weight + card_weight + spectral_weight;
        let key = format!("cdt{}", self.ante);
        let roll = self.rng.below(&key, total.max(1));
        if roll < joker_weight {
            ShopItemKind::Joker(self.random_shop_joker())
        } else if roll < joker_weight + tarot_weight {
            ShopItemKind::Consumable(Consumable::new(self.random_tarot_with_append("sho", false)))
        } else if roll < joker_weight + tarot_weight + planet_weight {
            ShopItemKind::Consumable(Consumable::new(
                self.random_planet_with_append("sho", false),
            ))
        } else if roll < joker_weight + tarot_weight + planet_weight + card_weight {
            ShopItemKind::Card(self.random_shop_card())
        } else {
            ShopItemKind::Consumable(Consumable::new(
                self.random_spectral_with_append("sho", false),
            ))
        }
    }

    fn joker_from_tag(&mut self, tag: TagKind) -> Joker {
        let append = if tag == TagKind::Rare { "rta" } else { "uta" };
        let override_roll = if tag == TagKind::Rare { 1.0 } else { 0.9 };
        let kind = self.random_joker_with_append(Some(append), Some(override_roll), false);
        let mut joker = Joker::new(kind);
        self.initialize_joker(&mut joker);
        self.apply_stake_stickers(&mut joker, false);
        if let Some(edition) = self.poll_edition(&format!("edi{append}{}", self.ante)) {
            joker.edition = edition;
        }
        joker
    }

    fn edition_from_tag(tag: TagKind) -> Edition {
        match tag {
            TagKind::Negative => Edition::Negative,
            TagKind::Foil => Edition::Foil,
            TagKind::Holo => Edition::Holographic,
            TagKind::Polychrome => Edition::Polychrome,
            _ => Edition::None,
        }
    }

    fn generate_shop_main_items(&mut self) -> Vec<ShopItem> {
        let mut items = Vec::with_capacity(self.shop_slots);
        let mut pending = std::mem::take(&mut self.pending_tags);
        for _ in 0..self.shop_slots {
            let forced_index = pending
                .iter()
                .position(|tag| matches!(tag, TagKind::Uncommon | TagKind::Rare));
            let forced = forced_index.is_some();
            let mut candidate = if let Some(pos) = forced_index {
                let tag = pending.remove(pos);
                ShopItemKind::Joker(self.joker_from_tag(tag))
            } else {
                self.random_shop_main_kind()
            };
            let mut tagged_edition = false;
            if let ShopItemKind::Joker(joker) = &mut candidate
                && joker.edition == Edition::None
                && let Some(index) = pending.iter().position(|tag| {
                    matches!(
                        tag,
                        TagKind::Negative | TagKind::Foil | TagKind::Holo | TagKind::Polychrome
                    )
                })
            {
                let tag = pending.remove(index);
                joker.edition = Self::edition_from_tag(tag);
                tagged_edition = true;
            }
            let couponed = forced || tagged_edition;
            let cost = self.compute_shop_item_cost(&candidate, couponed);
            items.push(ShopItem {
                kind: candidate,
                cost,
                couponed,
            });
        }
        for tag in pending {
            if matches!(
                tag,
                TagKind::Uncommon
                    | TagKind::Rare
                    | TagKind::Negative
                    | TagKind::Foil
                    | TagKind::Holo
                    | TagKind::Polychrome
                    | TagKind::Voucher
            ) {
                self.pending_tags.push(tag);
            }
        }
        items
    }

    pub(crate) fn generate_shop(&mut self) -> ShopState {
        let mut items = self.generate_shop_main_items();
        let mut reroll_cost = self.base_reroll_cost;
        let buffoon_banned = self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.bans_card(BoosterKind::BuffoonNormal.id()));
        for _ in 0..2 {
            let kind = if self.first_shop_buffoon || buffoon_banned {
                self.first_shop_buffoon = true;
                self.random_booster()
            } else {
                self.first_shop_buffoon = true;
                BoosterKind::BuffoonNormal
            };
            self.mark_used_joker(kind.id());
            let item_kind = ShopItemKind::Pack(kind);
            let cost = self.compute_shop_item_cost(&item_kind, false);
            items.push(ShopItem {
                kind: item_kind,
                cost,
                couponed: false,
            });
        }
        if let Some(voucher) = self.voucher {
            let item_kind = ShopItemKind::Voucher(voucher);
            let cost = self.compute_shop_item_cost(&item_kind, false);
            items.push(ShopItem {
                kind: item_kind,
                cost,
                couponed: false,
            });
            self.mark_used_joker(voucher.id());
        }
        let pending = std::mem::take(&mut self.pending_tags);
        for tag in pending {
            if tag == TagKind::Voucher {
                if let Some(voucher) = self.random_voucher_with_key("Voucher_fromtag", false) {
                    let item_kind = ShopItemKind::Voucher(voucher);
                    let cost = self.compute_shop_item_cost(&item_kind, false);
                    items.push(ShopItem {
                        kind: item_kind,
                        cost,
                        couponed: false,
                    });
                    self.mark_used_joker(voucher.id());
                }
            } else if matches!(
                tag,
                TagKind::Uncommon
                    | TagKind::Rare
                    | TagKind::Negative
                    | TagKind::Foil
                    | TagKind::Holo
                    | TagKind::Polychrome
            ) {
                self.pending_tags.push(tag);
            }
        }

        if self.d6_stacks > 0 || self.d6_next_shop {
            reroll_cost = 0;
            self.d6_stacks = self.d6_stacks.saturating_sub(1);
            self.d6_next_shop = self.d6_stacks > 0;
        }
        if self.coupon_stacks > 0 || self.coupon_next_shop {
            for item in &mut items {
                if !matches!(item.kind, ShopItemKind::Voucher(_)) {
                    item.cost = 0;
                    item.couponed = true;
                }
            }
            self.coupon_stacks = self.coupon_stacks.saturating_sub(1);
            self.coupon_next_shop = self.coupon_stacks > 0;
        }

        let free_rerolls = self
            .jokers
            .iter()
            .filter(|joker| joker.kind == JokerKind::Chaos && !joker.debuffed)
            .count() as u32;
        ShopState {
            items,
            reroll_cost,
            free_rerolls,
        }
    }

    /// 购买商店槽位中的 Joker、消耗品、补充包、Voucher 或扑克牌。
    pub fn buy(&mut self, index: usize) -> Result<(), RunError> {
        self.require_phase(Phase::Shop)?;
        let (kind, cost) = {
            let shop = self
                .shop
                .as_ref()
                .ok_or(RunError::InvalidPhase("shop is not open".to_string()))?;
            let item = shop.items.get(index).ok_or(RunError::InvalidIndex(index))?;
            (item.kind.clone(), item.cost)
        };
        if !self.can_afford(cost) {
            return Err(RunError::NotEnoughMoney);
        }
        match kind {
            ShopItemKind::Joker(joker) => {
                if !self.can_add_joker(&joker) {
                    return Err(RunError::InventoryFull);
                }
                self.add_joker(joker);
            }
            ShopItemKind::Consumable(consumable) => {
                if consumable.edition != Edition::Negative
                    && self.consumable_slots_used() >= self.consumable_slots
                {
                    return Err(RunError::InventoryFull);
                }
                self.mark_used_joker(consumable.kind.id());
                self.consumables.push(consumable);
            }
            ShopItemKind::Pack(pack_kind) => {
                self.money -= cost;
                self.shop.as_mut().unwrap().items.remove(index);
                self.refresh_used_joker(pack_kind.id());
                if self
                    .challenge
                    .as_ref()
                    .is_some_and(|challenge| challenge.has_custom("inflation"))
                {
                    self.inflation += 1;
                    self.reprice_shop();
                }
                self.pack = Some(self.generate_pack(pack_kind));
                self.pack_return_phase = Some(Phase::Shop);
                self.phase = Phase::PackOpen;
                self.on_pack_opened(pack_kind);
                return Ok(());
            }
            ShopItemKind::Card(card) => {
                self.deck.cards.insert(0, card);
                self.stats.cards_added += 1;
                self.on_playing_card_added();
            }
            ShopItemKind::Voucher(voucher) => {
                self.money -= cost;
                self.shop.as_mut().unwrap().items.remove(index);
                self.refresh_used_joker(voucher.id());
                if self.voucher == Some(voucher) {
                    self.voucher = None;
                }
                self.apply_voucher(voucher);
                if self
                    .challenge
                    .as_ref()
                    .is_some_and(|challenge| challenge.has_custom("inflation"))
                {
                    self.inflation += 1;
                    self.reprice_shop();
                }
                return Ok(());
            }
        }
        self.money -= cost;
        self.shop.as_mut().unwrap().items.remove(index);
        if self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.has_custom("inflation"))
        {
            self.inflation += 1;
            self.reprice_shop();
        }
        Ok(())
    }

    /// 在商店直接购买并使用消耗品，不受消耗品槽位已满限制。
    pub fn buy_and_use(&mut self, index: usize, targets: &[usize]) -> Result<(), RunError> {
        self.require_phase(Phase::Shop)?;
        let (consumable, cost) = {
            let shop = self
                .shop
                .as_ref()
                .ok_or(RunError::InvalidPhase("shop is not open".to_string()))?;
            let item = shop.items.get(index).ok_or(RunError::InvalidIndex(index))?;
            match item.kind {
                ShopItemKind::Consumable(consumable) => (consumable, item.cost),
                _ => {
                    return Err(RunError::InvalidPhase(
                        "shop item is not a consumable".to_string(),
                    ));
                }
            }
        };
        if !self.can_afford(cost) {
            return Err(RunError::NotEnoughMoney);
        }
        if !self.consumable_targets_valid(consumable.kind, targets) {
            return Err(RunError::InvalidPhase(
                "consumable has no valid effect".to_string(),
            ));
        }
        self.money -= cost;
        self.shop.as_mut().unwrap().items.remove(index);
        if self
            .challenge
            .as_ref()
            .is_some_and(|challenge| challenge.has_custom("inflation"))
        {
            self.inflation += 1;
            self.reprice_shop();
        }
        self.apply_consumable_effect(consumable, targets)?;
        self.refresh_used_joker(consumable.kind.id());
        Ok(())
    }

    fn require_inventory_phase(&self) -> Result<(), RunError> {
        if matches!(
            self.phase,
            Phase::BlindSelect | Phase::Playing | Phase::RoundEnd | Phase::Shop | Phase::PackOpen
        ) {
            Ok(())
        } else {
            Err(RunError::InvalidPhase(format!("{:?}", self.phase)))
        }
    }

    /// 出售 Joker，处理移除效果、返还金钱和 used_jokers 状态。
    pub fn sell_joker(&mut self, index: usize) -> Result<(), RunError> {
        self.require_inventory_phase()?;
        if index >= self.jokers.len() {
            return Err(RunError::InvalidIndex(index));
        }
        if self.jokers[index].stickers.contains(&Sticker::Eternal) {
            return Err(RunError::InvalidPhase(
                "Eternal Jokers cannot be sold".to_string(),
            ));
        }
        let sell_target_kind = if self.jokers[index].debuffed {
            None
        } else {
            resolve_copy_target(&self.jokers, index).map(|target| self.jokers[target].kind)
        };
        let joker = self.jokers.remove(index);
        self.money += joker.sell_value();
        self.stats.jokers_sold += 1;
        if sell_target_kind == Some(JokerKind::DietCola) {
            self.add_tag(TagKind::Double);
        }
        if sell_target_kind == Some(JokerKind::Luchador)
            && self.phase == Phase::Playing
            && self.boss_active()
        {
            self.disable_active_boss();
        }
        if self.phase == Phase::Playing && self.boss_active() && self.boss == BossId::FinalLeaf {
            self.joker_sold_this_blind = true;
            self.disable_active_boss();
        }
        if let Some(ch_idx) = self.crimson_heart_joker_index {
            if ch_idx == index {
                self.crimson_heart_joker_index = None;
            } else if ch_idx > index {
                self.crimson_heart_joker_index = Some(ch_idx - 1);
            }
        }
        self.apply_joker_removal_effects(&joker);
        self.refresh_used_joker(joker.kind.id());
        if joker.kind == JokerKind::Invisible
            && !joker.debuffed
            && joker.state >= 2
            && !self.jokers.is_empty()
        {
            let index = self.rng.below("invisible", self.jokers.len() as u64) as usize;
            let mut copy = self.jokers[index].clone();
            if copy.kind == JokerKind::Invisible {
                copy.state = 0;
            }
            if copy.edition == Edition::Negative {
                copy.edition = Edition::None;
            }
            self.add_joker(copy);
        }
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::JokerSold,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        Ok(())
    }

    /// 出售已持有的消耗品。
    pub fn sell_consumable(&mut self, index: usize) -> Result<(), RunError> {
        self.require_inventory_phase()?;
        if index >= self.consumables.len() {
            return Err(RunError::InvalidIndex(index));
        }
        let consumable = self.consumables.remove(index);
        self.money += consumable.sell_value();
        self.stats.cards_sold += 1;
        self.refresh_used_joker(consumable.kind.id());
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::CardSold,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        Ok(())
    }

    /// 重新排列已持有 Joker 顺序；pinned Joker 不可移动。
    pub fn move_joker(&mut self, from: usize, to: usize) -> Result<(), RunError> {
        if matches!(self.phase, Phase::GameOver | Phase::Win) {
            return Err(RunError::InvalidPhase(format!("{:?}", self.phase)));
        }
        if from >= self.jokers.len() {
            return Err(RunError::InvalidIndex(from));
        }
        if to >= self.jokers.len() {
            return Err(RunError::InvalidIndex(to));
        }
        if self.jokers[from].pinned {
            return Err(RunError::InvalidPhase(
                "pinned Joker cannot be moved".to_string(),
            ));
        }
        let pinned_prefix = self.jokers.iter().take_while(|joker| joker.pinned).count();
        if to < pinned_prefix {
            return Err(RunError::InvalidPhase(
                "cannot move Joker ahead of pinned Joker".to_string(),
            ));
        }
        let joker = self.jokers.remove(from);
        self.jokers.insert(to, joker);
        Ok(())
    }

    /// 重新排列当前手牌顺序（支持 Death、Raised Fist 与出牌顺序控制）。
    pub fn move_hand_card(&mut self, from: usize, to: usize) -> Result<(), RunError> {
        if matches!(self.phase, Phase::GameOver | Phase::Win) || self.hand.is_empty() {
            return Err(RunError::InvalidPhase(format!("{:?}", self.phase)));
        }
        if from >= self.hand.len() {
            return Err(RunError::InvalidIndex(from));
        }
        if to >= self.hand.len() {
            return Err(RunError::InvalidIndex(to));
        }
        let card = self.hand.remove(from);
        self.hand.insert(to, card);
        Ok(())
    }

    /// 切换手牌排序方式（点数降序或花色分组）并立即重排当前手牌。
    pub fn sort_hand(&mut self, by_suit: bool) -> Result<(), RunError> {
        if matches!(self.phase, Phase::GameOver | Phase::Win) {
            return Err(RunError::InvalidPhase(format!("{:?}", self.phase)));
        }
        self.sort_by_suit = by_suit;
        self.sort_hand_cards();
        Ok(())
    }

    /// 在通关 Ante 8 胜利界面选择继续进入 Endless 模式。
    pub fn enter_endless(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::Win)?;
        self.endless = true;
        self.phase = Phase::RoundEnd;
        Ok(())
    }

    /// 支付 reroll 费用刷新主商店商品，保留补充包和 Voucher。
    pub fn reroll(&mut self) -> Result<(), RunError> {
        self.require_phase(Phase::Shop)?;
        let current_cost = self.shop.as_ref().unwrap().reroll_cost;
        let free_rerolls = self.shop.as_ref().unwrap().free_rerolls;
        let cost = if free_rerolls > 0 { 0 } else { current_cost };
        if !self.can_afford(cost) {
            return Err(RunError::NotEnoughMoney);
        }
        self.money -= cost;
        self.stats.rerolls += 1;
        let removed_keys: Vec<&'static str> = self
            .shop
            .as_ref()
            .unwrap()
            .items
            .iter()
            .filter(|item| !matches!(item.kind, ShopItemKind::Pack(_) | ShopItemKind::Voucher(_)))
            .filter_map(shop_item_used_key)
            .collect();
        for key in removed_keys {
            self.refresh_used_joker(key);
        }
        let next_cost = if free_rerolls > 0 {
            current_cost
        } else {
            current_cost + 1
        };
        let next_free_rerolls = free_rerolls.saturating_sub(1);
        let context = self.joker_context();
        let events = trigger_jokers(&mut self.jokers, JokerHook::Reroll, &context, &mut self.rng);
        self.process_joker_events(events);
        let preserved = self
            .shop
            .take()
            .unwrap()
            .items
            .into_iter()
            .filter(|item| matches!(item.kind, ShopItemKind::Pack(_) | ShopItemKind::Voucher(_)))
            .collect::<Vec<_>>();
        let mut items = self.generate_shop_main_items();
        items.extend(preserved);
        self.shop = Some(ShopState {
            items,
            reroll_cost: next_cost,
            free_rerolls: next_free_rerolls,
        });
        Ok(())
    }

    fn validate_targets(
        &self,
        targets: &[usize],
        minimum: usize,
        maximum: usize,
    ) -> Result<(), RunError> {
        if targets.len() < minimum || targets.len() > maximum {
            return Err(RunError::InvalidIndex(0));
        }
        let mut sorted = targets.to_vec();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(RunError::DuplicateIndex);
        }
        for target in targets {
            if *target >= self.hand.len() {
                return Err(RunError::IndexOutOfRange(*target));
            }
        }
        Ok(())
    }

    fn enhance_selected(
        &mut self,
        targets: &[usize],
        enhancement: Enhancement,
        maximum: usize,
    ) -> Result<(), RunError> {
        self.validate_targets(targets, 1, maximum)?;
        self.mark_used_joker(enhancement.id());
        for target in targets {
            self.hand[*target].enhancement = enhancement;
        }
        Ok(())
    }

    fn convert_selected_suit(&mut self, targets: &[usize], suit: Suit) -> Result<(), RunError> {
        self.validate_targets(targets, 1, 3)?;
        for target in targets {
            self.hand[*target].suit = suit;
        }
        Ok(())
    }

    fn destroy_selected(&mut self, targets: &[usize], maximum: usize) -> Result<(), RunError> {
        self.validate_targets(targets, 1, maximum)?;
        let mut sorted = targets.to_vec();
        sorted.sort_unstable_by_key(|index| std::cmp::Reverse(*index));
        for index in sorted {
            let card = self.hand.remove(index);
            self.on_card_destroyed(card);
        }
        Ok(())
    }

    fn add_generated_card_to_hand(&mut self, mut card: Card) {
        card.serial_id = self.next_card_id;
        self.next_card_id += 1;
        self.stats.cards_added += 1;
        let center = match card.enhancement {
            Enhancement::None => "c_base",
            Enhancement::Bonus => "m_bonus",
            Enhancement::Mult => "m_mult",
            Enhancement::Wild => "m_wild",
            Enhancement::Glass => "m_glass",
            Enhancement::Steel => "m_steel",
            Enhancement::Stone => "m_stone",
            Enhancement::Gold => "m_gold",
            Enhancement::Lucky => "m_lucky",
        };
        self.mark_used_joker(center);
        self.hand.push(card);
        self.on_playing_card_added();
    }

    fn random_enhanced_card(&mut self, mode: u8) -> Card {
        let key = match mode {
            1 => "grim_create",
            2 => "incantation_create",
            _ => "familiar_create",
        };
        let rank = match mode {
            1 => Rank::Ace,
            2 => Rank::ALL[self.rng.below(key, 9) as usize],
            _ => [Rank::Jack, Rank::Queen, Rank::King][self.rng.below(key, 3) as usize],
        };
        let suits = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];
        let suit = suits[self.rng.below(key, 4) as usize];
        let enhancements = [
            Enhancement::Bonus,
            Enhancement::Mult,
            Enhancement::Wild,
            Enhancement::Glass,
            Enhancement::Steel,
            Enhancement::Gold,
            Enhancement::Lucky,
        ];
        let mut card = Card::new(rank, suit);
        card.enhancement =
            enhancements[self.rng.below("spe_card", enhancements.len() as u64) as usize];
        card
    }

    pub fn consumable_can_use(&self, kind: ConsumableKind) -> bool {
        if let Some((minimum, _)) = Self::consumable_target_range(kind) {
            if self.hand.len() < minimum {
                return false;
            }
            if kind == ConsumableKind::Spectral(SpectralKind::Aura)
                && !self.hand.iter().any(|card| card.edition == Edition::None)
            {
                return false;
            }
        }
        match kind {
            ConsumableKind::Tarot(TarotKind::WheelOfFortune) => self
                .jokers
                .iter()
                .any(|joker| joker.edition == Edition::None),
            ConsumableKind::Spectral(SpectralKind::Ankh) => {
                !self.jokers.is_empty() && self.joker_slots > 1
            }
            ConsumableKind::Tarot(TarotKind::Emperor | TarotKind::HighPriestess) => {
                self.consumable_slots_used() < self.consumable_slots
            }
            ConsumableKind::Tarot(TarotKind::Fool) => {
                self.consumable_slots_used() < self.consumable_slots
                    && self
                        .last_tarot_planet
                        .is_some_and(|last| last != ConsumableKind::Tarot(TarotKind::Fool))
            }
            ConsumableKind::Tarot(TarotKind::Judgement)
            | ConsumableKind::Spectral(SpectralKind::Soul | SpectralKind::Wraith) => {
                self.jokers.len() < self.joker_slots
            }
            ConsumableKind::Spectral(SpectralKind::Ectoplasm | SpectralKind::Hex) => self
                .jokers
                .iter()
                .any(|joker| joker.edition == Edition::None),
            ConsumableKind::Spectral(
                SpectralKind::Familiar
                | SpectralKind::Grim
                | SpectralKind::Incantation
                | SpectralKind::Immolate
                | SpectralKind::Sigil
                | SpectralKind::Ouija,
            ) => self.hand.len() > 1,
            _ => true,
        }
    }

    pub fn consumable_can_use_from_tray(&self, index: usize) -> bool {
        let Some(consumable) = self.consumables.get(index) else {
            return false;
        };
        if matches!(
            consumable.kind,
            ConsumableKind::Tarot(TarotKind::Emperor | TarotKind::HighPriestess | TarotKind::Fool)
        ) {
            let slots_after_remove = if consumable.edition == Edition::Negative {
                self.consumable_slots_used()
            } else {
                self.consumable_slots_used().saturating_sub(1)
            };
            if slots_after_remove >= self.consumable_slots {
                return false;
            }
            if consumable.kind == ConsumableKind::Tarot(TarotKind::Fool) {
                return self
                    .last_tarot_planet
                    .is_some_and(|last| last != ConsumableKind::Tarot(TarotKind::Fool));
            }
            return true;
        }
        self.consumable_can_use(consumable.kind)
    }

    pub fn consumable_target_range(kind: ConsumableKind) -> Option<(usize, usize)> {
        match kind {
            ConsumableKind::Tarot(
                TarotKind::Magician
                | TarotKind::Empress
                | TarotKind::Heirophant
                | TarotKind::Strength
                | TarotKind::HangedMan,
            ) => Some((1, 2)),
            ConsumableKind::Tarot(
                TarotKind::Lovers
                | TarotKind::Chariot
                | TarotKind::Justice
                | TarotKind::Devil
                | TarotKind::Tower,
            ) => Some((1, 1)),
            ConsumableKind::Tarot(TarotKind::Death) => Some((2, 2)),
            ConsumableKind::Tarot(
                TarotKind::Star | TarotKind::Moon | TarotKind::Sun | TarotKind::World,
            ) => Some((1, 3)),
            ConsumableKind::Spectral(
                SpectralKind::Talisman
                | SpectralKind::Aura
                | SpectralKind::DejaVu
                | SpectralKind::Trance
                | SpectralKind::Medium
                | SpectralKind::Cryptid,
            ) => Some((1, 1)),
            _ => None,
        }
    }

    pub fn consumable_targets_valid(&self, kind: ConsumableKind, targets: &[usize]) -> bool {
        if !self.consumable_can_use(kind) {
            return false;
        }
        if let Some((minimum, maximum)) = Self::consumable_target_range(kind)
            && (targets.len() < minimum || targets.len() > maximum)
        {
            return false;
        }
        if kind == ConsumableKind::Spectral(SpectralKind::Aura) {
            return targets.len() == 1
                && targets.first().is_some_and(|index| {
                    self.hand
                        .get(*index)
                        .is_some_and(|card| card.edition == Edition::None)
                });
        }
        true
    }

    /// 使用消耗品；补充包 pending-target 阶段会先确认目标再消费。
    pub fn use_consumable(&mut self, index: usize, targets: &[usize]) -> Result<(), RunError> {
        if self.phase == Phase::PackTarget {
            if index != 0 {
                return Err(RunError::InvalidIndex(index));
            }
            let (option_index, consumable) = self.pending_pack_consumable.ok_or(
                RunError::InvalidPhase("no pending pack consumable".to_string()),
            )?;
            if !self.consumable_targets_valid(consumable.kind, targets) {
                return Err(RunError::InvalidPhase(
                    "invalid targets for pack consumable".to_string(),
                ));
            }
            self.pending_pack_consumable = None;
            let result = self.apply_consumable_effect(consumable, targets);
            match result {
                Ok(()) => {
                    self.refresh_used_joker(consumable.kind.id());
                    self.finish_pack_pick(option_index);
                    Ok(())
                }
                Err(error) => {
                    self.pending_pack_consumable = Some((option_index, consumable));
                    self.phase = Phase::PackTarget;
                    Err(error)
                }
            }
        } else {
            self.require_inventory_phase()?;
            if index >= self.consumables.len() {
                return Err(RunError::InvalidIndex(index));
            }
            let consumable = self.consumables.remove(index);
            let result = self.apply_consumable_effect(consumable, targets);
            match result {
                Ok(()) => {
                    self.refresh_used_joker(consumable.kind.id());
                    Ok(())
                }
                Err(error) => {
                    self.consumables.insert(index, consumable);
                    Err(error)
                }
            }
        }
    }

    fn apply_consumable_effect(
        &mut self,
        consumable: Consumable,
        targets: &[usize],
    ) -> Result<(), RunError> {
        if !self.consumable_can_use(consumable.kind) {
            return Err(RunError::InvalidPhase(
                "consumable has no valid effect".to_string(),
            ));
        }
        match consumable.kind {
            ConsumableKind::Planet(hand) => {
                self.hand_levels.level_up(hand);
                if !self.planet_hands_used.contains(&hand) {
                    self.planet_hands_used.push(hand);
                }
                self.stats.planets_used += 1;
                self.last_tarot_planet = Some(consumable.kind);
            }
            ConsumableKind::Tarot(tarot) => {
                self.stats.tarots_used += 1;
                match tarot {
                    TarotKind::Fool => {
                        if let Some(last) = self.last_tarot_planet
                            && last != consumable.kind
                            && self.consumable_slots_used() < self.consumable_slots
                        {
                            self.mark_used_joker(last.id());
                            self.consumables.push(Consumable::new(last));
                        }
                    }
                    TarotKind::Magician => self.enhance_selected(targets, Enhancement::Lucky, 2)?,
                    TarotKind::HighPriestess => {
                        for _ in 0..2 {
                            if self.consumable_slots_used() < self.consumable_slots {
                                let consumable =
                                    Consumable::new(self.random_planet_with_append("pri", false));
                                self.consumables.push(consumable);
                            }
                        }
                    }
                    TarotKind::Empress => self.enhance_selected(targets, Enhancement::Mult, 2)?,
                    TarotKind::Emperor => {
                        for _ in 0..2 {
                            if self.consumable_slots_used() < self.consumable_slots {
                                let consumable =
                                    Consumable::new(self.random_tarot_with_append("emp", false));
                                self.consumables.push(consumable);
                            }
                        }
                    }
                    TarotKind::Heirophant => {
                        self.enhance_selected(targets, Enhancement::Bonus, 2)?
                    }
                    TarotKind::Lovers => self.enhance_selected(targets, Enhancement::Wild, 1)?,
                    TarotKind::Chariot => self.enhance_selected(targets, Enhancement::Steel, 1)?,
                    TarotKind::Justice => self.enhance_selected(targets, Enhancement::Glass, 1)?,
                    TarotKind::Hermit => {
                        let gain = self.money.clamp(0, 20);
                        self.money += gain;
                    }
                    TarotKind::WheelOfFortune => {
                        let eligible: Vec<usize> = self
                            .jokers
                            .iter()
                            .enumerate()
                            .filter(|(_, joker)| joker.edition == Edition::None)
                            .map(|(index, _)| index)
                            .collect();
                        if !eligible.is_empty() && self.chance("wheel_of_fortune", 1, 4) {
                            let index =
                                eligible[self.rng.below("wheel_of_fortune", eligible.len() as u64)
                                    as usize];
                            if let Some(edition) =
                                self.poll_guaranteed_edition("wheel_of_fortune", true)
                            {
                                self.jokers[index].edition = edition;
                            }
                        }
                    }
                    TarotKind::Strength => {
                        self.validate_targets(targets, 1, 2)?;
                        for target in targets {
                            let card = &mut self.hand[*target];
                            card.rank = if card.rank == Rank::Ace {
                                Rank::Two
                            } else {
                                Rank::from_value(card.rank.value() + 1).unwrap()
                            };
                        }
                    }
                    TarotKind::HangedMan => self.destroy_selected(targets, 2)?,
                    TarotKind::Death => {
                        self.validate_targets(targets, 2, 2)?;
                        let rightmost = *targets.iter().max().unwrap();
                        let copy = self.hand[rightmost];
                        for target in targets {
                            if *target != rightmost {
                                let preserved_serial = self.hand[*target].serial_id;
                                self.hand[*target] = copy;
                                self.hand[*target].serial_id = preserved_serial;
                            }
                        }
                    }
                    TarotKind::Temperance => {
                        let value = self
                            .jokers
                            .iter()
                            .map(|joker| joker.sell_value())
                            .sum::<i32>()
                            .min(50);
                        self.money += value;
                    }
                    TarotKind::Devil => self.enhance_selected(targets, Enhancement::Gold, 1)?,
                    TarotKind::Tower => self.enhance_selected(targets, Enhancement::Stone, 1)?,
                    TarotKind::Star => self.convert_selected_suit(targets, Suit::Diamonds)?,
                    TarotKind::Moon => self.convert_selected_suit(targets, Suit::Clubs)?,
                    TarotKind::Sun => self.convert_selected_suit(targets, Suit::Hearts)?,
                    TarotKind::World => self.convert_selected_suit(targets, Suit::Spades)?,
                    TarotKind::Judgement => {
                        let kind = self.random_joker_with_append(Some("jud"), None, false);
                        let mut joker = Joker::new(kind);
                        if let Some(edition) = self.poll_edition(&format!("edijud{}", self.ante)) {
                            joker.edition = edition;
                        }
                        self.add_joker(joker);
                    }
                }
                self.last_tarot_planet = Some(consumable.kind);
            }
            ConsumableKind::Spectral(spectral) => {
                self.stats.spectrals_used += 1;
                match spectral {
                    SpectralKind::Familiar | SpectralKind::Grim | SpectralKind::Incantation => {
                        if !self.hand.is_empty() {
                            let index =
                                self.rng.below("random_destroy", self.hand.len() as u64) as usize;
                            let card = self.hand.remove(index);
                            self.on_card_destroyed(card);
                        }
                        let (count, mode) = match spectral {
                            SpectralKind::Familiar => (3, 0),
                            SpectralKind::Grim => (2, 1),
                            _ => (4, 2),
                        };
                        for _ in 0..count {
                            let card = self.random_enhanced_card(mode);
                            self.add_generated_card_to_hand(card);
                        }
                    }
                    SpectralKind::Talisman => {
                        self.validate_targets(targets, 1, 1)?;
                        self.hand[targets[0]].seal = Seal::Gold;
                    }
                    SpectralKind::Aura => {
                        self.validate_targets(targets, 1, 1)?;
                        if self.hand[targets[0]].edition != Edition::None {
                            return Err(RunError::InvalidPhase(
                                "Aura requires a card without an edition".to_string(),
                            ));
                        }
                        if let Some(edition) = self.poll_guaranteed_edition("aura", true) {
                            self.hand[targets[0]].edition = edition;
                        }
                    }
                    SpectralKind::Wraith => {
                        let kind = self.random_joker_with_append(Some("wra"), Some(0.99), false);
                        let mut joker = Joker::new(kind);
                        if let Some(edition) = self.poll_edition(&format!("ediwra{}", self.ante)) {
                            joker.edition = edition;
                        }
                        self.add_joker(joker);
                        self.money = 0;
                    }
                    SpectralKind::Sigil => {
                        let suits = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];
                        let suit = suits[self.rng.below("sigil", 4) as usize];
                        for card in &mut self.hand {
                            card.suit = suit;
                        }
                    }
                    SpectralKind::Ouija => {
                        let rank = Rank::ALL[self.rng.below("ouija", 13) as usize];
                        for card in &mut self.hand {
                            card.rank = rank;
                        }
                        self.hand_size = self.hand_size.saturating_sub(1);
                        self.round_hand_size = self.hand_size;
                        if self.hand_size == 0 && self.phase == Phase::Playing {
                            self.phase = Phase::GameOver;
                        }
                    }
                    SpectralKind::Ectoplasm => {
                        let eligible: Vec<usize> = self
                            .jokers
                            .iter()
                            .enumerate()
                            .filter(|(_, joker)| joker.edition == Edition::None)
                            .map(|(index, _)| index)
                            .collect();
                        if !eligible.is_empty() {
                            let index = eligible
                                [self.rng.below("ectoplasm", eligible.len() as u64) as usize];
                            self.jokers[index].edition = Edition::Negative;
                            self.joker_slots += 1;
                        }
                        self.hand_size = self
                            .hand_size
                            .saturating_sub(self.ecto_minus.max(0) as usize);
                        self.round_hand_size = self.hand_size;
                        self.ecto_minus += 1;
                        if self.hand_size == 0 && self.phase == Phase::Playing {
                            self.phase = Phase::GameOver;
                        }
                    }
                    SpectralKind::Immolate => {
                        let mut shuffled = self.hand.clone();
                        shuffled.sort_by_key(|card| card.serial_id);
                        self.rng.shuffle("immolate", &mut shuffled);
                        let count = shuffled.len().min(5);
                        let destroyed: Vec<u32> = shuffled[..count]
                            .iter()
                            .map(|card| card.serial_id)
                            .collect();
                        for serial_id in destroyed {
                            if let Some(index) = self
                                .hand
                                .iter()
                                .position(|card| card.serial_id == serial_id)
                            {
                                let card = self.hand.remove(index);
                                self.on_card_destroyed(card);
                            }
                        }
                        self.money += 20;
                    }
                    SpectralKind::Ankh => {
                        if !self.jokers.is_empty() {
                            let index =
                                self.rng.below("ankh_choice", self.jokers.len() as u64) as usize;
                            let mut copy = self.jokers[index].clone();
                            if copy.edition == Edition::Negative {
                                copy.edition = Edition::None;
                            }
                            let removed: Vec<Joker> = self
                                .jokers
                                .iter()
                                .enumerate()
                                .filter(|(other_index, joker)| {
                                    *other_index != index
                                        && !joker.stickers.contains(&Sticker::Eternal)
                                })
                                .map(|(_, joker)| joker.clone())
                                .collect();
                            let mut remaining = Vec::new();
                            for (other_index, joker) in self.jokers.iter().enumerate() {
                                if other_index == index
                                    || joker.stickers.contains(&Sticker::Eternal)
                                {
                                    remaining.push(joker.clone());
                                }
                            }
                            self.apply_joker_passive_addition(&copy);
                            remaining.push(copy);
                            self.jokers = remaining;
                            for joker in removed {
                                self.apply_joker_removal_effects(&joker);
                                self.refresh_used_joker(joker.kind.id());
                            }
                        }
                    }
                    SpectralKind::DejaVu => {
                        self.validate_targets(targets, 1, 1)?;
                        self.hand[targets[0]].seal = Seal::Red;
                    }
                    SpectralKind::Hex => {
                        let eligible: Vec<usize> = self
                            .jokers
                            .iter()
                            .enumerate()
                            .filter(|(_, joker)| joker.edition == Edition::None)
                            .map(|(index, _)| index)
                            .collect();
                        if !eligible.is_empty() {
                            let index =
                                eligible[self.rng.below("hex", eligible.len() as u64) as usize];
                            self.jokers[index].edition = Edition::Polychrome;
                            let removed: Vec<Joker> = self
                                .jokers
                                .iter()
                                .enumerate()
                                .filter(|(other_index, joker)| {
                                    *other_index != index
                                        && !joker.stickers.contains(&Sticker::Eternal)
                                })
                                .map(|(_, joker)| joker.clone())
                                .collect();
                            let mut remaining = Vec::new();
                            for (other_index, joker) in self.jokers.iter().enumerate() {
                                if other_index == index
                                    || joker.stickers.contains(&Sticker::Eternal)
                                {
                                    remaining.push(joker.clone());
                                }
                            }
                            self.jokers = remaining;
                            for joker in removed {
                                self.apply_joker_removal_effects(&joker);
                                self.refresh_used_joker(joker.kind.id());
                            }
                        }
                    }
                    SpectralKind::Trance => {
                        self.validate_targets(targets, 1, 1)?;
                        self.hand[targets[0]].seal = Seal::Blue;
                    }
                    SpectralKind::Medium => {
                        self.validate_targets(targets, 1, 1)?;
                        self.hand[targets[0]].seal = Seal::Purple;
                    }
                    SpectralKind::Cryptid => {
                        self.validate_targets(targets, 1, 1)?;
                        let copy = self.hand[targets[0]];
                        self.add_generated_card_to_hand(copy);
                        self.add_generated_card_to_hand(copy);
                    }
                    SpectralKind::Soul => {
                        let kind = self.random_joker_with_append(Some("sou"), None, true);
                        let mut joker = Joker::new(kind);
                        if let Some(edition) = self.poll_edition(&format!("edisou{}", self.ante)) {
                            joker.edition = edition;
                        }
                        self.add_joker(joker);
                    }
                    SpectralKind::BlackHole => {
                        for hand in PokerHand::ALL {
                            if hand != PokerHand::RoyalFlush {
                                self.hand_levels.level_up(hand);
                            }
                        }
                    }
                }
            }
        }
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::ConsumableUsed {
                tarot: matches!(consumable.kind, ConsumableKind::Tarot(_)),
                planet: matches!(consumable.kind, ConsumableKind::Planet(_)),
                spectral: matches!(consumable.kind, ConsumableKind::Spectral(_)),
            },
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        Ok(())
    }

    fn random_shop_joker(&mut self) -> Joker {
        let kind = self.random_joker_with_append(Some("sho"), None, false);
        let mut joker = Joker::new(kind);
        self.initialize_joker(&mut joker);
        self.apply_stake_stickers(&mut joker, false);
        if let Some(edition) = self.poll_edition(&format!("edisho{}", self.ante)) {
            joker.edition = edition;
        }
        joker
    }

    fn random_pack_joker(&mut self) -> Joker {
        let kind = self.random_joker_with_append(Some("buf"), None, false);
        let mut joker = Joker::new(kind);
        self.initialize_joker(&mut joker);
        self.apply_stake_stickers(&mut joker, true);
        if let Some(edition) = self.poll_edition(&format!("edibuf{}", self.ante)) {
            joker.edition = edition;
        }
        joker
    }

    fn random_front(&mut self, append: &str) -> Card {
        let index = self.rng.below(&format!("front{append}{}", self.ante), 52) as usize;
        let ranks = [
            Rank::Two,
            Rank::Three,
            Rank::Four,
            Rank::Five,
            Rank::Six,
            Rank::Seven,
            Rank::Eight,
            Rank::Nine,
            Rank::Ace,
            Rank::Jack,
            Rank::King,
            Rank::Queen,
            Rank::Ten,
        ];
        let mut card = Card::new(ranks[index % 13], Suit::ALL[index / 13]);
        card.serial_id = self.next_card_id;
        self.next_card_id += 1;
        card
    }

    fn random_enhancement(&mut self, append: &str) -> Enhancement {
        let enhancements = [
            Enhancement::Bonus,
            Enhancement::Mult,
            Enhancement::Wild,
            Enhancement::Glass,
            Enhancement::Steel,
            Enhancement::Stone,
            Enhancement::Gold,
            Enhancement::Lucky,
        ];
        enhancements[self.rng.below(
            &format!("Enhanced{append}{}", self.ante),
            enhancements.len() as u64,
        ) as usize]
    }

    fn random_pack_card(&mut self) -> Card {
        let mut card = self.random_front("sta");
        if self.rng.random(&format!("stdset{}", self.ante)) > 0.6 {
            card.enhancement = self.random_enhancement("sta");
        }
        self.mark_used_joker(card.enhancement.id());
        if let Some(edition) =
            self.poll_edition_with_options(&format!("standard_edition{}", self.ante), 2.0, true)
        {
            card.edition = edition;
        }
        if self.rng.random(&format!("stdseal{}", self.ante)) > 0.8 {
            let seal = self.rng.random(&format!("stdsealtype{}", self.ante));
            card.seal = if seal > 0.75 {
                Seal::Red
            } else if seal > 0.5 {
                Seal::Blue
            } else if seal > 0.25 {
                Seal::Gold
            } else {
                Seal::Purple
            };
        }
        card
    }

    fn random_shop_card(&mut self) -> Card {
        let mut card = self.random_front("sho");
        if self.illusion {
            if self.rng.random("illusion") > 0.6 {
                card.enhancement = self.random_enhancement("sho");
            }
            if self.rng.random("illusion") > 0.8 {
                let edition = self.rng.random("illusion");
                card.edition = if edition > 0.85 {
                    Edition::Polychrome
                } else if edition > 0.5 {
                    Edition::Holographic
                } else {
                    Edition::Foil
                };
            }
        }
        self.mark_used_joker(card.enhancement.id());
        card
    }

    fn generate_pack(&mut self, kind: BoosterKind) -> PackState {
        let definition = kind.definition();
        let options = match kind {
            BoosterKind::ArcanaNormal | BoosterKind::ArcanaJumbo | BoosterKind::ArcanaMega => (0
                ..definition.options as usize)
                .map(|_| {
                    let consumable = if self.vouchers.contains(&VoucherKind::OmenGlobe)
                        && self.rng.random("omen_globe") > 0.8
                    {
                        self.random_spectral_with_append("ar2", true)
                    } else {
                        self.random_tarot_with_append("ar1", true)
                    };
                    PackOption::Consumable(Consumable::new(consumable))
                })
                .collect(),
            BoosterKind::CelestialNormal
            | BoosterKind::CelestialJumbo
            | BoosterKind::CelestialMega => {
                let telescope = self.vouchers.contains(&VoucherKind::Telescope);
                let any_played = self.hand_play_counts.iter().any(|&count| count > 0);
                let most_played = self.most_played_hand();
                (0..definition.options as usize)
                    .map(|index| {
                        let consumable = if telescope && any_played && index == 0 {
                            let planet = ConsumableKind::Planet(most_played);
                            self.mark_used_joker(planet.id());
                            planet
                        } else {
                            self.random_planet_with_append("pl1", true)
                        };
                        PackOption::Consumable(Consumable::new(consumable))
                    })
                    .collect()
            }
            BoosterKind::SpectralNormal
            | BoosterKind::SpectralJumbo
            | BoosterKind::SpectralMega => (0..definition.options as usize)
                .map(|_| {
                    PackOption::Consumable(Consumable::new(
                        self.random_spectral_with_append("spe", true),
                    ))
                })
                .collect(),
            BoosterKind::StandardNormal
            | BoosterKind::StandardJumbo
            | BoosterKind::StandardMega => (0..definition.options as usize)
                .map(|_| PackOption::Card(self.random_pack_card()))
                .collect(),
            BoosterKind::BuffoonNormal | BoosterKind::BuffoonJumbo | BoosterKind::BuffoonMega => (0
                ..definition.options as usize)
                .map(|_| PackOption::Joker(self.random_pack_joker()))
                .collect(),
        };
        PackState {
            kind,
            options,
            picks_left: definition.choose as u8,
            picked: Vec::new(),
        }
    }

    fn on_pack_opened(&mut self, pack_kind: BoosterKind) {
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::PackOpened,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        if matches!(
            pack_kind,
            BoosterKind::ArcanaNormal
                | BoosterKind::ArcanaJumbo
                | BoosterKind::ArcanaMega
                | BoosterKind::SpectralNormal
                | BoosterKind::SpectralJumbo
                | BoosterKind::SpectralMega
        ) {
            self.refill_hand();
        }
    }

    fn close_current_pack(&mut self) {
        if let Some(pack) = self.pack.take() {
            for (index, option) in pack.options.iter().enumerate() {
                if pack.picked.contains(&index) {
                    continue;
                }
                if let Some(key) = pack_option_used_key(option) {
                    self.refresh_used_joker(key);
                }
            }
        }
        let mut next_deck = std::mem::take(&mut self.hand);
        next_deck.reverse();
        next_deck.append(&mut self.deck.cards);
        self.deck.cards = next_deck;
        if !self.queued_packs.is_empty() {
            let next_kind = self.queued_packs.remove(0);
            self.pack = Some(self.generate_pack(next_kind));
            self.phase = Phase::PackOpen;
            self.on_pack_opened(next_kind);
        } else {
            let fallback = if self.shop.is_some() {
                Phase::Shop
            } else {
                Phase::BlindSelect
            };
            self.phase = self.pack_return_phase.take().unwrap_or(fallback);
        }
    }

    /// 选择补充包选项；需要目标的消耗品进入 PackTarget 阶段。
    pub fn open_pack(&mut self, index: usize) -> Result<(), RunError> {
        self.require_phase(Phase::PackOpen)?;
        let option = {
            let pack = self
                .pack
                .as_ref()
                .ok_or(RunError::InvalidPhase("pack is not open".to_string()))?;
            if pack.picked.contains(&index) {
                return Err(RunError::InvalidIndex(index));
            }
            pack.options
                .get(index)
                .cloned()
                .ok_or(RunError::InvalidIndex(index))?
        };
        match option {
            PackOption::Consumable(consumable) => {
                if Self::consumable_target_range(consumable.kind).is_some() {
                    if !self.consumable_can_use(consumable.kind) {
                        return Err(RunError::InvalidPhase(
                            "consumable has no valid effect".to_string(),
                        ));
                    }
                    self.pending_pack_consumable = Some((index, consumable));
                    self.phase = Phase::PackTarget;
                    return Ok(());
                }
                self.apply_consumable_effect(consumable, &[])?;
                self.refresh_used_joker(consumable.kind.id());
            }
            PackOption::Joker(joker) => {
                if !self.can_add_joker(&joker) {
                    return Err(RunError::InventoryFull);
                }
                self.add_joker(joker);
            }
            PackOption::Card(card) => {
                self.deck.cards.insert(0, card);
                self.stats.cards_added += 1;
                self.on_playing_card_added();
            }
        }
        self.finish_pack_pick(index);
        Ok(())
    }

    fn finish_pack_pick(&mut self, index: usize) {
        let pack = self.pack.as_mut().unwrap();
        pack.picked.push(index);
        pack.picks_left = pack.picks_left.saturating_sub(1);
        if pack.picks_left == 0 {
            self.close_current_pack();
        } else {
            self.phase = Phase::PackOpen;
        }
    }

    /// 跳过补充包；PackTarget 阶段取消当前目标选择。
    pub fn skip_pack(&mut self) -> Result<(), RunError> {
        if self.phase == Phase::PackTarget {
            self.pending_pack_consumable = None;
            self.phase = Phase::PackOpen;
            return Ok(());
        }
        self.require_phase(Phase::PackOpen)?;
        let context = self.joker_context();
        let events = trigger_jokers(
            &mut self.jokers,
            JokerHook::PackSkipped,
            &context,
            &mut self.rng,
        );
        self.process_joker_events(events);
        self.close_current_pack();
        Ok(())
    }

    /// 将类型化动作应用到当前状态。
    pub fn apply(&mut self, action: &RunAction) -> Result<(), RunError> {
        match action {
            RunAction::SelectBlind => self.select_blind(),
            RunAction::SkipBlind => self.skip_blind(),
            RunAction::Play(indices) => self.play(indices).map(|_| ()),
            RunAction::Discard(indices) => self.discard(indices),
            RunAction::Continue => self.continue_run(),
            RunAction::Buy(index) => self.buy(*index),
            RunAction::BuyAndUse { index, targets } => self.buy_and_use(*index, targets),
            RunAction::SellJoker(index) => self.sell_joker(*index),
            RunAction::SellConsumable(index) => self.sell_consumable(*index),
            RunAction::MoveJoker { from, to } => self.move_joker(*from, *to),
            RunAction::MoveHandCard { from, to } => self.move_hand_card(*from, *to),
            RunAction::SortHand { by_suit } => self.sort_hand(*by_suit),
            RunAction::Reroll => self.reroll(),
            RunAction::UseConsumable { index, targets } => self.use_consumable(*index, targets),
            RunAction::OpenPack(index) => self.open_pack(*index),
            RunAction::SkipPack => self.skip_pack(),
            RunAction::CashOut => self.cash_out(),
            RunAction::RerollBoss => self.reroll_boss(),
            RunAction::EnterEndless => self.enter_endless(),
        }
    }

    pub fn hand_ids(&self) -> Vec<u8> {
        self.hand
            .iter()
            .map(|card| {
                if self.is_card_hidden(*card) {
                    255
                } else {
                    card.id()
                }
            })
            .collect()
    }

    pub fn legal_action_names(&self) -> Vec<String> {
        let mut actions = Vec::new();
        match self.phase {
            Phase::BlindSelect => {
                actions.push("select_blind".to_string());
                if self.blind != BlindKind::Boss {
                    actions.push("skip_blind".to_string());
                }
                if self.boss_rerolls > 0 && self.can_afford(10) {
                    actions.push("reroll_boss".to_string());
                }
            }
            Phase::Playing => {
                if self.hands_left > 0 && !self.hand.is_empty() {
                    actions.push("play".to_string());
                }
                if self.discards_left > 0 && !self.hand.is_empty() {
                    actions.push("discard".to_string());
                }
            }
            Phase::RoundEnd => actions.push("continue".to_string()),
            Phase::Shop => {
                if let Some(shop) = &self.shop {
                    for (index, item) in shop.items.iter().enumerate() {
                        actions.push(format!("buy:{index}"));
                        if matches!(item.kind, ShopItemKind::Consumable(_)) {
                            actions.push(format!("buy_and_use:{index}"));
                        }
                    }
                }
                actions.push("reroll".to_string());
                actions.push("cash_out".to_string());
            }
            Phase::PackOpen => {
                if let Some(pack) = &self.pack {
                    actions
                        .extend((0..pack.options.len()).map(|index| format!("open_pack:{index}")));
                }
                actions.push("skip_pack".to_string());
            }
            Phase::PackTarget => {
                if let Some((_, consumable)) = self.pending_pack_consumable {
                    let hand_len = self.hand.len().min(16);
                    for bits in 0..(1_usize << hand_len) {
                        let targets = (0..hand_len)
                            .filter(|index| bits & (1_usize << index) != 0)
                            .collect::<Vec<_>>();
                        if self.consumable_targets_valid(consumable.kind, &targets) {
                            actions.push(format!("use_consumable_target:0:{bits}"));
                        }
                    }
                }
                actions.push("skip_pack".to_string());
            }
            Phase::CashOut => actions.push("cash_out".to_string()),
            Phase::Win => actions.push("enter_endless".to_string()),
            Phase::GameOver => {}
        }
        if matches!(
            self.phase,
            Phase::BlindSelect | Phase::Playing | Phase::RoundEnd | Phase::Shop | Phase::PackOpen
        ) {
            for (index, joker) in self.jokers.iter().enumerate() {
                if !joker.stickers.contains(&Sticker::Eternal) {
                    actions.push(format!("sell_joker:{index}"));
                }
            }
            for index in 0..self.consumables.len() {
                actions.push(format!("sell_consumable:{index}"));
                if self.consumable_can_use_from_tray(index) {
                    actions.push(format!("use_consumable:{index}"));
                }
            }
        }
        actions
    }

    /// 序列化当前状态观察。
    pub fn observation_json(&self) -> String {
        serde_json::to_string(&self.observation()).expect("observation must serialize")
    }

    pub fn observation(&self) -> serde_json::Value {
        let hand: Vec<(u8, u8)> = self
            .hand
            .iter()
            .map(|card| {
                if self.is_card_hidden(*card) {
                    (0, 0)
                } else {
                    (card.rank.value(), card.suit.index())
                }
            })
            .collect();
        let hand_details: Vec<serde_json::Value> = self
            .hand
            .iter()
            .map(|card| {
                if self.is_card_hidden(*card) {
                    serde_json::json!({ "hidden": true })
                } else {
                    serde_json::json!(card)
                }
            })
            .collect();
        let forced_card_index = self
            .forced_card_serial
            .and_then(|serial| self.hand.iter().position(|card| card.serial_id == serial));
        let jokers: Vec<&str> = self
            .jokers
            .iter()
            .map(|joker| {
                if self.jokers_flipped {
                    "Hidden"
                } else {
                    joker.kind.name()
                }
            })
            .collect();
        let consumables: Vec<String> = self
            .consumables
            .iter()
            .map(|consumable| consumable.kind.name())
            .collect();
        let vouchers: Vec<&str> = self.vouchers.iter().map(|voucher| voucher.name()).collect();
        let tags: Vec<&str> = self.tags.iter().map(|tag| tag.name()).collect();
        let pending_tags: Vec<&str> = self.pending_tags.iter().map(|tag| tag.name()).collect();
        let hand_levels: BTreeMap<&str, u32> = PokerHand::ALL
            .iter()
            .map(|hand| (hand.name(), self.hand_levels.level(*hand)))
            .collect();
        let pending_pack_consumable =
            self.pending_pack_consumable
                .as_ref()
                .map(|(option_index, consumable)| {
                    serde_json::json!({
                        "option_index": option_index,
                        "name": consumable.kind.name(),
                        "consumable": consumable,
                    })
                });
        serde_json::json!({
            "phase": self.phase.name(),
            "endless": self.endless,
            "challenge": self.challenge.as_ref().map(|challenge| challenge.id.clone()),
            "ante": self.ante,
            "blind": self.blind.name(),
            "boss": self.boss.name(),
            "boss_effect": self.boss.effect(),
            "boss_disabled": self.boss_disabled(),
            "pending_cashout": self.pending_cashout,
            "ox_target_hand": self.ox_target_hand.map(|hand| hand.name()),
            "jokers_flipped": self.jokers_flipped,
            "forced_card_index": forced_card_index,
            "forced_card_serial": self.forced_card_serial,
            "money": self.money,
            "hands_left": self.hands_left,
            "discards_left": self.discards_left,
            "round_score": self.round_score,
            "target_score": self.target_score,
            "deck": self.deck_kind.id(),
            "deck_len": self.deck.len(),
            "discard_pile_len": self.discard_pile.len(),
            "hand_size": self.hand_size,
            "round_hand_size": self.round_hand_size,
            "joker_slots": self.joker_slots,
            "consumable_slots": self.consumable_slots,
            "shop_slots": self.shop_slots,
            "interest_cap": self.interest_cap,
            "hand": hand,
            "hand_details": hand_details,
            "hand_levels": hand_levels,
            "jokers": jokers,
            "joker_details": self.jokers,
            "consumables": consumables,
            "vouchers": vouchers,
            "tags": tags,
            "pending_tags": pending_tags,
            "shop": self.shop,
            "pack": self.pack,
            "pending_pack_consumable": pending_pack_consumable,
            "legal_actions": self.legal_action_names(),
            "stats": self.stats,
        })
    }

    /// 计算完整状态哈希，用于回放和差分诊断。
    pub fn state_hash(&self) -> u64 {
        let bytes = serde_json::to_vec(self).expect("run state must serialize");
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
        hash
    }

    /// 序列化完整运行状态。
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("run state must serialize")
    }

    /// 从 JSON 恢复运行状态，并校验 schema 版本。
    pub fn from_json(json: &str) -> Result<Self, RunError> {
        let state: Self = serde_json::from_str(json)
            .map_err(|error| RunError::InvalidSavedState(error.to_string()))?;
        if state.schema_version != RUN_SCHEMA_VERSION {
            return Err(RunError::InvalidSavedState(format!(
                "unsupported schema version {}",
                state.schema_version
            )));
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::apply_jokers_with_context;
    use crate::scoring::score_hand;

    #[test]
    fn new_run_starts_at_small_blind() {
        let run = RunState::new(42);
        assert_eq!(run.phase, Phase::BlindSelect);
        assert_eq!(run.ante, 1);
        assert_eq!(run.blind, BlindKind::Small);
        assert_eq!(run.money, 4);
        assert!(run.hand.is_empty());
        assert_eq!(run.target_score, 0.0);
    }

    #[test]
    fn selecting_blind_starts_round_with_correct_resources() {
        let mut run = RunState::new(42);
        run.select_blind().unwrap();
        assert_eq!(run.phase, Phase::Playing);
        assert_eq!(run.hands_left, 4);
        assert_eq!(run.discards_left, 4);
        assert_eq!(run.target_score, 300.0);
    }

    #[test]
    fn winning_blind_pays_reward_and_opens_shop() {
        let mut run = RunState::new(42);
        run.select_blind().unwrap();
        run.target_score = 1.0;
        run.play(&[0]).unwrap();
        assert_eq!(run.phase, Phase::RoundEnd);
        assert_eq!(run.money, 4);
        run.continue_run().unwrap();
        assert_eq!(run.money, 10);
        assert_eq!(run.phase, Phase::Shop);
        assert_eq!(run.shop.as_ref().unwrap().items.len(), 5);
    }

    #[test]
    fn cash_out_advances_to_big_blind() {
        let mut run = RunState::new(42);
        run.select_blind().unwrap();
        run.target_score = 1.0;
        run.play(&[0]).unwrap();
        run.continue_run().unwrap();
        run.cash_out().unwrap();
        assert_eq!(run.phase, Phase::BlindSelect);
        assert_eq!(run.blind, BlindKind::Big);
    }

    #[test]
    fn skipping_small_blind_grants_tag_without_reward() {
        let mut run = RunState::new(42);
        let money = run.money;
        run.skip_blind().unwrap();
        assert_eq!(run.phase, Phase::BlindSelect);
        assert_eq!(run.blind, BlindKind::Big);
        assert_eq!(run.tags.len(), 1);
        assert!(run.money >= money);
    }

    #[test]
    fn boss_blind_cannot_be_skipped() {
        let mut run = RunState::new(42);
        run.blind = BlindKind::Boss;
        assert!(run.skip_blind().is_err());
    }

    #[test]
    fn blue_stake_reduces_discards() {
        let mut run = RunState::new_with_stake(42, Stake::Blue);
        run.select_blind().unwrap();
        assert_eq!(run.discards_left, 3);
    }

    #[test]
    fn shop_purchase_and_reroll_use_money() {
        let mut run = RunState::new(42);
        run.phase = Phase::Shop;
        run.money = 100;
        run.shop = Some(run.generate_shop());
        let cost = run.shop.as_ref().unwrap().items[0].cost;
        run.buy(0).unwrap();
        assert_eq!(run.money, 100 - cost);
        let reroll_cost = run.shop.as_ref().unwrap().reroll_cost;
        run.reroll().unwrap();
        assert_eq!(run.money, 100 - cost - reroll_cost);
    }

    #[test]
    fn booster_pack_opens_and_adds_consumable() {
        let mut run = RunState::new(42);
        run.phase = Phase::Shop;
        run.money = 100;
        run.shop = Some(run.generate_shop());
        let pack_index = run
            .shop
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|item| matches!(item.kind, ShopItemKind::Pack(_)))
            .unwrap();
        run.shop.as_mut().unwrap().items[pack_index].kind =
            ShopItemKind::Pack(BoosterKind::ArcanaNormal);
        run.buy(pack_index).unwrap();
        assert_eq!(run.phase, Phase::PackOpen);
        run.pack.as_mut().unwrap().options[0] =
            PackOption::Consumable(Consumable::new(ConsumableKind::Tarot(TarotKind::Hermit)));
        let money = run.money;
        run.open_pack(0).unwrap();
        assert_eq!(run.phase, Phase::Shop);
        assert_eq!(run.consumables.len(), 0);
        assert_eq!(run.stats.tarots_used, 1);
        assert_eq!(run.money, money + money.clamp(0, 20));
    }

    #[test]
    fn joker_effects_apply_to_run_score() {
        let mut run = RunState::new(42);
        run.jokers.push(Joker::new(JokerKind::Joker));
        run.select_blind().unwrap();
        let score = run.play(&[0]).unwrap();
        assert_eq!(score.total_mult, 5.0);
    }

    #[test]
    fn planet_consumable_levels_poker_hand() {
        let mut run = RunState::new(42);
        run.phase = Phase::Shop;
        run.consumables
            .push(Consumable::new(crate::content::ConsumableKind::Planet(
                crate::poker::PokerHand::Pair,
            )));
        run.use_consumable(0, &[]).unwrap();
        assert_eq!(run.hand_levels.level(crate::poker::PokerHand::Pair), 2);
        assert!(run.consumables.is_empty());
    }

    #[test]
    fn save_load_preserves_run_state() {
        let mut run = RunState::new(99);
        run.select_blind().unwrap();
        run.play(&[0, 1]).unwrap();
        let restored = RunState::from_json(&run.to_json()).unwrap();
        assert_eq!(restored.phase, run.phase);
        assert_eq!(restored.hand_ids(), run.hand_ids());
        assert_eq!(restored.state_hash(), run.state_hash());
    }

    fn scoring_run(cards: Vec<Card>) -> RunState {
        let mut run = RunState::new(1);
        run.phase = Phase::Playing;
        run.hand = cards;
        run.round_hand_size = run.hand.len();
        run.hands_left = 4;
        run.discards_left = 3;
        run.target_score = 100_000.0;
        run.boss = BossId::Wall;
        run
    }

    #[test]
    fn red_seal_retriggers_card_chips() {
        let mut ace = Card::new(Rank::Ace, Suit::Spades);
        ace.seal = Seal::Red;
        let mut run = scoring_run(vec![ace]);
        let score = run.play(&[0]).unwrap();
        assert_eq!(score.card_chips, 22);
        assert_eq!(score.total_chips, 27.0);
    }

    #[test]
    fn hack_retriggers_low_cards() {
        let mut run = scoring_run(vec![
            Card::new(Rank::Two, Suit::Clubs),
            Card::new(Rank::Two, Suit::Hearts),
            Card::new(Rank::King, Suit::Diamonds),
        ]);
        run.jokers.push(Joker::new(JokerKind::Hack));
        let score = run.play(&[0, 1]).unwrap();
        assert_eq!(score.card_chips, 8);
        assert_eq!(score.total_chips, 18.0);
        assert_eq!(score.score, 36.0);
    }

    #[test]
    fn editions_apply_per_retrigger() {
        let mut ace = Card::new(Rank::Ace, Suit::Spades);
        ace.seal = Seal::Red;
        ace.edition = Edition::Foil;
        let mut run = scoring_run(vec![ace]);
        let score = run.play(&[0]).unwrap();
        assert_eq!(score.card_chips, 22);
        assert_eq!(score.total_chips, 127.0);
    }

    #[test]
    fn stone_cards_give_chips_without_rank_chips() {
        let mut stone = Card::new(Rank::Ace, Suit::Spades);
        stone.enhancement = Enhancement::Stone;
        let mut run = scoring_run(vec![stone]);
        let score = run.play(&[0]).unwrap();
        assert_eq!(score.card_chips, 0);
        assert_eq!(score.total_chips, 55.0);
    }

    #[test]
    fn eternal_jokers_cannot_be_sold() {
        let mut run = RunState::new(1);
        run.phase = Phase::Shop;
        let mut joker = Joker::new(JokerKind::Joker);
        joker.stickers.push(Sticker::Eternal);
        run.jokers.push(joker);
        assert!(run.sell_joker(0).is_err());
    }

    #[test]
    fn perishable_jokers_debuff_after_five_rounds() {
        let mut run = RunState::new(1);
        let mut joker = Joker::new(JokerKind::Joker);
        joker.stickers.push(Sticker::Perishable);
        joker.perishable_left = 5;
        run.jokers.push(joker);
        for _ in 0..5 {
            run.complete_blind();
        }
        assert!(run.jokers[0].debuffed);
    }

    #[test]
    fn joker_initial_states_match_catalog() {
        assert_eq!(Joker::new(JokerKind::GrosMichel).state, 15);
        assert_eq!(Joker::new(JokerKind::Cavendish).x_mult, 3.0);
        assert_eq!(Joker::new(JokerKind::Ramen).x_mult, 2.0);
        assert_eq!(Joker::new(JokerKind::Popcorn).state, 20);
        assert_eq!(Joker::new(JokerKind::IceCream).state, 100);
        assert_eq!(Joker::new(JokerKind::TurtleBean).state, 5);
        assert_eq!(Joker::new(JokerKind::Selzer).state, 10);
    }

    #[test]
    fn blueprint_copies_ability_but_not_target_edition() {
        let cards = [Card::new(Rank::Ace, Suit::Spades)];
        let mut score = crate::scoring::score_hand(&cards, &HandLevels::new());
        let base_mult = score.total_mult;
        let mut target = Joker::new(JokerKind::Joker);
        target.edition = Edition::Holographic;
        let jokers = vec![Joker::new(JokerKind::Blueprint), target];
        let mut rng = RunRng::new_native(7);
        apply_jokers_with_context(
            &mut score,
            &cards,
            &jokers,
            &JokerContext::default(),
            &mut rng,
        );
        assert_eq!(score.total_mult, base_mult + 18.0);
    }

    #[test]
    fn hanging_chad_only_retriggers_first_scoring_card() {
        let mut run = RunState::new(1);
        run.jokers.push(Joker::new(JokerKind::HangingChad));
        let cards = [
            Card::new(Rank::Ace, Suit::Spades),
            Card::new(Rank::Ace, Suit::Hearts),
        ];
        let counts = run.compute_retrigger_counts(&cards, &[0, 1]);
        assert_eq!(&counts[..2], &[3, 1]);
    }

    #[test]
    fn baron_counts_kings_held_in_hand() {
        let cards = [Card::new(Rank::Ace, Suit::Spades)];
        let mut score = crate::scoring::score_hand(&cards, &HandLevels::new());
        let base_mult = score.total_mult;
        let context = JokerContext {
            kings_in_hand: 2,
            ..JokerContext::default()
        };
        let jokers = vec![Joker::new(JokerKind::Baron)];
        let mut rng = RunRng::new_native(7);
        apply_jokers_with_context(&mut score, &cards, &jokers, &context, &mut rng);
        assert_eq!(score.total_mult, base_mult * 2.25);
    }

    #[test]
    fn stone_and_steel_jokers_count_full_deck() {
        let cards = [Card::new(Rank::Ace, Suit::Spades)];
        let mut score = crate::scoring::score_hand(&cards, &HandLevels::new());
        let base_chips = score.total_chips;
        let base_mult = score.total_mult;
        let context = JokerContext {
            stone_cards_in_deck: 2,
            steel_cards_in_deck: 3,
            ..JokerContext::default()
        };
        let jokers = vec![
            Joker::new(JokerKind::Stone),
            Joker::new(JokerKind::SteelJoker),
        ];
        let mut rng = RunRng::new_native(7);
        apply_jokers_with_context(&mut score, &cards, &jokers, &context, &mut rng);
        assert_eq!(score.total_chips, base_chips + 50.0);
        assert_eq!(score.total_mult, base_mult * 1.6);
    }

    #[test]
    fn gift_card_increases_sell_values_at_round_end() {
        let mut run = RunState::new(1);
        run.jokers.push(Joker::new(JokerKind::Gift));
        run.jokers.push(Joker::new(JokerKind::Joker));
        run.consumables
            .push(Consumable::new(ConsumableKind::Strength));
        let before = run.jokers[1].sell_value();
        run.complete_blind();
        assert_eq!(run.jokers[1].sell_value(), before + 1);
        assert_eq!(run.consumables[0].sell_value(), 2);
    }

    #[test]
    fn starting_deck_vouchers_are_applied() {
        let magic = RunState::new_with_deck(1, Stake::White, DeckKind::Magic);
        assert_eq!(magic.consumable_slots, MAX_CONSUMABLES + 1);
        assert_eq!(magic.consumables.len(), 2);
        let zodiac = RunState::new_with_deck(1, Stake::White, DeckKind::Zodiac);
        assert_eq!(zodiac.shop_slots, 3);
        assert_eq!(zodiac.tarot_rate, 9.6);
        assert_eq!(zodiac.planet_rate, 9.6);
    }

    #[test]
    fn death_copies_the_right_selected_card() {
        let mut run = RunState::new(1);
        run.phase = Phase::Shop;
        let mut left = Card::new(Rank::Ace, Suit::Spades);
        left.serial_id = 1;
        let mut right = Card::new(Rank::King, Suit::Hearts);
        right.serial_id = 2;
        run.hand = vec![left, right];
        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Death)));
        run.use_consumable(0, &[0, 1]).unwrap();
        assert_eq!(run.hand[0].rank, run.hand[1].rank);
        assert_eq!(run.hand[0].suit, run.hand[1].suit);
        assert_ne!(run.hand[0].serial_id, run.hand[1].serial_id);
    }

    #[test]
    fn telescope_pack_uses_most_played_hand() {
        let mut run = RunState::new(1);
        run.vouchers.push(VoucherKind::Telescope);
        run.hand_play_counts[PokerHand::Pair.index() as usize] = 2;
        run.hand_play_counts[PokerHand::Flush.index() as usize] = 1;
        let pack = run.generate_pack(BoosterKind::CelestialNormal);
        match &pack.options[0] {
            PackOption::Consumable(Consumable {
                kind: ConsumableKind::Planet(hand),
                ..
            }) => assert_eq!(*hand, PokerHand::Pair),
            _ => panic!("expected Planet"),
        }
    }

    #[test]
    fn magic_trick_shop_contains_playing_cards() {
        let mut run = RunState::new(1);
        run.apply_voucher(VoucherKind::MagicTrick);
        run.joker_rate = 0.0;
        run.tarot_rate = 0.0;
        run.planet_rate = 0.0;
        run.spectral_rate = 0.0;
        let shop = run.generate_shop();
        assert!(
            shop.items
                .iter()
                .any(|item| matches!(item.kind, ShopItemKind::Card(_)))
        );
    }

    #[test]
    fn fish_flips_cards_drawn_after_play_not_initial_or_discard() {
        let mut run = RunState::new(1);
        run.boss = BossId::Fish;
        run.blind = BlindKind::Boss;
        run.blind_on_deck = BlindKind::Boss;
        run.select_blind().unwrap();
        run.target_score = 999_999.0;
        assert!(run.hidden_card_serials.is_empty());
        run.discard(&[0]).unwrap();
        assert!(run.hidden_card_serials.is_empty());
        let before_serials: Vec<u32> = run.hand.iter().map(|c| c.serial_id).collect();
        run.play(&[0]).unwrap();
        assert_eq!(run.hidden_card_serials.len(), 1);
        let new_serial = run
            .hand
            .iter()
            .find(|c| !before_serials.contains(&c.serial_id))
            .unwrap()
            .serial_id;
        assert!(run.hidden_card_serials.contains(&new_serial));
    }

    #[test]
    fn arm_permanently_levels_down_the_played_hand() {
        let mut run = RunState::new(1);
        run.boss = BossId::Arm;
        run.blind = BlindKind::Boss;
        run.blind_on_deck = BlindKind::Boss;
        run.hand_levels.set_level(PokerHand::Pair, 2);
        run.select_blind().unwrap();
        run.target_score = 999_999.0;
        run.hand = vec![
            Card::new(Rank::Ace, Suit::Spades),
            Card::new(Rank::Ace, Suit::Hearts),
        ];
        let score = run.play(&[0, 1]).unwrap();
        assert_eq!(score.hand, PokerHand::Pair);
        assert_eq!(run.hand_levels.level(PokerHand::Pair), 1);
    }

    #[test]
    fn house_deals_initial_hand_face_down_without_altering_hand_type() {
        let mut run = RunState::new(1);
        run.boss = BossId::House;
        run.blind = BlindKind::Boss;
        run.blind_on_deck = BlindKind::Boss;
        run.select_blind().unwrap();
        assert_eq!(run.hidden_card_serials.len(), run.hand.len());
        run.target_score = 999_999.0;
        let mut ace_spades = Card::new(Rank::Ace, Suit::Spades);
        ace_spades.serial_id = 901;
        let mut ace_hearts = Card::new(Rank::Ace, Suit::Hearts);
        ace_hearts.serial_id = 902;
        let mut king_clubs = Card::new(Rank::King, Suit::Clubs);
        king_clubs.serial_id = 903;
        run.hand = vec![ace_spades, ace_hearts, king_clubs];
        run.hidden_card_serials = vec![901, 902, 903];
        let score = run.play(&[0, 1]).unwrap();
        assert_eq!(score.hand, PokerHand::Pair);
        assert!(run.hidden_card_serials.contains(&903));
        assert!(!run.hidden_card_serials.contains(&901));
    }

    #[test]
    fn investment_tag_pays_after_boss_and_juggle_is_temporary() {
        let mut run = RunState::new(1);
        run.pending_investment = 1;
        run.blind = BlindKind::Boss;
        let before = run.money;
        run.complete_blind();
        assert_eq!(run.money, before);
        run.continue_run().unwrap();
        assert_eq!(run.money, before + 34);

        let mut run = RunState::new(1);
        let hand_size = run.hand_size;
        run.apply_tag(TagKind::Juggle);
        assert_eq!(run.hand_size, hand_size);
        run.select_blind().unwrap();
        assert_eq!(run.round_hand_size, hand_size + 3);
    }

    #[test]
    fn omelette_challenge_starts_with_five_eggs_and_pays_no_blind_reward() {
        let mut run = RunState::new_challenge(1, "c_omelette_1");
        assert_eq!(run.jokers.len(), 5);
        assert!(run.jokers.iter().all(|joker| joker.kind == JokerKind::Egg));
        let money = run.money;
        run.complete_blind();
        assert_eq!(run.money, money);
    }

    #[test]
    fn jokerless_challenge_has_no_jokers_in_shop() {
        let mut run = RunState::new_challenge(1, "c_jokerless_1");
        assert_eq!(run.joker_slots, 0);
        let shop = run.generate_shop();
        assert!(
            shop.items
                .iter()
                .all(|item| !matches!(item.kind, ShopItemKind::Joker(_)))
        );
    }

    #[test]
    fn double_or_nothing_permanently_debuffs_played_cards() {
        let mut run = RunState::new_challenge(1, "c_double_nothing_1");
        run.select_blind().unwrap();
        run.target_score = 999_999.0;
        run.play(&[0]).unwrap();
        assert_eq!(run.challenge_debuffed_card_ids.len(), 1);
    }

    #[test]
    fn golden_needle_charges_for_discards() {
        let mut run = RunState::new_challenge(1, "c_golden_needle_1");
        run.select_blind().unwrap();
        let money = run.money;
        run.discard(&[0]).unwrap();
        assert_eq!(run.money, money - 1);
    }

    #[test]
    fn endless_continues_past_ante_eight_but_standard_run_wins() {
        let mut endless = RunState::new_endless(1, Stake::White, DeckKind::Red);
        endless.ante = WIN_ANTE;
        endless.blind = BlindKind::Boss;
        endless.complete_blind();
        endless.advance_after_blind(true);
        assert_eq!(endless.ante, WIN_ANTE + 1);
        assert_eq!(endless.phase, Phase::BlindSelect);

        let mut standard = RunState::new(1);
        standard.ante = WIN_ANTE;
        standard.blind = BlindKind::Boss;
        standard.complete_blind();
        assert_eq!(standard.phase, Phase::Win);
    }

    #[test]
    fn challenge_decks_use_their_exact_card_lists() {
        let city = RunState::new_challenge(1, "c_city_1");
        assert_eq!(city.deck.len() + city.hand.len(), 52);
        let mad_world = RunState::new_challenge(1, "c_mad_world_1");
        assert_eq!(mad_world.deck.len() + mad_world.hand.len(), 32);
        let medusa = RunState::new_challenge(1, "c_medusa_1");
        assert_eq!(medusa.deck.len() + medusa.hand.len(), 52);
    }

    #[test]
    fn every_challenge_can_start_a_run() {
        for challenge in ChallengeDefinition::all() {
            let run = RunState::new_challenge(1, &challenge.id);
            assert_eq!(run.phase, Phase::BlindSelect, "{}", challenge.id);
            assert!(run.hand.len() <= run.round_hand_size);
        }
    }

    #[test]
    fn playing_card_golden_vectors_match_lua() {
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("../data/playing_card_golden.json")).unwrap();
        for case in golden["cases"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
            let card = if case["mode"].as_str().unwrap() == "standard" {
                run.random_pack_card()
            } else {
                run.illusion = case["illusion"].as_bool().unwrap();
                run.random_shop_card()
            };
            let rank = match case["rank"].as_str().unwrap() {
                "Jack" => Rank::Jack,
                "Queen" => Rank::Queen,
                "King" => Rank::King,
                "Ace" => Rank::Ace,
                value => Rank::from_value(value.parse().unwrap()).unwrap(),
            };
            let suit = match case["suit"].as_str().unwrap() {
                "Clubs" => Suit::Clubs,
                "Diamonds" => Suit::Diamonds,
                "Hearts" => Suit::Hearts,
                "Spades" => Suit::Spades,
                other => panic!("unknown suit {other}"),
            };
            let enhancement = match case["center"].as_str().unwrap() {
                "c_base" => Enhancement::None,
                "m_bonus" => Enhancement::Bonus,
                "m_mult" => Enhancement::Mult,
                "m_wild" => Enhancement::Wild,
                "m_glass" => Enhancement::Glass,
                "m_steel" => Enhancement::Steel,
                "m_stone" => Enhancement::Stone,
                "m_gold" => Enhancement::Gold,
                "m_lucky" => Enhancement::Lucky,
                other => panic!("unknown center {other}"),
            };
            let edition = match case["edition"].as_str().unwrap() {
                "None" => Edition::None,
                "Negative" => Edition::Negative,
                "Polychrome" => Edition::Polychrome,
                "Holographic" => Edition::Holographic,
                "Foil" => Edition::Foil,
                other => panic!("unknown edition {other}"),
            };
            let seal = match case["seal"].as_str().unwrap() {
                "None" => Seal::None,
                "Gold" => Seal::Gold,
                "Red" => Seal::Red,
                "Blue" => Seal::Blue,
                "Purple" => Seal::Purple,
                other => panic!("unknown seal {other}"),
            };
            assert_eq!(card.rank, rank, "{seed}");
            assert_eq!(card.suit, suit, "{seed}");
            assert_eq!(card.enhancement, enhancement, "{seed}");
            assert_eq!(card.edition, edition, "{seed}");
            assert_eq!(card.seal, seal, "{seed}");
        }
    }

    #[test]
    fn create_card_golden_vectors_match_lua() {
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("../data/create_card_golden.json")).unwrap();
        for case in golden["cases"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let card_type = case["type"].as_str().unwrap();
            let append = case["append"].as_str().unwrap();
            let soulable = case["soulable"].as_bool().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::Gold, DeckKind::Red);
            if let Some(used) = case["used_joker"].as_str() {
                run.mark_used_joker(used);
            }
            if case["showman"].as_bool().unwrap_or(false) {
                run.jokers.push(Joker::new(JokerKind::RingMaster));
                run.mark_used_joker(JokerKind::RingMaster.id());
            }
            match card_type {
                "Joker" => {
                    let joker = if append == "buf" {
                        run.random_pack_joker()
                    } else {
                        run.random_shop_joker()
                    };
                    assert_eq!(joker.kind.id(), case["key"].as_str().unwrap(), "{seed}");
                    let edition = match case["edition"].as_str().unwrap() {
                        "None" => Edition::None,
                        "Negative" => Edition::Negative,
                        "Polychrome" => Edition::Polychrome,
                        "Holographic" => Edition::Holographic,
                        "Foil" => Edition::Foil,
                        other => panic!("unknown edition {other}"),
                    };
                    assert_eq!(joker.edition, edition, "{seed}");
                    assert_eq!(
                        joker.stickers.contains(&Sticker::Eternal),
                        case["eternal"].as_bool().unwrap(),
                        "{seed}"
                    );
                    assert_eq!(
                        joker.stickers.contains(&Sticker::Perishable),
                        case["perishable"].as_bool().unwrap(),
                        "{seed}"
                    );
                    assert_eq!(
                        joker.stickers.contains(&Sticker::Rental),
                        case["rental"].as_bool().unwrap(),
                        "{seed}"
                    );
                }
                "Tarot" => {
                    let kind = run.random_tarot_with_append(append, soulable);
                    assert_eq!(kind.id(), case["key"].as_str().unwrap(), "{seed}");
                }
                "Planet" => {
                    let kind = run.random_planet_with_append(append, soulable);
                    assert_eq!(kind.id(), case["key"].as_str().unwrap(), "{seed}");
                }
                "Spectral" => {
                    let kind = run.random_spectral_with_append(append, soulable);
                    assert_eq!(kind.id(), case["key"].as_str().unwrap(), "{seed}");
                }
                other => panic!("unknown card type {other}"),
            }
        }
    }

    #[test]
    fn strength_wraps_ace_and_death_copies_the_rightmost_card() {
        let mut run = RunState::new(1);
        run.phase = Phase::Shop;
        run.hand = vec![
            Card::new(Rank::Ace, Suit::Spades),
            Card::new(Rank::King, Suit::Hearts),
            Card::new(Rank::Queen, Suit::Clubs),
        ];
        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Strength)));
        run.use_consumable(0, &[0]).unwrap();
        assert_eq!(run.hand[0].rank, Rank::Two);

        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Death)));
        run.use_consumable(0, &[2, 0]).unwrap();
        assert_eq!(run.hand[0], run.hand[2]);
        assert_eq!(run.hand[0].rank, Rank::Queen);
    }

    #[test]
    fn ectoplasm_hand_size_penalty_increases_and_hex_preserves_eternals() {
        let mut run = RunState::new(1);
        run.phase = Phase::Shop;
        run.jokers.push(Joker::new(JokerKind::Joker));
        run.consumables
            .push(Consumable::new(ConsumableKind::Spectral(
                SpectralKind::Ectoplasm,
            )));
        let hand_size = run.hand_size;
        run.use_consumable(0, &[]).unwrap();
        assert_eq!(run.hand_size, hand_size - 1);
        run.jokers.push(Joker::new(JokerKind::Joker));
        run.consumables
            .push(Consumable::new(ConsumableKind::Spectral(
                SpectralKind::Ectoplasm,
            )));
        run.use_consumable(0, &[]).unwrap();
        assert_eq!(run.hand_size, hand_size - 3);
        assert_eq!(run.ecto_minus, 3);

        let mut run = RunState::new(1);
        run.phase = Phase::Shop;
        run.jokers.push(Joker::new(JokerKind::Joker));
        let mut eternal = Joker::new(JokerKind::Joker);
        eternal.edition = Edition::Foil;
        eternal.stickers.push(Sticker::Eternal);
        run.jokers.push(eternal);
        run.consumables
            .push(Consumable::new(ConsumableKind::Spectral(SpectralKind::Hex)));
        run.use_consumable(0, &[]).unwrap();
        assert_eq!(run.jokers.len(), 2);
        assert_eq!(run.jokers[0].edition, Edition::Polychrome);
        assert!(run.jokers[1].stickers.contains(&Sticker::Eternal));
    }

    #[test]
    fn blue_seal_creates_the_planet_for_the_last_hand() {
        let mut run = RunState::new(1);
        run.current_hand_type = Some(PokerHand::Pair);
        let mut card = Card::new(Rank::Ace, Suit::Spades);
        card.seal = Seal::Blue;
        run.hand = vec![card];
        run.complete_blind();
        assert!(
            run.consumables
                .iter()
                .any(|consumable| { consumable.kind == ConsumableKind::Planet(PokerHand::Pair) })
        );
    }

    #[test]
    fn aura_guaranteed_edition_matches_lua_golden_seeds() {
        for (seed, expected) in [
            ("AURA0000", Edition::Holographic),
            ("AURA0001", Edition::Foil),
            ("AURA0002", Edition::Polychrome),
        ] {
            let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
            assert_eq!(run.poll_guaranteed_edition("aura", true), Some(expected));
        }
    }

    #[test]
    fn spectral_created_cards_exclude_stone_and_use_reference_suits() {
        let mut run = RunState::new(1);
        for mode in 0..3 {
            for _ in 0..32 {
                let card = run.random_enhanced_card(mode);
                assert_ne!(card.enhancement, Enhancement::Stone);
                assert!(matches!(
                    card.suit,
                    Suit::Spades | Suit::Hearts | Suit::Diamonds | Suit::Clubs
                ));
            }
        }
    }

    #[test]
    fn held_in_hand_effects_exclude_played_cards() {
        let mut run = RunState::new(1);
        run.phase = Phase::Playing;
        run.target_score = 999_999.0;
        run.hands_left = 4;
        run.round_hand_size = 3;
        run.hand = vec![
            Card::new(Rank::King, Suit::Spades),
            Card::new(Rank::King, Suit::Hearts),
            Card::new(Rank::Ace, Suit::Clubs),
        ];
        run.jokers.push(Joker::new(JokerKind::Baron));
        let score = run.play(&[0, 2]).unwrap();
        assert_eq!(score.total_mult, 1.5);

        let mut run = RunState::new(1);
        run.phase = Phase::Playing;
        run.target_score = 999_999.0;
        run.hands_left = 4;
        run.round_hand_size = 2;
        run.hand = vec![
            Card::new(Rank::Two, Suit::Spades),
            Card::new(Rank::Three, Suit::Hearts),
        ];
        run.jokers.push(Joker::new(JokerKind::RaisedFist));
        let score = run.play(&[0, 1]).unwrap();
        assert_eq!(score.total_mult, 1.0);
    }

    #[test]
    fn boss_golden_vectors_match_lua() {
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("../data/boss_golden.json")).unwrap();
        let pair = || {
            vec![
                Card::new(Rank::Ace, Suit::Spades),
                Card::new(Rank::Ace, Suit::Hearts),
                Card::new(Rank::King, Suit::Clubs),
                Card::new(Rank::Queen, Suit::Diamonds),
                Card::new(Rank::Two, Suit::Spades),
            ]
        };
        let flush = || {
            vec![
                Card::new(Rank::Ace, Suit::Spades),
                Card::new(Rank::King, Suit::Spades),
                Card::new(Rank::Queen, Suit::Spades),
                Card::new(Rank::Jack, Suit::Spades),
                Card::new(Rank::Two, Suit::Spades),
            ]
        };
        for case in golden["cases"].as_array().unwrap() {
            let kind = case["kind"].as_str().unwrap();
            let boss = BossId::from_id(case["boss"].as_str().unwrap()).unwrap();
            match kind {
                "card_debuff" => {
                    let mut run = RunState::new(1);
                    run.boss = boss;
                    run.blind = BlindKind::Boss;
                    let suit = match case["suit"].as_str().unwrap() {
                        "Clubs" => Suit::Clubs,
                        "Diamonds" => Suit::Diamonds,
                        "Hearts" => Suit::Hearts,
                        "Spades" => Suit::Spades,
                        other => panic!("unknown suit {other}"),
                    };
                    let rank = if case["face"].as_bool().unwrap() {
                        Rank::King
                    } else {
                        Rank::Two
                    };
                    let mut card = Card::new(rank, suit);
                    if case["played_this_ante"].as_bool().unwrap() {
                        card.played_this_ante = true;
                    }
                    assert_eq!(
                        run.boss_debuffs_card(card),
                        case["expected"].as_bool().unwrap(),
                        "{} {:?}",
                        case["boss"],
                        card
                    );
                }
                "modify_hand" => {
                    let (chips, mult) = RunState::flint_base_values(
                        case["chips"].as_i64().unwrap(),
                        case["mult"].as_i64().unwrap(),
                    );
                    assert_eq!(chips, case["expected_chips"].as_i64().unwrap());
                    assert_eq!(mult, case["expected_mult"].as_i64().unwrap());
                }
                "debuff_hand" => {
                    let mut run = RunState::new(1);
                    run.boss = boss;
                    run.blind = BlindKind::Boss;
                    run.phase = Phase::Playing;
                    run.hands_left = 4;
                    run.target_score = 999_999.0;
                    let hand_name = case["hand"].as_str().unwrap();
                    let mut cards = if hand_name == "Flush" {
                        flush()
                    } else {
                        pair()
                    };
                    let count = case["card_count"].as_u64().unwrap() as usize;
                    cards.truncate(count);
                    run.round_hand_size = cards.len();
                    run.hand = cards.clone();
                    if case["repeated"].as_bool().unwrap() {
                        run.seen_hands.push(PokerHand::Pair);
                    }
                    if case["mouth_only"].as_bool().unwrap() {
                        run.current_hand_type = Some(PokerHand::Pair);
                    }
                    if boss == BossId::Ox && hand_name == "Pair" {
                        run.hand_play_counts[PokerHand::Pair.index() as usize] = 1;
                    }
                    run.hand_levels
                        .set_level(PokerHand::Pair, case["level"].as_u64().unwrap() as u32);
                    let indices: Vec<usize> = (0..cards.len()).collect();
                    let result = run.play(&indices);
                    if boss == BossId::Psychic || boss == BossId::Eye || boss == BossId::Mouth {
                        let score = result.expect("debuffed hand is playable with 0 score");
                        assert_eq!(
                            score.score == 0.0,
                            case["expected"].as_bool().unwrap(),
                            "{} {} {:?}",
                            case["boss"],
                            hand_name,
                            score
                        );
                    } else if boss == BossId::Arm {
                        assert!(result.is_ok());
                        assert_eq!(
                            run.hand_levels.level(PokerHand::Pair),
                            (case["level"].as_u64().unwrap() as u32)
                                .saturating_sub(1)
                                .max(1)
                        );
                    } else if boss == BossId::Ox {
                        assert!(result.is_ok());
                        assert_eq!(
                            run.money == 0,
                            hand_name == "Pair",
                            "{} money {} seen {:?}",
                            case["boss"],
                            run.money,
                            run.seen_hands
                        );
                    }
                }
                "stay_flipped" => {
                    let mut run =
                        RunState::new_with_deck_balatro("BOSSORACLE", Stake::White, DeckKind::Red);
                    run.boss = boss;
                    run.blind = BlindKind::Boss;
                    run.blind_on_deck = BlindKind::Boss;
                    run.phase = Phase::BlindSelect;
                    if let Some(expected) = case["expected"].as_array() {
                        run.hand = (0..expected.len())
                            .map(|index| {
                                let mut card =
                                    Card::new(Rank::ALL[index % 13], Suit::ALL[(index / 13) % 4]);
                                card.serial_id = index as u32 + 1;
                                card
                            })
                            .collect();
                        run.hand_size = expected.len();
                        run.round_hand_size = expected.len();
                        run.select_blind().unwrap();
                        for (index, value) in expected.iter().enumerate() {
                            assert_eq!(
                                run.is_card_hidden(run.hand[index]),
                                value.as_bool().unwrap(),
                                "wheel {index}"
                            );
                        }
                    } else {
                        let face = case["face"].as_bool().unwrap();
                        let mut card =
                            Card::new(if face { Rank::King } else { Rank::Two }, Suit::Spades);
                        card.serial_id = 1;
                        run.phase = Phase::Playing;
                        run.fish_prepped = case["prepped"].as_bool().unwrap();
                        for _ in 0..case["hands_played"].as_u64().unwrap() {
                            run.seen_hands.push(PokerHand::HighCard);
                        }
                        run.round_discards_used = case["discards_used"].as_u64().unwrap() as u32;
                        run.maybe_flip_drawn_card(card);
                        assert_eq!(
                            run.is_card_hidden(card),
                            case["expected"].as_bool().unwrap(),
                            "{} face {} hands {} discards {}",
                            case["boss"],
                            face,
                            case["hands_played"],
                            case["discards_used"]
                        );
                    }
                }
                "drawn_to_hand" if boss == BossId::FinalBell => {
                    let mut run =
                        RunState::new_with_deck_balatro("BOSSORACLE", Stake::White, DeckKind::Red);
                    run.boss = boss;
                    run.blind = BlindKind::Boss;
                    run.blind_on_deck = BlindKind::Boss;
                    run.phase = Phase::BlindSelect;
                    run.deck.cards.clear();
                    run.hand = (0..8)
                        .map(|index| {
                            let mut card = Card::new(Rank::ALL[index], Suit::Spades);
                            card.serial_id = index as u32 + 1;
                            card
                        })
                        .collect();
                    run.round_hand_size = 8;
                    let expected = case["expected_index"].as_u64().unwrap() as usize;
                    run.select_blind().unwrap();
                    let expected_serial = run.hand[expected].serial_id;
                    assert_eq!(run.forced_card_serial, Some(expected_serial));
                }
                "press_play" if boss == BossId::Tooth => {
                    let mut run = RunState::new(1);
                    run.boss = boss;
                    run.blind = BlindKind::Boss;
                    run.phase = Phase::Playing;
                    run.hands_left = 4;
                    run.target_score = 999_999.0;
                    run.money = 10;
                    run.hand = vec![
                        Card::new(Rank::Ace, Suit::Spades),
                        Card::new(Rank::King, Suit::Hearts),
                        Card::new(Rank::Queen, Suit::Clubs),
                    ];
                    run.round_hand_size = 3;
                    run.play(&[0, 1, 2]).unwrap();
                    assert_eq!(run.money, case["expected_money"].as_i64().unwrap() as i32);
                }
                "press_play" if boss == BossId::Hook => {
                    let mut run =
                        RunState::new_with_deck_balatro("BOSSORACLE", Stake::White, DeckKind::Red);
                    run.boss = boss;
                    run.blind = BlindKind::Boss;
                    run.phase = Phase::Playing;
                    run.hands_left = 4;
                    run.target_score = 999_999.0;
                    run.hand = (0..8)
                        .map(|index| {
                            let mut card = Card::new(Rank::ALL[index], Suit::Spades);
                            card.serial_id = index as u32 + 1;
                            card
                        })
                        .collect();
                    run.round_hand_size = 8;
                    run.play(&[0]).unwrap();
                    let hooked: Vec<u32> = run
                        .discard_pile
                        .iter()
                        .take(2)
                        .map(|card| card.serial_id)
                        .collect();
                    let expected: Vec<u32> = case["expected_indices"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|index| index.as_u64().unwrap() as u32 + 1)
                        .collect();
                    assert_eq!(hooked, expected);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn used_joker_pool_tracks_creation_removal_and_showman() {
        let seed = "USEDJOKER";
        let mut baseline = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
        let first = baseline.random_joker_with_append(Some("sho"), None, false);
        assert!(baseline.used_joker(first.id()));

        let mut without_showman =
            RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
        without_showman.mark_used_joker(first.id());
        let resampled = without_showman.random_joker_with_append(Some("sho"), None, false);
        assert_ne!(resampled, first);

        let mut with_showman = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
        with_showman.mark_used_joker(first.id());
        with_showman.jokers.push(Joker::new(JokerKind::RingMaster));
        let duplicated = with_showman.random_joker_with_append(Some("sho"), None, false);
        assert_eq!(duplicated, first);

        with_showman.jokers.clear();
        with_showman.refresh_used_joker(first.id());
        assert!(!with_showman.used_joker(first.id()));
        let restored = RunState::from_json(&with_showman.to_json()).unwrap();
        assert_eq!(restored.used_jokers, with_showman.used_jokers);
    }

    #[test]
    fn joker_state_golden_vectors_match_lua() {
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("../data/joker_state_golden.json")).unwrap();
        let pair = || {
            vec![
                Card::new(Rank::Ace, Suit::Spades),
                Card::new(Rank::Ace, Suit::Hearts),
                Card::new(Rank::King, Suit::Clubs),
                Card::new(Rank::Queen, Suit::Diamonds),
                Card::new(Rank::Two, Suit::Spades),
            ]
        };
        let straight = || {
            vec![
                Card::new(Rank::Five, Suit::Spades),
                Card::new(Rank::Six, Suit::Hearts),
                Card::new(Rank::Seven, Suit::Clubs),
                Card::new(Rank::Eight, Suit::Diamonds),
                Card::new(Rank::Nine, Suit::Spades),
            ]
        };
        let four_cards = || {
            vec![
                Card::new(Rank::Ace, Suit::Spades),
                Card::new(Rank::Ace, Suit::Hearts),
                Card::new(Rank::King, Suit::Clubs),
                Card::new(Rank::Two, Suit::Spades),
            ]
        };
        for case in golden["cases"].as_array().unwrap() {
            let kind = case["kind"].as_str().unwrap();
            if kind == "stateful" {
                let cards = match case["scenario"].as_str().unwrap() {
                    "straight" => straight(),
                    "four_cards" => four_cards(),
                    _ => pair(),
                };
                let mut score = score_hand(&cards, &HandLevels::new());
                let base_chips = score.total_chips;
                let base_mult = score.total_mult;
                let joker_id = case["joker"].as_str().unwrap();
                let mut joker = Joker::new(JokerKind::from_id(joker_id).unwrap());
                if let Some(mult) = case["ability"].get("mult").and_then(|value| value.as_f64()) {
                    joker.state = mult as i64;
                }
                if let Some(chips) = case["ability"]
                    .get("chips")
                    .and_then(|value| value.as_i64())
                {
                    joker.state = chips;
                }
                if let Some(chips) = case["ability"]
                    .get("extra")
                    .and_then(|value| value.get("chips"))
                    .and_then(|value| value.as_i64())
                {
                    joker.state = chips;
                }
                if let Some(x_mult) = case["ability"]
                    .get("x_mult")
                    .and_then(|value| value.as_f64())
                {
                    joker.x_mult = x_mult;
                }
                if joker_id == "j_idol" {
                    joker.state = 52;
                }
                if joker_id == "j_fortune_teller" {
                    joker.state = 5;
                }
                if joker_id == "j_obelisk" {
                    joker.state = 3;
                }
                let mut context = JokerContext {
                    money: 10,
                    hands_left: 4,
                    discards_left: 3,
                    deck_len: 47,
                    full_deck_len: 52,
                    hand_len: cards.len(),
                    joker_count: 1,
                    joker_slots: if joker_id == "j_stencil" { 3 } else { 5 },
                    consumable_slots: 2,
                    lowest_rank: cards
                        .iter()
                        .map(|card| card.rank)
                        .min()
                        .map(Rank::value)
                        .unwrap_or(0),
                    face_cards_in_hand: cards
                        .iter()
                        .filter(|card| matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King))
                        .count(),
                    kings_in_hand: cards.iter().filter(|card| card.rank == Rank::King).count(),
                    queens_in_hand: cards.iter().filter(|card| card.rank == Rank::Queen).count(),
                    steel_cards_in_deck: case["ability"]
                        .get("steel_tally")
                        .and_then(|value| value.as_u64())
                        .unwrap_or(0) as usize,
                    stone_cards_in_deck: case["ability"]
                        .get("stone_tally")
                        .and_then(|value| value.as_u64())
                        .unwrap_or(0) as usize,
                    enhanced_cards_in_deck: 16,
                    last_hand_type: Some(score.hand),
                    hands_played_this_round: 1,
                    current_hand_played_this_round: 1,
                    current_hand_played_total: 1,
                    last_hand_card_count: cards.len(),
                    last_hand_had_ace: cards.iter().any(|card| card.rank == Rank::Ace),
                    last_hand_had_face: cards
                        .iter()
                        .any(|card| matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King)),
                    hand_repeated: false,
                    probability_multiplier: 1.0,
                    all_cards_black: cards
                        .iter()
                        .all(|card| matches!(card.suit, Suit::Spades | Suit::Clubs)),
                    all_cards_hearts: cards.iter().all(|card| card.suit == Suit::Hearts),
                    pareidolia: false,
                    retrigger_counts: [1; 5],
                    first_hand: false,
                    last_hand: false,
                    most_played_hand: if joker_id == "j_obelisk" {
                        PokerHand::Flush
                    } else {
                        PokerHand::Pair
                    },
                    ..JokerContext::default()
                };
                let mut jokers = vec![joker];
                if joker_id == "j_swashbuckler" {
                    for _ in 0..7 {
                        let mut other = Joker::new(JokerKind::Joker);
                        other.debuffed = true;
                        jokers.push(other);
                    }
                    context.joker_count = jokers.len();
                    context.joker_slots = 10;
                }
                if joker_id == "j_stencil" {
                    assert_eq!(context.joker_slots, 3);
                    assert_eq!(context.joker_count, 1);
                }
                let mut rng = RunRng::new_balatro("STATEORACLE");
                apply_jokers_with_context(&mut score, &cards, &jokers, &context, &mut rng);
                assert_eq!(
                    score.total_chips,
                    base_chips + case["chips"].as_i64().unwrap() as f64,
                    "{}",
                    joker_id
                );
                assert!(
                    (score.total_mult
                        - (base_mult + case["mult"].as_f64().unwrap())
                            * case["xmult"].as_f64().unwrap())
                    .abs()
                        < 1e-9,
                    "{} actual {} expected {}",
                    joker_id,
                    score.total_mult,
                    (base_mult + case["mult"].as_f64().unwrap()) * case["xmult"].as_f64().unwrap()
                );
            } else if kind == "copy" {
                let cards = pair();
                let mut score = score_hand(&cards, &HandLevels::new());
                let base_mult = score.total_mult;
                let ids = case["jokers"].as_array().unwrap();
                let jokers: Vec<Joker> = ids
                    .iter()
                    .map(|id| Joker::new(JokerKind::from_id(id.as_str().unwrap()).unwrap()))
                    .collect();
                let context = JokerContext {
                    joker_count: jokers.len(),
                    joker_slots: 5,
                    ..JokerContext::default()
                };
                let mut rng = RunRng::new_balatro("COPYORACLE");
                apply_jokers_with_context(&mut score, &cards, &jokers, &context, &mut rng);
                let factor = if ids.iter().any(|id| id == "j_four_fingers") {
                    0.0
                } else if ids.len() == 3 {
                    3.0
                } else {
                    2.0
                };
                assert!(
                    (score.total_mult - (base_mult + case["mult"].as_f64().unwrap() * factor))
                        .abs()
                        < 1e-9,
                    "{ids:?} actual {} expected {}",
                    score.total_mult,
                    base_mult + case["mult"].as_f64().unwrap() * factor
                );
            } else if kind == "probability" {
                let mut run = RunState::new(1);
                run.jokers.push(Joker::new(JokerKind::Oops));
                assert_eq!(
                    run.probability_multiplier() as f64,
                    case["added"]["normal"].as_f64().unwrap()
                );
                run.jokers.clear();
                assert_eq!(
                    run.probability_multiplier() as f64,
                    case["removed"]["normal"].as_f64().unwrap()
                );
            } else if kind == "retrigger" {
                let joker_id = case["joker"].as_str().unwrap();
                let mut run = RunState::new(1);
                run.jokers
                    .push(Joker::new(JokerKind::from_id(joker_id).unwrap()));
                run.hands_left = if joker_id == "j_dusk" {
                    1
                } else {
                    case["hands_left"].as_u64().unwrap() as u32
                };
                let rank = Rank::from_value(case["rank"].as_u64().unwrap() as u8).unwrap();
                let cards = [Card::new(rank, Suit::Spades)];
                if joker_id == "j_mime" {
                    let mut steel = Card::new(Rank::Two, Suit::Hearts);
                    steel.enhancement = Enhancement::Steel;
                    run.hand = vec![cards[0], steel];
                    run.phase = Phase::Playing;
                    run.target_score = 1_000_000.0;
                    let base_mult = score_hand(&cards, &HandLevels::new()).total_mult;
                    let score = run.play(&[0]).unwrap();
                    assert_eq!(score.total_mult, base_mult * 2.25);
                } else {
                    let counts = run.compute_retrigger_counts(&cards, &[0]);
                    assert_eq!(
                        counts[0],
                        1 + case["repetitions"].as_u64().unwrap() as usize
                    );
                }
            }
        }
    }

    #[test]
    fn create_card_sequences_match_lua() {
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("../data/create_card_sequence_golden.json")).unwrap();
        for case in golden["cases"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let card_type = case["type"].as_str().unwrap();
            let append = case["append"].as_str().unwrap();
            let soulable = case["soulable"].as_bool().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::Gold, DeckKind::Red);
            for expected in case["cards"].as_array().unwrap() {
                let (key, edition, eternal, perishable, rental) = match card_type {
                    "Joker" => {
                        let joker = if append == "buf" {
                            run.random_pack_joker()
                        } else {
                            run.random_shop_joker()
                        };
                        (
                            joker.kind.id().to_string(),
                            joker.edition,
                            joker.stickers.contains(&Sticker::Eternal),
                            joker.stickers.contains(&Sticker::Perishable),
                            joker.stickers.contains(&Sticker::Rental),
                        )
                    }
                    "Tarot" => {
                        let kind = run.random_tarot_with_append(append, soulable);
                        (kind.id().to_string(), Edition::None, false, false, false)
                    }
                    "Planet" => {
                        let kind = run.random_planet_with_append(append, soulable);
                        (kind.id().to_string(), Edition::None, false, false, false)
                    }
                    "Spectral" => {
                        let kind = run.random_spectral_with_append(append, soulable);
                        (kind.id().to_string(), Edition::None, false, false, false)
                    }
                    other => panic!("unknown card type {other}"),
                };
                assert_eq!(key, expected["key"].as_str().unwrap(), "{seed} {card_type}");
                let expected_edition = match expected["edition"].as_str().unwrap() {
                    "None" => Edition::None,
                    "Negative" => Edition::Negative,
                    "Polychrome" => Edition::Polychrome,
                    "Holographic" => Edition::Holographic,
                    "Foil" => Edition::Foil,
                    other => panic!("unknown edition {other}"),
                };
                assert_eq!(edition, expected_edition, "{seed} {card_type}");
                assert_eq!(eternal, expected["eternal"].as_bool().unwrap(), "{seed}");
                assert_eq!(
                    perishable,
                    expected["perishable"].as_bool().unwrap(),
                    "{seed}"
                );
                assert_eq!(rental, expected["rental"].as_bool().unwrap(), "{seed}");
            }
            let mut used = run.used_jokers.clone();
            used.retain(|key| key != "c_base" && key != "e_base");
            used.sort();
            let expected_used: Vec<String> = case["used_jokers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_string())
                .collect();
            assert_eq!(used, expected_used, "{seed}");
        }
    }

    #[test]
    fn shop_reroll_and_pack_skip_clean_unowned_keys() {
        let mut run = RunState::new_with_deck_balatro("LIFECYCLE", Stake::White, DeckKind::Red);
        run.phase = Phase::Shop;
        run.money = 100;
        let old = [run.random_shop_joker(), run.random_shop_joker()];
        run.shop = Some(ShopState {
            items: old
                .iter()
                .cloned()
                .map(|joker| ShopItem {
                    kind: ShopItemKind::Joker(joker),
                    cost: 5,
                    couponed: false,
                })
                .collect(),
            reroll_cost: 5,
            free_rerolls: 0,
        });
        run.reroll().unwrap();
        for joker in &old {
            let still_present = run.jokers.iter().any(|current| current.kind == joker.kind)
                || run.shop.as_ref().unwrap().items.iter().any(|item| {
                    matches!(&item.kind, ShopItemKind::Joker(current) if current.kind == joker.kind)
                });
            assert_eq!(run.used_joker(joker.kind.id()), still_present);
        }

        let mut run = RunState::new_with_deck_balatro("PACKLIFECYCLE", Stake::White, DeckKind::Red);
        run.phase = Phase::PackOpen;
        let pack = run.generate_pack(BoosterKind::BuffoonNormal);
        let keys: Vec<&'static str> = pack
            .options
            .iter()
            .filter_map(|option| match option {
                PackOption::Joker(joker) => Some(joker.kind.id()),
                PackOption::Consumable(consumable) => Some(consumable.kind.id()),
                PackOption::Card(_) => None,
            })
            .collect();
        run.pack = Some(pack);
        run.skip_pack().unwrap();
        for key in keys {
            assert!(!run.used_joker(key));
        }
    }

    #[test]
    fn shop_rarity_edition_and_sticker_golden_vectors_match_lua() {
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("../data/shop_rng_golden.json")).unwrap();
        for case in golden["rarity"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
            let first = JokerKind::from_id(case["first"].as_str().unwrap()).unwrap();
            run.jokers.push(Joker::new(first));
            run.mark_used_joker(first.id());
            let resampled = run.random_joker_with_append(Some("sho"), None, false);
            assert_eq!(
                resampled.id(),
                case["resampled"].as_str().unwrap(),
                "{seed}"
            );
        }
        for case in golden["editions"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
            let edition = run.poll_edition(case["key"].as_str().unwrap());
            let expected = match case["edition"].as_str().unwrap() {
                "Negative" => Some(Edition::Negative),
                "Polychrome" => Some(Edition::Polychrome),
                "Holographic" => Some(Edition::Holographic),
                "Foil" => Some(Edition::Foil),
                "None" => None,
                other => panic!("unknown edition {other}"),
            };
            assert_eq!(edition, expected, "{seed}");
        }
        for case in golden["stickers"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::Gold, DeckKind::Red);
            let mut joker = Joker::new(JokerKind::Joker);
            run.apply_stake_stickers(&mut joker, false);
            let expected = match case["sticker"].as_str().unwrap() {
                "Eternal" => Sticker::Eternal,
                "Perishable" => Sticker::Perishable,
                "Rental" => Sticker::Rental,
                other => panic!("unknown sticker {other}"),
            };
            assert!(joker.stickers.contains(&expected), "{seed}");
        }
        for case in golden["categories"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
            let category = match run.random_shop_main_kind() {
                ShopItemKind::Joker(_) => "Joker",
                ShopItemKind::Consumable(Consumable {
                    kind: ConsumableKind::Tarot(_),
                    ..
                }) => "Tarot",
                ShopItemKind::Consumable(Consumable {
                    kind: ConsumableKind::Planet(_),
                    ..
                }) => "Planet",
                ShopItemKind::Consumable(Consumable {
                    kind: ConsumableKind::Spectral(_),
                    ..
                }) => "Spectral",
                ShopItemKind::Card(_) => "PlayingCard",
                ShopItemKind::Pack(_) | ShopItemKind::Voucher(_) => unreachable!(),
            };
            assert_eq!(category, case["category"].as_str().unwrap(), "{seed}");
        }
        for case in golden["boosters"].as_array().unwrap() {
            let seed = case["seed"].as_str().unwrap();
            let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
            assert_eq!(
                run.random_booster().id(),
                case["booster"].as_str().unwrap(),
                "{seed}"
            );
        }
    }

    #[test]
    fn pareidolia_treats_all_ranks_as_face_cards() {
        let mut run = RunState::new(42);
        run.jokers.push(Joker::new(JokerKind::Pareidolia));
        run.jokers.push(Joker::new(JokerKind::SockAndBuskin));
        run.jokers.push(Joker::new(JokerKind::Faceless));
        run.jokers.push(Joker::new(JokerKind::RideTheBus));
        run.jokers[3].state = 5;
        run.jokers.push(Joker::new(JokerKind::MidasMask));

        assert!(run.card_is_face(Card::new(Rank::Two, Suit::Clubs)));
        assert!(run.card_is_face(Card::new(Rank::Seven, Suit::Hearts)));
        assert!(run.card_is_face(Card::new(Rank::King, Suit::Spades)));
        assert!(run.card_is_face(Card::new(Rank::Ace, Suit::Diamonds)));

        // The Plant should debuff non-face ranks too when Pareidolia is active.
        run.blind = BlindKind::Boss;
        run.boss = BossId::Plant;
        assert!(run.boss_debuffs_card(Card::new(Rank::Four, Suit::Clubs)));
        assert!(run.boss_debuffs_card(Card::new(Rank::Queen, Suit::Hearts)));

        // Faceless Joker pays $5 when discarding 3 numbered cards with Pareidolia.
        run.blind = BlindKind::Small;
        run.phase = Phase::Playing;
        run.hands_left = 4;
        run.discards_left = 3;
        run.target_score = 10_000.0;
        run.money = 10;
        run.hand = vec![
            Card::new(Rank::Two, Suit::Clubs),
            Card::new(Rank::Three, Suit::Hearts),
            Card::new(Rank::Four, Suit::Spades),
            Card::new(Rank::Nine, Suit::Diamonds),
            Card::new(Rank::King, Suit::Clubs),
        ];
        run.discard(&[0, 1, 2]).unwrap();
        assert_eq!(run.money, 15);

        // Playing a numbered card retriggers via Sock and Buskin, resets Ride the Bus, and turns Gold via Midas Mask.
        run.hand = vec![Card::new(Rank::Five, Suit::Hearts)];
        let score = run.play(&[0]).unwrap();
        // High Card (5 chips) + Five (5 chips) + SockAndBuskin retrigger (5 chips) = 15 chips * 1 mult.
        assert_eq!(score.total_chips, 15.0);
        assert_eq!(run.jokers[3].state, 0);
        assert_eq!(
            run.discard_pile.last().unwrap().enhancement,
            Enhancement::Gold
        );
    }

    #[test]
    fn observation_exposes_hand_levels_and_pending_pack_consumable() {
        let mut run = RunState::new(7);
        run.hand_levels.level_up(PokerHand::Pair);
        run.hand_levels.level_up(PokerHand::Pair);
        run.hand_levels.level_up(PokerHand::Flush);
        let initial_obs = run.observation();
        assert_eq!(initial_obs["hand_levels"]["Pair"], 3);
        assert_eq!(initial_obs["hand_levels"]["Flush"], 2);
        assert_eq!(initial_obs["hand_levels"]["High Card"], 1);
        assert!(initial_obs["pending_pack_consumable"].is_null());

        run.phase = Phase::PackOpen;
        run.hand = vec![
            Card::new(Rank::Two, Suit::Clubs),
            Card::new(Rank::Three, Suit::Hearts),
        ];
        run.pack = Some(PackState {
            kind: BoosterKind::ArcanaNormal,
            options: vec![PackOption::Consumable(Consumable::new(
                ConsumableKind::Tarot(TarotKind::Death),
            ))],
            picks_left: 1,
            picked: Vec::new(),
        });
        run.open_pack(0).unwrap();
        assert_eq!(run.phase, Phase::PackTarget);
        let target_obs = run.observation();
        assert_eq!(target_obs["pending_pack_consumable"]["option_index"], 0);
        assert_eq!(target_obs["pending_pack_consumable"]["name"], "Death");
    }

    #[test]
    fn ante_eight_selects_showdown_boss_without_panicking() {
        let mut rng = RunRng::new_native(7);
        let mut used = BTreeMap::new();
        let boss = RunState::random_boss(&mut rng, 8, None, &mut used);
        assert!(boss.definition().showdown);
    }

    #[test]
    fn endless_target_score_handles_high_antes_without_overflow() {
        for ante in [8, 12, 15, 20, 30, 39] {
            let base = RunState::ante_base_chips(ante, 2);
            assert!(base > 0.0);
        }
        let mut run = RunState::new_endless(1, Stake::Gold, DeckKind::Plasma);
        run.ante = 18;
        run.blind_ante = 18;
        run.blind = BlindKind::Boss;
        run.boss = BossId::FinalVessel;
        let target = run.compute_target_score();
        assert!(target.is_finite() && target > 1e20);
    }

    #[test]
    fn perkeo_cash_out_with_empty_consumables_does_not_panic() {
        let mut run = RunState::new(7);
        run.phase = Phase::Shop;
        run.shop = Some(run.generate_shop());
        run.jokers.push(Joker::new(JokerKind::Perkeo));
        run.consumables.clear();
        run.cash_out().unwrap();
        assert_eq!(run.phase, Phase::BlindSelect);
    }

    #[test]
    fn skip_tag_pack_returns_to_blind_select_and_draws_hand_for_arcana() {
        let mut run = RunState::new(7);
        run.small_tag = Some(TagKind::Charm);
        run.skip_blind().unwrap();
        assert_eq!(run.phase, Phase::PackOpen);
        assert_eq!(run.pack.as_ref().unwrap().kind, BoosterKind::ArcanaMega);
        assert!(!run.hand.is_empty());
        run.skip_pack().unwrap();
        assert_eq!(run.phase, Phase::BlindSelect);
        assert!(run.hand.is_empty());
        assert_eq!(run.deck.len(), 52);
    }

    #[test]
    fn playing_phase_supports_consumables_selling_reordering_and_endless_continue() {
        let mut run = RunState::new(42);
        run.select_blind().unwrap();
        run.target_score = 100_000.0;
        run.jokers.push(Joker::new(JokerKind::Joker));
        run.jokers.push(Joker::new(JokerKind::Blueprint));
        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Death)));

        // Reorder jokers so Blueprint is left of Joker.
        run.move_joker(1, 0).unwrap();
        assert_eq!(run.jokers[0].kind, JokerKind::Blueprint);
        assert_eq!(run.jokers[1].kind, JokerKind::Joker);

        // Move highest card (index 0) to index 1 so Death copies index 1 (high) onto index 0 (low).
        let high_card = run.hand[0];
        let low_card = run.hand[1];
        run.move_hand_card(0, 1).unwrap();
        assert_eq!(run.hand[0], low_card);
        assert_eq!(run.hand[1], high_card);
        run.use_consumable(0, &[0, 1]).unwrap();
        assert_eq!(run.hand[0].rank, high_card.rank);
        assert_eq!(run.hand[0].suit, high_card.suit);
        assert!(run.consumables.is_empty());

        // Sell a consumable and a joker during Playing phase.
        run.consumables
            .push(Consumable::new(ConsumableKind::Planet(PokerHand::Pair)));
        let money_before = run.money;
        run.sell_consumable(0).unwrap();
        assert!(run.money > money_before);
        let money_after_cons = run.money;
        run.sell_joker(0).unwrap();
        assert!(run.money > money_after_cons);

        // Transition from Phase::Win into Endless mode.
        run.ante = WIN_ANTE;
        run.blind = BlindKind::Boss;
        run.target_score = 1.0;
        run.play(&[0]).unwrap();
        assert_eq!(run.phase, Phase::Win);
        run.enter_endless().unwrap();
        assert!(run.endless);
        assert_eq!(run.phase, Phase::RoundEnd);
    }

    #[test]
    fn buy_and_use_works_at_full_consumable_slots_and_negative_joker_at_full_slots() {
        let mut run = RunState::new(7);
        run.phase = Phase::Shop;
        run.money = 50;
        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Hermit)));
        run.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Hermit)));
        for _ in 0..run.joker_slots {
            run.jokers.push(Joker::new(JokerKind::Joker));
        }
        let mut neg_joker = Joker::new(JokerKind::GreedyJoker);
        neg_joker.edition = Edition::Negative;
        run.shop = Some(ShopState {
            items: vec![
                ShopItem {
                    kind: ShopItemKind::Consumable(Consumable::new(ConsumableKind::Planet(
                        PokerHand::Pair,
                    ))),
                    cost: 3,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Joker(neg_joker),
                    cost: 5,
                    couponed: false,
                },
            ],
            reroll_cost: 5,
            free_rerolls: 0,
        });
        run.buy_and_use(0, &[]).unwrap();
        assert_eq!(run.hand_levels.level(PokerHand::Pair), 2);
        assert_eq!(run.consumables.len(), 2);
        run.buy(0).unwrap();
        assert_eq!(run.jokers.len(), 6);
        assert_eq!(run.joker_slots, 6);
    }

    #[test]
    fn deck_exhaustion_mid_round_does_not_reshuffle_discard_pile() {
        let mut run = RunState::new(7);
        run.select_blind().unwrap();
        run.target_score = 1_000_000.0;
        run.deck.cards.clear();
        run.discard_pile.push(Card::new(Rank::Ace, Suit::Spades));
        run.hand = vec![Card::new(Rank::Two, Suit::Clubs)];
        run.play(&[0]).unwrap();
        assert_eq!(run.phase, Phase::GameOver);
        assert!(run.hand.is_empty());
    }

    #[test]
    fn interleaved_hiker_retriggers_persist_and_photograph_smiley_order_matters() {
        let mut king = Card::new(Rank::King, Suit::Spades);
        king.seal = Seal::Red;
        king.serial_id = 101;
        let mut run = scoring_run(vec![king]);
        run.jokers.push(Joker::new(JokerKind::Hiker));
        run.jokers.push(Joker::new(JokerKind::Smiley));
        run.jokers.push(Joker::new(JokerKind::Photograph));
        let score = run.play(&[0]).unwrap();
        // High Card L1 = 5 chips, 1 mult.
        // Trigger 1: +10 card chips -> Hiker adds +5 to card.bonus_chips (now 5); Smiley +5 mult -> 6; Photograph x2 -> 12.
        // Trigger 2: +15 card chips -> Hiker adds +5 to card.bonus_chips (now 10); Smiley +5 mult -> 17; Photograph x2 -> 34.
        assert_eq!(score.total_chips, 30.0);
        assert_eq!(score.total_mult, 34.0);
        assert_eq!(run.discard_pile.last().unwrap().bonus_chips, 10);

        // Reversing Smiley & Photograph order changes mult: (1*2 + 5) = 7, then (7*2 + 5) = 19.
        let mut king2 = Card::new(Rank::King, Suit::Spades);
        king2.seal = Seal::Red;
        let mut run2 = scoring_run(vec![king2]);
        run2.jokers.push(Joker::new(JokerKind::Photograph));
        run2.jokers.push(Joker::new(JokerKind::Smiley));
        let score2 = run2.play(&[0]).unwrap();
        assert_eq!(score2.total_mult, 19.0);
    }

    #[test]
    fn royal_flush_shares_straight_flush_level_and_observatory_stacks() {
        let mut run = scoring_run(vec![
            Card::new(Rank::Ten, Suit::Spades),
            Card::new(Rank::Jack, Suit::Spades),
            Card::new(Rank::Queen, Suit::Spades),
            Card::new(Rank::King, Suit::Spades),
            Card::new(Rank::Ace, Suit::Spades),
        ]);
        run.hand_levels.level_up(PokerHand::StraightFlush);
        assert_eq!(run.hand_levels.level(PokerHand::RoyalFlush), 2);
        run.observatory = true;
        run.consumables.push(Consumable::new(ConsumableKind::Planet(
            PokerHand::StraightFlush,
        )));
        run.consumables.push(Consumable::new(ConsumableKind::Planet(
            PokerHand::StraightFlush,
        )));
        let score = run.play(&[0, 1, 2, 3, 4]).unwrap();
        assert_eq!(score.hand, PokerHand::RoyalFlush);
        assert_eq!(score.level, 2);
        // L2 Straight Flush base mult = 12, stacked Observatory x1.5^2 = 27.0.
        assert!((score.total_mult - 27.0).abs() < 1e-9);
    }

    #[test]
    fn glass_shatter_removes_exact_card_index_and_does_not_scale_campfire() {
        let mut glass_ace = Card::new(Rank::Ace, Suit::Hearts);
        glass_ace.enhancement = Enhancement::Glass;
        glass_ace.serial_id = 555;
        let mut run = scoring_run(vec![
            Card::new(Rank::Two, Suit::Clubs),
            Card::new(Rank::Three, Suit::Diamonds),
            Card::new(Rank::Ace, Suit::Spades),
            glass_ace,
            Card::new(Rank::Four, Suit::Clubs),
        ]);
        // Two Oops! All 6s => 4x probability => 100% Glass break.
        run.jokers.push(Joker::new(JokerKind::Oops));
        run.jokers.push(Joker::new(JokerKind::Oops));
        run.jokers.push(Joker::new(JokerKind::Glass));
        run.jokers.push(Joker::new(JokerKind::Campfire));
        run.play(&[0, 1, 2, 3, 4]).unwrap();
        assert_eq!(run.stats.glass_broken, 1);
        assert!(run.discard_pile.iter().all(|c| c.serial_id != 555));
        assert_eq!(run.discard_pile.len(), 4);
        assert!((run.jokers[2].x_mult - 1.75).abs() < 1e-9);
        assert!((run.jokers[3].x_mult - 1.0).abs() < 1e-9);
    }

    #[test]
    fn midas_mask_and_vampire_respect_left_to_right_order() {
        let mut run1 = scoring_run(vec![Card::new(Rank::King, Suit::Spades)]);
        run1.jokers.push(Joker::new(JokerKind::MidasMask));
        run1.jokers.push(Joker::new(JokerKind::Vampire));
        run1.play(&[0]).unwrap();
        assert!((run1.jokers[1].x_mult - 1.1).abs() < 1e-9);
        assert_eq!(
            run1.discard_pile.last().unwrap().enhancement,
            Enhancement::None
        );

        let mut run2 = scoring_run(vec![Card::new(Rank::King, Suit::Spades)]);
        run2.jokers.push(Joker::new(JokerKind::Vampire));
        run2.jokers.push(Joker::new(JokerKind::MidasMask));
        run2.play(&[0]).unwrap();
        assert!((run2.jokers[0].x_mult - 1.0).abs() < 1e-9);
        assert_eq!(
            run2.discard_pile.last().unwrap().enhancement,
            Enhancement::Gold
        );
    }

    #[test]
    fn dna_copies_into_hand_before_scoring_and_blueprint_copies_burglar() {
        let mut steel_king = Card::new(Rank::King, Suit::Spades);
        steel_king.enhancement = Enhancement::Steel;
        steel_king.serial_id = 77;
        let mut run = scoring_run(vec![steel_king]);
        run.jokers.push(Joker::new(JokerKind::Dna));
        let score = run.play(&[0]).unwrap();
        // DNA copies Steel King into hand BEFORE scoring, so held Steel triggers x1.5 on the same hand!
        assert!((score.total_mult - 1.5).abs() < 1e-9);
        assert!(
            run.hand
                .iter()
                .any(|c| c.rank == Rank::King && c.enhancement == Enhancement::Steel)
        );

        let mut run2 = RunState::new(1);
        run2.jokers.push(Joker::new(JokerKind::Blueprint));
        run2.jokers.push(Joker::new(JokerKind::Burglar));
        let orig_base_hands = run2.base_hands;
        run2.select_blind().unwrap();
        assert_eq!(run2.base_hands, orig_base_hands);
        assert_eq!(run2.hands_left, orig_base_hands + 6);
        assert_eq!(run2.discards_left, 0);
    }

    #[test]
    fn obelisk_ties_red_card_skip_ramen_self_destruct_and_mr_bones_save() {
        let mut run = scoring_run(vec![
            Card::new(Rank::Ace, Suit::Spades),
            Card::new(Rank::Ace, Suit::Hearts),
        ]);
        run.hand_play_counts[PokerHand::Flush.index() as usize] = 3;
        run.hand_play_counts[PokerHand::Pair.index() as usize] = 2;
        run.jokers.push(Joker::new(JokerKind::Obelisk));
        run.play(&[0, 1]).unwrap();
        // Pair goes 2 -> 3 (ties Flush=3, not strictly greater) => Obelisk scales (+0.2x)!
        assert!((run.jokers[0].x_mult - 1.2).abs() < 1e-9);
        run.hand = vec![
            Card::new(Rank::King, Suit::Spades),
            Card::new(Rank::King, Suit::Hearts),
        ];
        run.play(&[0, 1]).unwrap();
        // Pair goes 3 -> 4 (strictly > Flush=3) => Obelisk resets to 1.0x!
        assert!((run.jokers[0].x_mult - 1.0).abs() < 1e-9);

        // Red Card scales on PackSkipped.
        run.phase = Phase::PackOpen;
        run.jokers.push(Joker::new(JokerKind::RedCard));
        run.pack = Some(run.generate_pack(BoosterKind::BuffoonNormal));
        run.skip_pack().unwrap();
        assert_eq!(run.jokers.last().unwrap().state, 3);

        // Ramen self-destructs at <= 1.0x.
        let mut run_ramen = RunState::new(1);
        run_ramen.select_blind().unwrap();
        let mut ramen = Joker::new(JokerKind::Ramen);
        ramen.x_mult = 1.02;
        run_ramen.jokers.push(ramen);
        run_ramen.discard(&[0, 1]).unwrap();
        assert!(run_ramen.jokers.is_empty());

        // Mr. Bones saves at >= 25% target and pays $0 blind reward.
        let mut run_bones = RunState::new(1);
        run_bones.select_blind().unwrap();
        run_bones.hands_left = 1;
        run_bones.target_score = 100.0;
        run_bones.round_score = 25.0;
        run_bones.money = 0;
        run_bones.jokers.push(Joker::new(JokerKind::MrBones));
        run_bones.play(&[0]).unwrap();
        assert_eq!(run_bones.phase, Phase::RoundEnd);
        assert!(run_bones.jokers.is_empty());
        assert!(run_bones.saved_by_mr_bones);
        assert_eq!(run_bones.blind_reward(), 0);
    }

    #[test]
    fn perishable_expiration_reverts_passive_once_and_to_the_moon_respects_cap() {
        let mut run = RunState::new(1);
        let mut juggler = Joker::new(JokerKind::Juggler);
        juggler.stickers.push(Sticker::Perishable);
        juggler.perishable_left = 1;
        run.add_joker(juggler);
        assert_eq!(run.hand_size, 9);
        run.complete_blind();
        assert!(run.jokers[0].debuffed);
        assert_eq!(run.hand_size, 8);
        // Selling the already-expired Perishable Juggler must NOT subtract hand size again.
        run.sell_joker(0).unwrap();
        assert_eq!(run.hand_size, 8);

        // Two To the Moon with $40 and interest_cap = 25 => 3 * 5 = $15 interest; Golden doesn't inflate interest.
        let mut run2 = RunState::new(1);
        run2.phase = Phase::RoundEnd;
        run2.blind = BlindKind::Small;
        run2.money = 24;
        run2.hands_left = 0;
        run2.discards_left = 0;
        run2.jokers.push(Joker::new(JokerKind::ToTheMoon));
        run2.jokers.push(Joker::new(JokerKind::ToTheMoon));
        run2.jokers.push(Joker::new(JokerKind::Golden));
        run2.continue_run().unwrap();
        // Base $24 => 4 interest brackets * 3 = $12 interest + $3 Small + $4 Golden = $19 gain => $43.
        assert_eq!(run2.money, 43);
    }

    #[test]
    fn boss_blinds_serpent_leaf_heart_luchador_showdown_acorn_and_psychic_parity() {
        // 1. Serpent draws exactly 3 cards after play/discard, not refill-to-8 + 3.
        let mut serpent = RunState::new(1);
        serpent.boss = BossId::Serpent;
        serpent.blind = BlindKind::Boss;
        serpent.blind_on_deck = BlindKind::Boss;
        serpent.select_blind().unwrap();
        serpent.target_score = 999_999.0;
        assert_eq!(serpent.hand.len(), 8);
        serpent.discard(&[0, 1, 2, 3, 4]).unwrap();
        assert_eq!(serpent.hand.len(), 6); // 8 - 5 + 3 = 6!
        serpent.play(&[0]).unwrap();
        assert_eq!(serpent.hand.len(), 8); // 6 - 1 + 3 = 8!

        // 2. Verdant Leaf is per-blind (prior shop sell doesn't disable it; selling during blind does).
        let mut leaf = RunState::new(1);
        leaf.stats.jokers_sold = 5;
        leaf.boss = BossId::FinalLeaf;
        leaf.blind = BlindKind::Boss;
        leaf.blind_on_deck = BlindKind::Boss;
        leaf.jokers.push(Joker::new(JokerKind::Joker));
        leaf.select_blind().unwrap();
        assert!(leaf.hand.iter().all(|c| c.debuffed));
        leaf.sell_joker(0).unwrap();
        assert!(leaf.boss_disabled());
        assert!(leaf.hand.iter().all(|c| !c.debuffed));

        // 3. Crimson Heart preserves expired Perishable Joker.
        let mut heart = RunState::new(1);
        heart.boss = BossId::FinalHeart;
        heart.blind = BlindKind::Boss;
        heart.blind_on_deck = BlindKind::Boss;
        let mut expired = Joker::new(JokerKind::Joker);
        expired.stickers.push(Sticker::Perishable);
        expired.perishable_left = 0;
        expired.debuffed = true;
        heart.jokers.push(expired);
        heart.jokers.push(Joker::new(JokerKind::GreedyJoker));
        heart.select_blind().unwrap();
        assert!(heart.jokers[0].debuffed);
        heart.disable_active_boss();
        assert!(heart.jokers[0].debuffed);
        assert!(!heart.jokers[1].debuffed);

        // 4. Luchador disables Violet Vessel (target /= 3) and can win immediately.
        let mut vessel = RunState::new(1);
        vessel.boss = BossId::FinalVessel;
        vessel.blind = BlindKind::Boss;
        vessel.blind_on_deck = BlindKind::Boss;
        vessel.jokers.push(Joker::new(JokerKind::Luchador));
        vessel.select_blind().unwrap();
        let full_target = vessel.target_score;
        vessel.round_score = full_target / 2.0;
        vessel.sell_joker(0).unwrap();
        assert_eq!(vessel.phase, Phase::RoundEnd);

        // 5. Showdown Boss pays $8 even after ante advances to 9; Amber Acorn flips jokers.
        let mut acorn = RunState::new(1);
        acorn.ante = WIN_ANTE;
        acorn.blind_ante = WIN_ANTE;
        acorn.endless = true;
        acorn.boss = BossId::FinalAcorn;
        acorn.blind = BlindKind::Boss;
        acorn.blind_on_deck = BlindKind::Boss;
        acorn.jokers.push(Joker::new(JokerKind::Joker));
        acorn.jokers.push(Joker::new(JokerKind::GreedyJoker));
        acorn.select_blind().unwrap();
        assert!(acorn.jokers_flipped);
        assert_eq!(acorn.observation()["jokers"][0], "Hidden");
        acorn.target_score = 1.0;
        acorn.play(&[0]).unwrap();
        assert!(!acorn.jokers_flipped);
        assert_eq!(acorn.ante, 9);
        assert_eq!(acorn.blind_reward(), 8);

        // 6. Psychic allows <5 cards with 0 score and pays Matador $8.
        let mut psychic = RunState::new(1);
        psychic.boss = BossId::Psychic;
        psychic.blind = BlindKind::Boss;
        psychic.blind_on_deck = BlindKind::Boss;
        psychic.jokers.push(Joker::new(JokerKind::Matador));
        psychic.select_blind().unwrap();
        let before_money = psychic.money;
        let score = psychic.play(&[0]).unwrap();
        assert_eq!(score.score, 0.0);
        assert_eq!(psychic.money, before_money + 8);
    }

    #[test]
    fn challenges_tags_and_vouchers_m5_parity() {
        // Challenge banned blinds & booster aliases (Mad World, Jokerless, Fragile).
        let mad = ChallengeDefinition::find("c_mad_world_1").unwrap();
        assert!(mad.bans_blind("bl_plant"));
        let jokerless = ChallengeDefinition::find("c_jokerless_1").unwrap();
        assert!(jokerless.bans_blind("bl_final_leaf"));
        assert!(jokerless.bans_card(BoosterKind::BuffoonNormal.id()));
        let mut jrun = RunState::new_challenge(1, "c_jokerless_1");
        let jshop = jrun.generate_shop();
        assert!(!jshop.items.iter().any(|item| matches!(
            item.kind,
            ShopItemKind::Pack(
                BoosterKind::BuffoonNormal | BoosterKind::BuffoonJumbo | BoosterKind::BuffoonMega
            )
        )));

        // Fragile has 2 Oops => 4x probability & bans Standard Packs.
        let fragile = RunState::new_challenge(1, "c_fragile_1");
        assert_eq!(fragile.probability_multiplier(), 4);
        assert!(
            fragile
                .challenge
                .as_ref()
                .unwrap()
                .bans_card(BoosterKind::StandardNormal.id())
        );

        // On a Knife's Edge pins Ceremonial Dagger.
        let mut knife = RunState::new_challenge(1, "c_knife_1");
        assert!(knife.jokers[0].pinned);
        knife.jokers.push(Joker::new(JokerKind::Joker));
        assert!(knife.move_joker(0, 1).is_err());
        assert!(knife.move_joker(1, 0).is_err());

        // Luxury Tax: negative money increases hand size.
        let mut luxury = RunState::new_challenge(1, "c_luxury_1");
        luxury.money = -10;
        luxury.select_blind().unwrap();
        assert_eq!(luxury.round_hand_size, 12);

        // Inflation reprices remaining shop items immediately.
        let mut inf = RunState::new_challenge(1, "c_inflation_1");
        inf.phase = Phase::Shop;
        inf.money = 50;
        inf.shop = Some(inf.generate_shop());
        let second_cost_before = inf.shop.as_ref().unwrap().items[1].cost;
        inf.buy(0).unwrap();
        assert_eq!(inf.inflation, 1);
        assert_eq!(
            inf.shop.as_ref().unwrap().items[0].cost,
            second_cost_before + 1
        );

        // Stackable Double Tag duplicates the same Orbital hand (+9 levels for 2 Double Tags).
        let mut dbl = RunState::new(1);
        dbl.add_tag(TagKind::Double);
        dbl.add_tag(TagKind::Double);
        assert_eq!(dbl.double_tags, 2);
        dbl.add_tag(TagKind::Orbital);
        let leveled_hands: Vec<u32> = PokerHand::ALL
            .into_iter()
            .filter(|h| *h != PokerHand::RoyalFlush)
            .map(|h| dbl.hand_levels.level(h))
            .filter(|&lvl| lvl > 1)
            .collect();
        assert_eq!(leveled_hands, vec![10]); // 1 + 3 * (1 + 2) = 10 on ONE hand!

        // Director's Cut resets boss_rerolls to 1 at each new Ante; Overstock adds a shop item immediately.
        let mut vrun = RunState::new(1);
        vrun.phase = Phase::Shop;
        vrun.shop = Some(vrun.generate_shop());
        let before_items = vrun.shop.as_ref().unwrap().items.len();
        vrun.apply_voucher(VoucherKind::OverstockNorm);
        assert_eq!(vrun.shop.as_ref().unwrap().items.len(), before_items + 1);
        vrun.apply_voucher(VoucherKind::DirectorsCut);
        vrun.boss_rerolls = 0;
        vrun.blind = BlindKind::Boss;
        vrun.complete_blind();
        assert_eq!(vrun.boss_rerolls, 1);
    }

    #[test]
    fn settlement_fixes_ante_seven_boss_frozen_round_end_ox_lock_and_deck_out_mr_bones() {
        // 1. Ante 7 normal Boss (The Mouth) pays $5 (not $8 Showdown) even after ante increments to 8.
        let mut a7 = RunState::new(1);
        a7.ante = 7;
        a7.blind_ante = 7;
        a7.blind = BlindKind::Boss;
        a7.blind_on_deck = BlindKind::Boss;
        a7.boss = BossId::Mouth;
        a7.money = 25;
        a7.select_blind().unwrap();
        a7.hands_left = 1;
        a7.target_score = 1.0;
        a7.play(&[0]).unwrap();
        assert_eq!(a7.phase, Phase::RoundEnd);
        assert_eq!(a7.ante, 8);
        assert!(!a7.last_blind_was_showdown);
        assert_eq!(a7.pending_cashout, Some(10)); // $5 Boss + $5 interest ($25/5) + 0 hands
        a7.continue_run().unwrap();
        assert_eq!(a7.money, 35);

        // Ante 8 Showdown Boss (Amber Acorn) pays $8.
        let mut a8 = RunState::new(1);
        a8.ante = WIN_ANTE;
        a8.blind_ante = WIN_ANTE;
        a8.endless = true;
        a8.blind = BlindKind::Boss;
        a8.blind_on_deck = BlindKind::Boss;
        a8.boss = BossId::FinalAcorn;
        a8.money = 0;
        a8.hands_left = 0;
        a8.complete_blind();
        assert!(a8.last_blind_was_showdown);
        assert_eq!(a8.pending_cashout, Some(8));

        // 2. RoundEnd freezes pending_cashout so selling Jokers / using Hermit does not alter it.
        let mut re = RunState::new(1);
        re.blind = BlindKind::Big;
        re.blind_on_deck = BlindKind::Big;
        re.money = 25;
        re.jokers.push(Joker::new(JokerKind::Golden));
        re.jokers.push(Joker::new(JokerKind::ToTheMoon));
        re.consumables
            .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Hermit)));
        re.select_blind().unwrap();
        re.target_score = 1.0;
        re.play(&[0]).unwrap();
        assert_eq!(re.phase, Phase::RoundEnd);
        // $4 Big Blind + $3 hands_left + $10 interest (2 * $5) + $4 Golden = $21.
        assert_eq!(re.pending_cashout, Some(21));
        assert_eq!(re.observation()["pending_cashout"], 21);
        re.sell_joker(1).unwrap();
        re.sell_joker(0).unwrap();
        re.use_consumable(0, &[]).unwrap();
        assert_eq!(re.pending_cashout, Some(21));
        let before_continue = re.money;
        assert!(before_continue > 25);
        re.continue_run().unwrap();
        assert_eq!(re.money, before_continue + 21);
        assert_eq!(re.pending_cashout, None);

        // 3. The Ox locks target hand after previous Boss Blind and ignores mid-round overtaking.
        let mut ox = RunState::new(1);
        ox.hand_play_counts[PokerHand::Pair.index() as usize] = 2;
        ox.hand_play_counts[PokerHand::HighCard.index() as usize] = 1;
        ox.blind = BlindKind::Boss;
        ox.complete_blind();
        ox.continue_run().unwrap();
        ox.cash_out().unwrap();
        assert_eq!(ox.ox_target_hand, Some(PokerHand::Pair));
        ox.blind = BlindKind::Boss;
        ox.blind_on_deck = BlindKind::Boss;
        ox.boss = BossId::Ox;
        ox.money = 20;
        ox.select_blind().unwrap();
        ox.target_score = 1_000_000.0;
        assert_eq!(ox.observation()["ox_target_hand"], "Pair");
        // Put 3 distinct low cards + an Ace Pair in hand and clear deck so hand stays controlled.
        ox.deck.cards.clear();
        let mut c1 = Card::new(Rank::Two, Suit::Clubs);
        c1.serial_id = 1;
        let mut c2 = Card::new(Rank::Three, Suit::Diamonds);
        c2.serial_id = 2;
        let mut c3 = Card::new(Rank::Five, Suit::Hearts);
        c3.serial_id = 3;
        let mut p1 = Card::new(Rank::Ace, Suit::Spades);
        p1.serial_id = 4;
        let mut p2 = Card::new(Rank::Ace, Suit::Hearts);
        p2.serial_id = 5;
        ox.hand = vec![p1, p2, c1, c2, c3];
        ox.play(&[4]).unwrap(); // HighCard total becomes 2 (tied)
        assert_eq!(ox.money, 20);
        ox.play(&[3]).unwrap(); // HighCard total becomes 3 (> Pair=2!)
        assert_eq!(ox.money, 20);
        ox.play(&[2]).unwrap(); // HighCard total becomes 4 (still NOT Ox target)
        assert_eq!(ox.money, 20);
        assert_eq!(ox.hand.len(), 2);
        ox.play(&[0, 1]).unwrap(); // Playing locked Pair triggers The Ox ($0)
        assert_eq!(ox.money, 0);

        // 4. Deck-out with hands_left > 0 does NOT trigger Mr. Bones; Psychic hands_left == 0 DOES.
        let mut deck_out = RunState::new(1);
        deck_out.select_blind().unwrap();
        deck_out.target_score = 100.0;
        deck_out.round_score = 50.0;
        deck_out.jokers.push(Joker::new(JokerKind::MrBones));
        deck_out.deck.cards.clear();
        deck_out.hand = vec![Card::new(Rank::Two, Suit::Clubs)];
        deck_out.play(&[0]).unwrap();
        assert_eq!(deck_out.phase, Phase::GameOver);
        assert_eq!(deck_out.jokers.len(), 1);
        assert!(!deck_out.saved_by_mr_bones);

        let mut psychic_deck_out = RunState::new(1);
        psychic_deck_out.boss = BossId::Psychic;
        psychic_deck_out.blind = BlindKind::Boss;
        psychic_deck_out.blind_on_deck = BlindKind::Boss;
        psychic_deck_out.select_blind().unwrap();
        psychic_deck_out.hands_left = 2;
        psychic_deck_out.target_score = 100.0;
        psychic_deck_out.round_score = 50.0;
        psychic_deck_out.jokers.push(Joker::new(JokerKind::MrBones));
        psychic_deck_out.deck.cards.clear();
        psychic_deck_out.hand = vec![Card::new(Rank::Two, Suit::Clubs)];
        let score_debuffed = psychic_deck_out.play(&[0]).unwrap();
        assert_eq!(score_debuffed.score, 0.0);
        assert_eq!(psychic_deck_out.phase, Phase::GameOver);
        assert_eq!(psychic_deck_out.jokers.len(), 1);

        let mut psychic_last_hand = RunState::new(1);
        psychic_last_hand.boss = BossId::Psychic;
        psychic_last_hand.blind = BlindKind::Boss;
        psychic_last_hand.blind_on_deck = BlindKind::Boss;
        psychic_last_hand.select_blind().unwrap();
        psychic_last_hand.hands_left = 1;
        psychic_last_hand.target_score = 100.0;
        psychic_last_hand.round_score = 50.0;
        psychic_last_hand
            .jokers
            .push(Joker::new(JokerKind::MrBones));
        psychic_last_hand.play(&[0]).unwrap();
        assert_eq!(psychic_last_hand.phase, Phase::RoundEnd);
        assert!(psychic_last_hand.jokers.is_empty());
        assert!(psychic_last_hand.saved_by_mr_bones);
    }

    #[test]
    fn cash_out_reroll_and_pack_lifecycle_clean_used_jokers_without_dropping_owned_cards() {
        // 1. Owned jokers/consumables remain tracked across reroll & cash_out while unbought shop items are freed.
        let mut run = RunState::new_with_deck_balatro("OWNKEEP01", Stake::White, DeckKind::Red);
        run.add_joker(Joker::new(JokerKind::GreedyJoker));
        let owned_consumable = Consumable::new(ConsumableKind::Tarot(TarotKind::Fool));
        run.mark_used_joker(owned_consumable.kind.id());
        run.consumables.push(owned_consumable);
        run.phase = Phase::Shop;
        run.money = 100;

        let mut shop_card = Card::new(Rank::Ace, Suit::Spades);
        shop_card.enhancement = Enhancement::Lucky;
        run.mark_used_joker(JokerKind::LustyJoker.id());
        run.mark_used_joker(ConsumableKind::Planet(PokerHand::Pair).id());
        run.mark_used_joker(VoucherKind::Grabber.id());
        run.mark_used_joker(BoosterKind::ArcanaNormal.id());
        run.mark_used_joker(Enhancement::Lucky.id());
        run.mark_used_joker(JokerKind::GreedyJoker.id());
        run.mark_used_joker(owned_consumable.kind.id());
        run.shop = Some(ShopState {
            items: vec![
                ShopItem {
                    kind: ShopItemKind::Joker(Joker::new(JokerKind::LustyJoker)),
                    cost: 5,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Consumable(Consumable::new(ConsumableKind::Planet(
                        PokerHand::Pair,
                    ))),
                    cost: 3,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Card(shop_card),
                    cost: 2,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Pack(BoosterKind::ArcanaNormal),
                    cost: 4,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Voucher(VoucherKind::Grabber),
                    cost: 10,
                    couponed: false,
                },
            ],
            reroll_cost: 5,
            free_rerolls: 0,
        });

        run.reroll().unwrap();
        assert!(!run.used_joker(Enhancement::Lucky.id()));
        assert!(run.used_joker(BoosterKind::ArcanaNormal.id()));
        assert!(run.used_joker(VoucherKind::Grabber.id()));
        assert!(run.used_joker(JokerKind::GreedyJoker.id()));
        assert!(run.used_joker(owned_consumable.kind.id()));

        let remaining_keys: Vec<&'static str> = run
            .shop
            .as_ref()
            .unwrap()
            .items
            .iter()
            .filter_map(shop_item_used_key)
            .collect();
        run.cash_out().unwrap();
        assert!(run.used_joker(JokerKind::GreedyJoker.id()));
        assert!(run.used_joker(owned_consumable.kind.id()));
        assert!(!run.used_joker(BoosterKind::ArcanaNormal.id()));
        assert!(!run.used_joker(VoucherKind::Grabber.id()));
        for key in remaining_keys {
            let owned = run.jokers.iter().any(|j| j.kind.id() == key)
                || run.consumables.iter().any(|c| c.kind.id() == key);
            assert_eq!(run.used_joker(key), owned, "leaked shop key {key}");
        }

        // 2. Buying a pack frees its own booster_* key immediately, and picking frees unpicked pack options.
        let mut pack_run =
            RunState::new_with_deck_balatro("PACKBUY01", Stake::White, DeckKind::Red);
        pack_run.phase = Phase::Shop;
        pack_run.money = 50;
        pack_run.mark_used_joker(BoosterKind::BuffoonNormal.id());
        pack_run.shop = Some(ShopState {
            items: vec![ShopItem {
                kind: ShopItemKind::Pack(BoosterKind::BuffoonNormal),
                cost: 4,
                couponed: false,
            }],
            reroll_cost: 5,
            free_rerolls: 0,
        });
        pack_run.buy(0).unwrap();
        assert!(!pack_run.used_joker(BoosterKind::BuffoonNormal.id()));
        let options = pack_run.pack.as_ref().unwrap().options.clone();
        assert_eq!(options.len(), 2);
        let picked_key = match &options[0] {
            PackOption::Joker(joker) => joker.kind.id(),
            _ => panic!("expected Buffoon joker option"),
        };
        let unpicked_key = match &options[1] {
            PackOption::Joker(joker) => joker.kind.id(),
            _ => panic!("expected Buffoon joker option"),
        };
        pack_run.open_pack(0).unwrap();
        assert_eq!(pack_run.phase, Phase::Shop);
        assert!(pack_run.used_joker(picked_key));
        if unpicked_key != picked_key {
            assert!(!pack_run.used_joker(unpicked_key));
        }
    }

    #[test]
    fn pick_available_exhausted_pool_uses_fallback_without_hanging() {
        let mut run = RunState::new_with_deck_balatro("EXHAUST01", Stake::White, DeckKind::Red);
        for hand in PokerHand::ALL {
            run.mark_used_joker(ConsumableKind::Planet(hand).id());
        }
        for tarot in TarotKind::ALL {
            run.mark_used_joker(ConsumableKind::Tarot(tarot).id());
        }
        for joker in JokerKind::ALL {
            if joker.rarity() == Rarity::Common {
                run.mark_used_joker(joker.id());
            }
        }

        let planet = run.random_planet_with_append("", false);
        assert_eq!(planet, ConsumableKind::Planet(PokerHand::HighCard));
        let tarot = run.random_tarot_with_append("", false);
        assert_eq!(tarot, ConsumableKind::Tarot(TarotKind::Strength));
        let joker = run.random_joker_with_append(Some("sho"), Some(0.1), false);
        assert_eq!(joker, JokerKind::Joker);

        let RunRng::Balatro(rng) = &run.rng else {
            panic!("expected balatro rng");
        };
        assert!(rng.states.contains_key("Planet1"));
        assert!(rng.states.contains_key("Tarot1"));
        assert!(rng.states.contains_key("Joker1sho1"));
        assert!(!rng.states.contains_key("Planet1_resample2"));
    }

    #[test]
    fn boss_defeat_resets_mail_castle_idol_and_ancient_after_ante_increment() {
        let mut run = RunState::new_with_deck_balatro("RESETANT2", Stake::White, DeckKind::Red);
        run.add_joker(Joker::new(JokerKind::Mail));
        run.add_joker(Joker::new(JokerKind::Castle));
        run.add_joker(Joker::new(JokerKind::Idol));
        run.add_joker(Joker::new(JokerKind::Ancient));

        let initial_ancient_state = run.jokers[3].state;
        assert!((1..=4).contains(&initial_ancient_state));
        {
            let RunRng::Balatro(rng) = &run.rng else {
                panic!("expected balatro rng");
            };
            assert!(rng.states.contains_key("anc1"));
        }

        run.blind = BlindKind::Boss;
        run.blind_on_deck = BlindKind::Boss;
        run.select_blind().unwrap();
        run.round_score = run.target_score;
        run.play(&[0]).unwrap();

        assert_eq!(run.ante, 2);
        assert_eq!(run.phase, Phase::RoundEnd);
        let next_ancient_state = run.jokers[3].state;
        assert!((1..=4).contains(&next_ancient_state));
        assert_ne!(next_ancient_state, initial_ancient_state);
        {
            let RunRng::Balatro(rng) = &run.rng else {
                panic!("expected balatro rng");
            };
            assert!(rng.states.contains_key("mail2"));
            assert!(rng.states.contains_key("cas2"));
            assert!(rng.states.contains_key("idol2"));
            assert!(rng.states.contains_key("anc2"));
            assert!(!rng.states.contains_key("anc"));
        }

        // Ante 8 Boss win also rolls Ante 9 keys before returning Phase::Win so Endless has fresh targets.
        run.ante = WIN_ANTE;
        run.blind_ante = WIN_ANTE;
        run.blind = BlindKind::Boss;
        run.blind_on_deck = BlindKind::Boss;
        run.phase = Phase::BlindSelect;
        run.select_blind().unwrap();
        run.round_score = run.target_score;
        run.play(&[0]).unwrap();
        assert_eq!(run.phase, Phase::Win);
        assert_eq!(run.ante, WIN_ANTE + 1);
        run.enter_endless().unwrap();
        assert_eq!(run.phase, Phase::RoundEnd);
        let RunRng::Balatro(rng) = &run.rng else {
            panic!("expected balatro rng");
        };
        assert!(rng.states.contains_key("mail9"));
        assert!(rng.states.contains_key("cas9"));
        assert!(rng.states.contains_key("idol9"));
        assert!(rng.states.contains_key("anc9"));
    }

    #[test]
    fn hand_debuffed_wins_when_round_score_already_meets_target() {
        let mut run = RunState::new(1);
        run.boss = BossId::Mouth;
        run.blind = BlindKind::Boss;
        run.blind_on_deck = BlindKind::Boss;
        run.select_blind().unwrap();
        run.current_hand_type = Some(PokerHand::Pair);
        run.hands_left = 1;
        run.target_score = 500.0;
        run.round_score = 500.0;
        run.deck.cards.clear();
        run.hand = vec![
            Card::new(Rank::Two, Suit::Clubs),
            Card::new(Rank::Seven, Suit::Diamonds),
        ];

        let score = run.play(&[0, 1]).unwrap();
        assert_eq!(score.score, 0.0);
        assert_eq!(run.phase, Phase::RoundEnd);
        assert!(!run.saved_by_mr_bones);
        assert_eq!(run.stats.blinds_won, 1);
    }

    #[test]
    fn buying_overstock_removes_voucher_without_deleting_shop_pack() {
        let mut run = RunState::new_with_deck_balatro("OVERSTOCK01", Stake::White, DeckKind::Red);
        run.phase = Phase::Shop;
        run.money = 50;
        run.voucher = Some(VoucherKind::OverstockNorm);
        run.mark_used_joker(JokerKind::GreedyJoker.id());
        run.mark_used_joker(BoosterKind::StandardJumbo.id());
        run.mark_used_joker(VoucherKind::OverstockNorm.id());
        run.shop = Some(ShopState {
            items: vec![
                ShopItem {
                    kind: ShopItemKind::Joker(Joker::new(JokerKind::GreedyJoker)),
                    cost: 5,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Pack(BoosterKind::StandardJumbo),
                    cost: 6,
                    couponed: false,
                },
                ShopItem {
                    kind: ShopItemKind::Voucher(VoucherKind::OverstockNorm),
                    cost: 10,
                    couponed: false,
                },
            ],
            reroll_cost: 5,
            free_rerolls: 0,
        });

        run.buy(2).unwrap();
        let items = &run.shop.as_ref().unwrap().items;
        assert_eq!(items.len(), 3);
        assert!(
            !items
                .iter()
                .any(|item| matches!(item.kind, ShopItemKind::Voucher(VoucherKind::OverstockNorm)))
        );
        assert!(
            items.iter().any(|item| {
                matches!(item.kind, ShopItemKind::Pack(BoosterKind::StandardJumbo))
            })
        );
        assert!(run.voucher.is_none());
        assert!(!run.used_joker(VoucherKind::OverstockNorm.id()));

        run.cash_out().unwrap();
        assert!(!run.used_joker(BoosterKind::StandardJumbo.id()));
        assert!(!run.used_joker(VoucherKind::OverstockNorm.id()));
        assert!(!run.used_joker(JokerKind::GreedyJoker.id()));
    }

    #[test]
    fn hex_and_ankh_release_destroyed_jokers_from_used_jokers() {
        // 1. Hex destroys non-selected non-Eternal Jokers (including shop/editioned) and keeps Eternal/chosen keys.
        let mut hex_run = RunState::new_with_deck_balatro("HEXCLEAN1", Stake::White, DeckKind::Red);
        hex_run.phase = Phase::Shop;
        hex_run.add_joker(Joker::new(JokerKind::Satellite));
        let mut foil_non_eternal = Joker::new(JokerKind::GreedyJoker);
        foil_non_eternal.edition = Edition::Foil;
        hex_run.add_joker(foil_non_eternal);
        let mut foil_eternal = Joker::new(JokerKind::ShootTheMoon);
        foil_eternal.edition = Edition::Foil;
        foil_eternal.stickers.push(Sticker::Eternal);
        hex_run.add_joker(foil_eternal);
        hex_run
            .consumables
            .push(Consumable::new(ConsumableKind::Spectral(SpectralKind::Hex)));

        hex_run.use_consumable(0, &[]).unwrap();
        assert_eq!(hex_run.jokers.len(), 2);
        assert_eq!(hex_run.jokers[0].kind, JokerKind::Satellite);
        assert_eq!(hex_run.jokers[0].edition, Edition::Polychrome);
        assert_eq!(hex_run.jokers[1].kind, JokerKind::ShootTheMoon);
        assert!(hex_run.used_joker(JokerKind::Satellite.id()));
        assert!(hex_run.used_joker(JokerKind::ShootTheMoon.id()));
        assert!(!hex_run.used_joker(JokerKind::GreedyJoker.id()));

        // 2. Ankh destroys all other non-Eternal Jokers and releases their keys while keeping copied & Eternal keys.
        let mut ankh_run =
            RunState::new_with_deck_balatro("ANKHCLEAN1", Stake::White, DeckKind::Red);
        ankh_run.phase = Phase::Shop;
        ankh_run.joker_slots = 5;
        ankh_run.add_joker(Joker::new(JokerKind::Joker));
        ankh_run.add_joker(Joker::new(JokerKind::LustyJoker));
        let mut eternal_greedy = Joker::new(JokerKind::GreedyJoker);
        eternal_greedy.stickers.push(Sticker::Eternal);
        ankh_run.add_joker(eternal_greedy);
        ankh_run
            .consumables
            .push(Consumable::new(ConsumableKind::Spectral(
                SpectralKind::Ankh,
            )));

        ankh_run.use_consumable(0, &[]).unwrap();
        let mut removed_count = 0;
        for kind in [
            JokerKind::Joker,
            JokerKind::LustyJoker,
            JokerKind::GreedyJoker,
        ] {
            let owned = ankh_run.jokers.iter().any(|j| j.kind == kind);
            assert_eq!(ankh_run.used_joker(kind.id()), owned);
            if !owned {
                removed_count += 1;
            }
        }
        assert!(removed_count >= 1);
        assert!(ankh_run.used_joker(JokerKind::GreedyJoker.id()));
    }
}
