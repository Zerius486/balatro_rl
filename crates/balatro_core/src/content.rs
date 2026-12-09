//! Joker、消耗品、Edition、贴纸及其效果钩子。
//!
//! 计分效果集中在 apply_jokers_with_context，状态变化集中在 trigger_jokers。

use crate::cards::{Card, Rank, Suit};
pub use crate::catalog::{
    BoosterKind, BossId, DeckKind, JokerKind, SpectralKind, TagKind, TarotKind, VoucherKind,
};
use crate::poker::PokerHand;
use crate::rng::RunRng;
use crate::scoring::ScoreResult;
use serde::{Deserialize, Serialize};

pub use crate::catalog::Rarity;

#[allow(non_upper_case_globals)]
impl JokerKind {
    pub const JollyJoker: JokerKind = JokerKind::Jolly;
    pub const ZanyJoker: JokerKind = JokerKind::Zany;
    pub const MadJoker: JokerKind = JokerKind::Mad;
    pub const CrazyJoker: JokerKind = JokerKind::Crazy;
    pub const DrollJoker: JokerKind = JokerKind::Droll;
    pub const SlyJoker: JokerKind = JokerKind::Sly;
    pub const WilyJoker: JokerKind = JokerKind::Wily;
    pub const CleverJoker: JokerKind = JokerKind::Clever;
    pub const DeviousJoker: JokerKind = JokerKind::Devious;
    pub const CraftyJoker: JokerKind = JokerKind::Crafty;
    pub const HalfJoker: JokerKind = JokerKind::Half;
    pub const AbstractJoker: JokerKind = JokerKind::Abstract;
}

#[allow(non_upper_case_globals)]
impl BossId {
    pub const TheHook: BossId = BossId::Hook;
    pub const TheWall: BossId = BossId::Wall;
    pub const TheManacle: BossId = BossId::Manacle;
    pub const TheWater: BossId = BossId::Water;
    pub const TheNeedle: BossId = BossId::Needle;
    pub const TheFlint: BossId = BossId::Flint;
    pub const CrimsonHeart: BossId = BossId::FinalHeart;
    pub const VioletVessel: BossId = BossId::FinalVessel;
    pub const AmberAcorn: BossId = BossId::FinalAcorn;
    pub const NORMAL: [BossId; 23] = [
        BossId::Ox,
        BossId::Hook,
        BossId::Mouth,
        BossId::Fish,
        BossId::Club,
        BossId::Manacle,
        BossId::Tooth,
        BossId::Wall,
        BossId::House,
        BossId::Mark,
        BossId::Wheel,
        BossId::Arm,
        BossId::Psychic,
        BossId::Goad,
        BossId::Water,
        BossId::Eye,
        BossId::Plant,
        BossId::Needle,
        BossId::Head,
        BossId::Window,
        BossId::Serpent,
        BossId::Pillar,
        BossId::Flint,
    ];
    pub const FINAL: [BossId; 5] = [
        BossId::FinalBell,
        BossId::FinalLeaf,
        BossId::FinalVessel,
        BossId::FinalAcorn,
        BossId::FinalHeart,
    ];

    pub fn target_multiplier(self) -> i64 {
        i64::from(self.definition().multiplier)
    }
}

#[allow(non_upper_case_globals)]
impl TagKind {
    pub const Joker: TagKind = TagKind::TopUp;
    pub const Planet: TagKind = TagKind::Meteor;
    pub const Tarot: TagKind = TagKind::Charm;
    pub const Spectral: TagKind = TagKind::Ethereal;
    pub const Booster: TagKind = TagKind::Buffoon;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Enhancement {
    #[default]
    None,
    Bonus,
    Mult,
    Wild,
    Glass,
    Steel,
    Stone,
    Gold,
    Lucky,
}

impl Enhancement {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "c_base",
            Self::Bonus => "m_bonus",
            Self::Mult => "m_mult",
            Self::Wild => "m_wild",
            Self::Glass => "m_glass",
            Self::Steel => "m_steel",
            Self::Stone => "m_stone",
            Self::Gold => "m_gold",
            Self::Lucky => "m_lucky",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Edition {
    #[default]
    None,
    Foil,
    Holographic,
    Polychrome,
    Negative,
}

impl Edition {
    pub const fn extra_cost(self) -> i32 {
        match self {
            Edition::None => 0,
            Edition::Foil => 2,
            Edition::Holographic => 3,
            Edition::Polychrome | Edition::Negative => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Seal {
    #[default]
    None,
    Gold,
    Red,
    Blue,
    Purple,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Sticker {
    Eternal,
    Perishable,
    Rental,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Joker {
    pub kind: JokerKind,
    pub edition: Edition,
    pub stickers: Vec<Sticker>,
    pub state: i64,
    pub aux_state: i64,
    pub x_mult: f64,
    pub sell_bonus: i32,
    pub debuffed: bool,
    pub perishable_left: u8,
    #[serde(default)]
    pub pinned: bool,
}

impl Joker {
    pub fn new(kind: JokerKind) -> Self {
        let mut joker = Self {
            kind,
            edition: Edition::None,
            stickers: Vec::new(),
            state: 0,
            aux_state: 0,
            x_mult: 1.0,
            sell_bonus: 0,
            debuffed: false,
            perishable_left: 0,
            pinned: false,
        };
        match kind {
            JokerKind::GrosMichel => joker.state = 15,
            JokerKind::Cavendish => joker.x_mult = 3.0,
            JokerKind::Ramen => joker.x_mult = 2.0,
            JokerKind::Popcorn => joker.state = 20,
            JokerKind::IceCream => joker.state = 100,
            JokerKind::TurtleBean => joker.state = 5,
            JokerKind::Selzer => joker.state = 10,
            JokerKind::LoyaltyCard => joker.state = 5,
            _ => {}
        }
        joker
    }

    pub fn sell_value(&self) -> i32 {
        if self.stickers.contains(&Sticker::Rental) {
            1 + self.sell_bonus
        } else {
            ((self.kind.cost() + self.edition.extra_cost()) / 2).max(1) + self.sell_bonus
        }
    }
}

pub fn joker_eternal_compat(kind: JokerKind) -> bool {
    !matches!(
        kind,
        JokerKind::GrosMichel
            | JokerKind::IceCream
            | JokerKind::Cavendish
            | JokerKind::Luchador
            | JokerKind::TurtleBean
            | JokerKind::DietCola
            | JokerKind::Popcorn
            | JokerKind::Ramen
            | JokerKind::Selzer
            | JokerKind::MrBones
            | JokerKind::Invisible
    )
}

pub fn joker_perishable_compat(kind: JokerKind) -> bool {
    !matches!(
        kind,
        JokerKind::Ceremonial
            | JokerKind::RideTheBus
            | JokerKind::Runner
            | JokerKind::Constellation
            | JokerKind::GreenJoker
            | JokerKind::RedCard
            | JokerKind::Madness
            | JokerKind::Square
            | JokerKind::Vampire
            | JokerKind::Hologram
            | JokerKind::Rocket
            | JokerKind::Obelisk
            | JokerKind::LuckyCat
            | JokerKind::Flash
            | JokerKind::Trousers
            | JokerKind::Castle
            | JokerKind::Glass
            | JokerKind::Wee
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConsumableKind {
    Tarot(TarotKind),
    Planet(PokerHand),
    Spectral(SpectralKind),
}

#[allow(non_upper_case_globals)]
impl ConsumableKind {
    pub const Strength: ConsumableKind = ConsumableKind::Tarot(TarotKind::Strength);
    pub const Hermit: ConsumableKind = ConsumableKind::Tarot(TarotKind::Hermit);
    pub const WheelOfFortune: ConsumableKind = ConsumableKind::Tarot(TarotKind::WheelOfFortune);

    pub fn name(self) -> String {
        match self {
            ConsumableKind::Tarot(tarot) => tarot.name().to_string(),
            ConsumableKind::Planet(hand) => format!("Planet: {}", hand.name()),
            ConsumableKind::Spectral(spectral) => spectral.name().to_string(),
        }
    }

    pub fn cost(self) -> i32 {
        match self {
            ConsumableKind::Tarot(_) | ConsumableKind::Planet(_) => 3,
            ConsumableKind::Spectral(_) => 4,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            ConsumableKind::Tarot(tarot) => tarot.id(),
            ConsumableKind::Planet(hand) => match hand {
                PokerHand::Pair => "c_mercury",
                PokerHand::ThreeOfAKind => "c_venus",
                PokerHand::FullHouse => "c_earth",
                PokerHand::FourOfAKind => "c_mars",
                PokerHand::Flush => "c_jupiter",
                PokerHand::Straight => "c_saturn",
                PokerHand::TwoPair => "c_uranus",
                PokerHand::StraightFlush => "c_neptune",
                PokerHand::HighCard => "c_pluto",
                PokerHand::FiveOfAKind => "c_planet_x",
                PokerHand::FlushHouse => "c_ceres",
                PokerHand::FlushFive => "c_eris",
                PokerHand::RoyalFlush => "c_neptune",
            },
            ConsumableKind::Spectral(spectral) => spectral.id(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consumable {
    pub kind: ConsumableKind,
    pub edition: Edition,
    pub sell_bonus: i32,
}

impl Consumable {
    pub fn new(kind: ConsumableKind) -> Self {
        Self {
            kind,
            edition: Edition::None,
            sell_bonus: 0,
        }
    }

    pub fn sell_value(&self) -> i32 {
        ((self.kind.cost() + self.edition.extra_cost()) / 2).max(1) + self.sell_bonus
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voucher {
    pub kind: VoucherKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deck {
    pub kind: DeckKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub kind: TagKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Booster {
    pub kind: BoosterKind,
}

#[derive(Debug, Clone, Copy)]
pub struct JokerContext {
    pub money: i32,
    pub hands_left: u32,
    pub discards_left: u32,
    pub deck_len: usize,
    pub full_deck_len: usize,
    pub hand_len: usize,
    pub joker_count: usize,
    pub joker_slots: usize,
    pub consumable_slots: usize,
    pub hands_played: u32,
    pub discards_used: u32,
    pub cards_added: u32,
    pub jokers_sold: u32,
    pub cards_sold: u32,
    pub cards_destroyed: u32,
    pub glass_broken: u32,
    pub tarots_used: u32,
    pub planets_used: u32,
    pub unique_planets_used: usize,
    pub spectrals_used: u32,
    pub vouchers_redeemed: u32,
    pub skips: u32,
    pub rerolls: u32,
    pub rounds_played: u32,
    pub lowest_rank: u8,
    pub face_cards_in_hand: usize,
    pub kings_in_hand: usize,
    pub queens_in_hand: usize,
    pub steel_cards_in_deck: usize,
    pub stone_cards_in_deck: usize,
    pub nine_cards_in_deck: usize,
    pub enhanced_cards_in_deck: usize,
    pub first_played_card: Option<Card>,
    pub last_hand_type: Option<PokerHand>,
    pub hands_played_this_round: usize,
    pub current_hand_played_this_round: usize,
    pub current_hand_played_total: usize,
    pub last_hand_card_count: usize,
    pub last_hand_had_ace: bool,
    pub last_hand_had_face: bool,
    pub discarded_jacks: usize,
    pub boss_blind: bool,
    pub hand_repeated: bool,
    pub probability_multiplier: f64,
    pub all_cards_black: bool,
    pub all_cards_hearts: bool,
    pub pareidolia: bool,
    pub smeared: bool,
    pub starting_deck_size: usize,
    pub round_discards_used: u32,
    pub retrigger_counts: [usize; 5],
    pub first_hand: bool,
    pub last_hand: bool,
    pub most_played_hand: PokerHand,
    pub played_is_most_played: bool,
}

impl Default for JokerContext {
    fn default() -> Self {
        Self {
            money: 0,
            hands_left: 0,
            discards_left: 0,
            deck_len: 0,
            full_deck_len: 52,
            hand_len: 0,
            joker_count: 0,
            joker_slots: 5,
            consumable_slots: 2,
            hands_played: 0,
            discards_used: 0,
            cards_added: 0,
            jokers_sold: 0,
            cards_sold: 0,
            cards_destroyed: 0,
            glass_broken: 0,
            tarots_used: 0,
            planets_used: 0,
            unique_planets_used: 0,
            spectrals_used: 0,
            vouchers_redeemed: 0,
            skips: 0,
            rerolls: 0,
            rounds_played: 0,
            lowest_rank: 2,
            face_cards_in_hand: 0,
            kings_in_hand: 0,
            queens_in_hand: 0,
            steel_cards_in_deck: 0,
            stone_cards_in_deck: 0,
            nine_cards_in_deck: 0,
            enhanced_cards_in_deck: 0,
            first_played_card: None,
            last_hand_type: None,
            hands_played_this_round: 0,
            current_hand_played_this_round: 0,
            current_hand_played_total: 0,
            last_hand_card_count: 0,
            last_hand_had_ace: false,
            last_hand_had_face: false,
            discarded_jacks: 0,
            boss_blind: false,
            hand_repeated: false,
            probability_multiplier: 1.0,
            all_cards_black: false,
            all_cards_hearts: false,
            pareidolia: false,
            smeared: false,
            starting_deck_size: 52,
            round_discards_used: 0,
            retrigger_counts: [1; 5],
            first_hand: false,
            last_hand: false,
            most_played_hand: PokerHand::HighCard,
            played_is_most_played: false,
        }
    }
}

pub fn card_is_suit(card: Card, suit: Suit, smeared: bool) -> bool {
    if card.enhancement == Enhancement::Stone {
        return false;
    }
    if card.enhancement == Enhancement::Wild && !card.debuffed {
        return true;
    }
    if card.suit == suit {
        return true;
    }
    smeared
        && matches!(
            (card.suit, suit),
            (Suit::Spades, Suit::Clubs)
                | (Suit::Clubs, Suit::Spades)
                | (Suit::Hearts, Suit::Diamonds)
                | (Suit::Diamonds, Suit::Hearts)
        )
}

pub fn card_is_face(card: Card, pareidolia: bool) -> bool {
    pareidolia
        || (card.enhancement != Enhancement::Stone
            && matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King))
}

pub fn card_is_rank(card: Card, rank: Rank) -> bool {
    card.enhancement != Enhancement::Stone && card.rank == rank
}

pub fn card_nominal_value(card: Card) -> u8 {
    if card.enhancement == Enhancement::Stone {
        0
    } else {
        card.rank.chips() as u8
    }
}

fn chance(
    rng: &mut RunRng,
    context: &JokerContext,
    key: &str,
    numerator: u64,
    denominator: u64,
) -> bool {
    let scaled = (numerator as f64 * context.probability_multiplier).floor() as u64;
    rng.chance(key, scaled.min(denominator), denominator)
}

pub fn hand_contains(hand: PokerHand, target: PokerHand) -> bool {
    match target {
        PokerHand::Pair => matches!(
            hand,
            PokerHand::Pair
                | PokerHand::TwoPair
                | PokerHand::ThreeOfAKind
                | PokerHand::FullHouse
                | PokerHand::FourOfAKind
                | PokerHand::FiveOfAKind
                | PokerHand::FlushHouse
                | PokerHand::FlushFive
        ),
        PokerHand::ThreeOfAKind => matches!(
            hand,
            PokerHand::ThreeOfAKind
                | PokerHand::FullHouse
                | PokerHand::FourOfAKind
                | PokerHand::FiveOfAKind
                | PokerHand::FlushHouse
                | PokerHand::FlushFive
        ),
        PokerHand::TwoPair => matches!(
            hand,
            PokerHand::TwoPair | PokerHand::FullHouse | PokerHand::FlushHouse
        ),
        PokerHand::FourOfAKind => matches!(
            hand,
            PokerHand::FourOfAKind | PokerHand::FiveOfAKind | PokerHand::FlushFive
        ),
        PokerHand::Straight => matches!(
            hand,
            PokerHand::Straight | PokerHand::StraightFlush | PokerHand::RoyalFlush
        ),
        PokerHand::Flush => matches!(
            hand,
            PokerHand::Flush
                | PokerHand::StraightFlush
                | PokerHand::RoyalFlush
                | PokerHand::FlushHouse
                | PokerHand::FlushFive
        ),
        _ => hand.canonical() == target.canonical(),
    }
}

fn scoring_count(
    score: &ScoreResult,
    cards: &[Card],
    context: &JokerContext,
    predicate: impl Fn(Card) -> bool,
) -> usize {
    score
        .scoring_indices
        .iter()
        .map(|index| {
            if !cards[*index].debuffed && predicate(cards[*index]) {
                context.retrigger_counts.get(*index).copied().unwrap_or(1)
            } else {
                0
            }
        })
        .sum()
}

pub fn apply_jokers(
    score: &mut ScoreResult,
    cards: &[Card],
    jokers: &[Joker],
    discards_left: u32,
    deck_len: usize,
    rng: &mut RunRng,
) {
    let context = JokerContext {
        discards_left,
        deck_len,
        full_deck_len: deck_len,
        hand_len: cards.len(),
        joker_count: jokers.len(),
        lowest_rank: cards
            .iter()
            .map(|card| card.rank)
            .min()
            .map(Rank::value)
            .unwrap_or(2),
        ..JokerContext::default()
    };
    apply_jokers_with_context(score, cards, jokers, &context, rng);
}

/// 按 Joker 排列顺序应用计分效果，并解析 Blueprint/Brainstorm 复制链。
pub fn apply_jokers_with_context(
    score: &mut ScoreResult,
    cards: &[Card],
    jokers: &[Joker],
    context: &JokerContext,
    rng: &mut RunRng,
) {
    apply_jokers_with_context_depth(score, cards, jokers, context, rng, 0);
}

pub fn blueprint_compat(kind: JokerKind) -> bool {
    !matches!(
        kind,
        JokerKind::FourFingers
            | JokerKind::CreditCard
            | JokerKind::Chaos
            | JokerKind::DelayedGrat
            | JokerKind::Pareidolia
            | JokerKind::Egg
            | JokerKind::Splash
            | JokerKind::SixthSense
            | JokerKind::Shortcut
            | JokerKind::Cloud9
            | JokerKind::Rocket
            | JokerKind::MidasMask
            | JokerKind::Gift
            | JokerKind::TurtleBean
            | JokerKind::ToTheMoon
            | JokerKind::Juggler
            | JokerKind::Drunkard
            | JokerKind::Golden
            | JokerKind::Trading
            | JokerKind::MrBones
            | JokerKind::Troubadour
            | JokerKind::Smeared
            | JokerKind::RingMaster
            | JokerKind::MerryAndy
            | JokerKind::Oops
            | JokerKind::Invisible
            | JokerKind::Satellite
            | JokerKind::Astronomer
            | JokerKind::Chicot
    )
}

/// 解析 Blueprint / Brainstorm 复制链；任意环节被 debuff 或目标不兼容时返回 None。
pub fn resolve_copy_target(jokers: &[Joker], start: usize) -> Option<usize> {
    let mut current = start;
    let mut visited = Vec::new();
    loop {
        if visited.contains(&current) {
            return None;
        }
        visited.push(current);
        let joker = jokers.get(current)?;
        if joker.debuffed {
            return None;
        }
        match joker.kind {
            JokerKind::Blueprint => {
                if current + 1 >= jokers.len() {
                    return None;
                }
                current += 1;
            }
            JokerKind::Brainstorm => {
                if current == 0 {
                    return None;
                }
                current = 0;
            }
            kind => {
                if current != start && !blueprint_compat(kind) {
                    return None;
                }
                return Some(current);
            }
        }
    }
}

/// 逐张计分牌单次触发时执行牌面触发类 Joker（含 Blueprint/Brainstorm 复制）。
pub struct CardScoreEffects {
    pub money: i32,
    pub hiker_chips: i32,
    pub eight_ball_tarots: usize,
    pub wee_joker_indices: Vec<usize>,
}

#[allow(clippy::too_many_arguments)]
pub fn apply_on_scored_card_jokers(
    score: &mut ScoreResult,
    card: Card,
    is_first_face: bool,
    jokers: &[Joker],
    context: &JokerContext,
    rng: &mut RunRng,
) -> CardScoreEffects {
    let mut fx = CardScoreEffects {
        money: 0,
        hiker_chips: 0,
        eight_ball_tarots: 0,
        wee_joker_indices: Vec::new(),
    };
    if card.debuffed {
        return fx;
    }
    for index in 0..jokers.len() {
        let Some(target) = resolve_copy_target(jokers, index) else {
            continue;
        };
        let is_copy = target != index;
        let joker = &jokers[target];
        match joker.kind {
            JokerKind::GreedyJoker if card_is_suit(card, Suit::Diamonds, context.smeared) => {
                score.total_mult += 3.0;
            }
            JokerKind::LustyJoker if card_is_suit(card, Suit::Hearts, context.smeared) => {
                score.total_mult += 3.0;
            }
            JokerKind::WrathfulJoker if card_is_suit(card, Suit::Spades, context.smeared) => {
                score.total_mult += 3.0;
            }
            JokerKind::GluttonousJoker if card_is_suit(card, Suit::Clubs, context.smeared) => {
                score.total_mult += 3.0;
            }
            JokerKind::WalkieTalkie
                if card_is_rank(card, Rank::Four) || card_is_rank(card, Rank::Ten) =>
            {
                score.total_chips += 10.0;
                score.total_mult += 4.0;
            }
            JokerKind::Scholar if card_is_rank(card, Rank::Ace) => {
                score.total_chips += 20.0;
                score.total_mult += 4.0;
            }
            JokerKind::Smiley if card_is_face(card, context.pareidolia) => {
                score.total_mult += 5.0;
            }
            JokerKind::ScaryFace if card_is_face(card, context.pareidolia) => {
                score.total_chips += 30.0;
            }
            JokerKind::Fibonacci
                if card.enhancement != Enhancement::Stone
                    && matches!(
                        card.rank,
                        Rank::Ace | Rank::Two | Rank::Three | Rank::Five | Rank::Eight
                    ) =>
            {
                score.total_mult += 8.0;
            }
            JokerKind::EvenSteven
                if card.enhancement != Enhancement::Stone
                    && matches!(
                        card.rank,
                        Rank::Two | Rank::Four | Rank::Six | Rank::Eight | Rank::Ten
                    ) =>
            {
                score.total_mult += 4.0;
            }
            JokerKind::OddTodd
                if card.enhancement != Enhancement::Stone
                    && matches!(
                        card.rank,
                        Rank::Ace | Rank::Three | Rank::Five | Rank::Seven | Rank::Nine
                    ) =>
            {
                score.total_chips += 31.0;
            }
            JokerKind::Arrowhead if card_is_suit(card, Suit::Spades, context.smeared) => {
                score.total_chips += 50.0;
            }
            JokerKind::OnyxAgate if card_is_suit(card, Suit::Clubs, context.smeared) => {
                score.total_mult += 7.0;
            }
            JokerKind::RoughGem if card_is_suit(card, Suit::Diamonds, context.smeared) => {
                fx.money += 1;
            }
            JokerKind::Ticket if card.enhancement == Enhancement::Gold => {
                fx.money += 4;
            }
            JokerKind::Bloodstone if card_is_suit(card, Suit::Hearts, context.smeared) => {
                if chance(rng, context, "bloodstone", 1, 2) {
                    score.total_mult *= 1.5;
                }
            }
            JokerKind::Triboulet
                if card_is_rank(card, Rank::King) || card_is_rank(card, Rank::Queen) =>
            {
                score.total_mult *= 2.0;
            }
            JokerKind::Photograph if is_first_face => {
                score.total_mult *= 2.0;
            }
            JokerKind::Ancient => {
                let suit =
                    Suit::from_index((joker.state.saturating_sub(1)) as u8).unwrap_or(Suit::Spades);
                if card_is_suit(card, suit, context.smeared) {
                    score.total_mult *= 1.5;
                }
            }
            JokerKind::Idol if joker.state > 0 => {
                let encoded = joker.state - 1;
                let rank = Rank::from_value((encoded / 4) as u8 + 2);
                let suit = Suit::from_index((encoded % 4) as u8);
                if let (Some(rank), Some(suit)) = (rank, suit)
                    && card_is_rank(card, rank)
                    && card_is_suit(card, suit, context.smeared)
                {
                    score.total_mult *= 2.0;
                }
            }
            JokerKind::Business if card_is_face(card, context.pareidolia) => {
                if chance(rng, context, "business", 1, 2) {
                    fx.money += 2;
                }
            }
            JokerKind::Number8Ball if card_is_rank(card, Rank::Eight) => {
                if chance(rng, context, "8ball", 1, 4) {
                    fx.eight_ball_tarots += 1;
                }
            }
            JokerKind::Hiker => {
                fx.hiker_chips += 5;
            }
            JokerKind::Wee if !is_copy && card_is_rank(card, Rank::Two) => {
                fx.wee_joker_indices.push(index);
            }
            _ => {}
        }
    }
    fx
}

/// 逐张留存手牌单次触发时执行留存类 Joker（含 Blueprint/Brainstorm 复制）。
pub fn apply_held_card_jokers(
    score: &mut ScoreResult,
    card: Card,
    is_raised_fist_card: bool,
    jokers: &[Joker],
    context: &JokerContext,
    rng: &mut RunRng,
) -> i32 {
    let mut money = 0;
    if card.debuffed {
        return money;
    }
    for index in 0..jokers.len() {
        let Some(target) = resolve_copy_target(jokers, index) else {
            continue;
        };
        let joker = &jokers[target];
        match joker.kind {
            JokerKind::Baron if card_is_rank(card, Rank::King) => {
                score.total_mult *= 1.5;
            }
            JokerKind::ShootTheMoon if card_is_rank(card, Rank::Queen) => {
                score.total_mult += 13.0;
            }
            JokerKind::RaisedFist if is_raised_fist_card => {
                score.total_mult += 2.0 * f64::from(card_nominal_value(card));
            }
            JokerKind::ReservedParking
                if card_is_face(card, context.pareidolia)
                    && chance(rng, context, "parking", 1, 2) =>
            {
                money += 1;
            }
            _ => {}
        }
    }
    money
}

fn flower_pot_matches(score: &ScoreResult, cards: &[Card], smeared: bool) -> bool {
    let mut suits = [false; 4];
    let mut wilds = 0_usize;
    let mut red_count = 0_usize;
    let mut black_count = 0_usize;
    for &index in &score.scoring_indices {
        let card = cards[index];
        if card.debuffed || card.enhancement == Enhancement::Stone {
            continue;
        }
        if card.enhancement == Enhancement::Wild {
            wilds += 1;
        } else if smeared {
            match card.suit {
                Suit::Hearts | Suit::Diamonds => red_count += 1,
                Suit::Spades | Suit::Clubs => black_count += 1,
            }
        } else {
            suits[card.suit.index() as usize] = true;
        }
    }
    if smeared {
        let need_red = 2_usize.saturating_sub(red_count);
        let need_black = 2_usize.saturating_sub(black_count);
        wilds >= need_red + need_black
    } else {
        wilds >= suits.iter().filter(|present| !**present).count()
    }
}

fn seeing_double_matches(score: &ScoreResult, cards: &[Card], smeared: bool) -> bool {
    let mut clubs = 0_usize;
    let mut other = 0_usize;
    let mut wilds = 0_usize;
    for &index in &score.scoring_indices {
        let card = cards[index];
        if card.debuffed || card.enhancement == Enhancement::Stone {
            continue;
        }
        if card.enhancement == Enhancement::Wild {
            wilds += 1;
        } else if smeared {
            if matches!(card.suit, Suit::Clubs | Suit::Spades) {
                clubs += 1;
                other += 1;
            } else {
                other += 1;
            }
        } else if card.suit == Suit::Clubs {
            clubs += 1;
        } else {
            other += 1;
        }
    }
    if smeared {
        (clubs > 0 && other > 0) || (wilds >= 1 && (clubs + other + wilds) >= 2)
    } else {
        (clubs > 0 && other > 0)
            || (clubs > 0 && wilds > 0)
            || (other > 0 && wilds > 0)
            || wilds >= 2
    }
}

/// 独立 Joker 计分阶段（供 RunState::play 精确管线调用）：
/// 按从左到右顺序：Foil/Holo -> Joker 独立主效果 -> Uncommon 触发 Baseball Card -> Polychrome。
pub fn apply_independent_jokers(
    score: &mut ScoreResult,
    cards: &[Card],
    jokers: &[Joker],
    context: &JokerContext,
    rng: &mut RunRng,
) {
    let baseball_count = (0..jokers.len())
        .filter(|&i| {
            resolve_copy_target(jokers, i)
                .is_some_and(|target| jokers[target].kind == JokerKind::Baseball)
        })
        .count();

    for (joker_index, raw_joker) in jokers.iter().enumerate() {
        if raw_joker.debuffed {
            continue;
        }
        match raw_joker.edition {
            Edition::Foil => score.total_chips += 50.0,
            Edition::Holographic => score.total_mult += 10.0,
            _ => {}
        }
        if let Some(target) = resolve_copy_target(jokers, joker_index) {
            let joker = &jokers[target];
            apply_single_independent_joker(score, cards, jokers, target, joker, context, rng);
        }
        if raw_joker.kind.rarity() == Rarity::Uncommon && baseball_count > 0 {
            score.total_mult *= 1.5_f64.powi(baseball_count as i32);
        }
        if raw_joker.edition == Edition::Polychrome {
            score.total_mult *= 1.5;
        }
    }
    score.recalculate();
}

fn apply_single_independent_joker(
    score: &mut ScoreResult,
    cards: &[Card],
    jokers: &[Joker],
    target_index: usize,
    joker: &Joker,
    context: &JokerContext,
    rng: &mut RunRng,
) {
    match joker.kind {
        JokerKind::Joker => score.total_mult += 4.0,
        JokerKind::Jolly if hand_contains(score.hand, PokerHand::Pair) => score.total_mult += 8.0,
        JokerKind::Zany if hand_contains(score.hand, PokerHand::ThreeOfAKind) => {
            score.total_mult += 12.0
        }
        JokerKind::Mad if hand_contains(score.hand, PokerHand::TwoPair) => score.total_mult += 10.0,
        JokerKind::Crazy if hand_contains(score.hand, PokerHand::Straight) => {
            score.total_mult += 12.0
        }
        JokerKind::Droll if hand_contains(score.hand, PokerHand::Flush) => score.total_mult += 10.0,
        JokerKind::Sly if hand_contains(score.hand, PokerHand::Pair) => score.total_chips += 50.0,
        JokerKind::Wily if hand_contains(score.hand, PokerHand::ThreeOfAKind) => {
            score.total_chips += 100.0
        }
        JokerKind::Clever if hand_contains(score.hand, PokerHand::TwoPair) => {
            score.total_chips += 80.0
        }
        JokerKind::Devious if hand_contains(score.hand, PokerHand::Straight) => {
            score.total_chips += 100.0
        }
        JokerKind::Crafty if hand_contains(score.hand, PokerHand::Flush) => {
            score.total_chips += 80.0
        }
        JokerKind::Half if cards.len() <= 3 => score.total_mult += 20.0,
        JokerKind::Banner => score.total_chips += 30.0 * f64::from(context.discards_left),
        JokerKind::MysticSummit if context.discards_left == 0 => score.total_mult += 15.0,
        JokerKind::Misprint => score.total_mult += rng.below("misprint", 24) as f64,
        JokerKind::BlueJoker => score.total_chips += 2.0 * context.deck_len as f64,
        JokerKind::Abstract => score.total_mult += 3.0 * context.joker_count as f64,
        JokerKind::Bull => score.total_chips += 2.0 * f64::from(context.money.max(0)),
        JokerKind::Bootstraps => {
            score.total_mult += 2.0 * (i64::from(context.money.max(0)) / 5) as f64
        }
        JokerKind::Stuntman => score.total_chips += 250.0,
        JokerKind::Duo if hand_contains(score.hand, PokerHand::Pair) => score.total_mult *= 2.0,
        JokerKind::Trio if hand_contains(score.hand, PokerHand::ThreeOfAKind) => {
            score.total_mult *= 3.0
        }
        JokerKind::Family if hand_contains(score.hand, PokerHand::FourOfAKind) => {
            score.total_mult *= 4.0
        }
        JokerKind::Order if hand_contains(score.hand, PokerHand::Straight) => {
            score.total_mult *= 3.0
        }
        JokerKind::Tribe if hand_contains(score.hand, PokerHand::Flush) => score.total_mult *= 2.0,
        JokerKind::Blackboard if context.all_cards_black => score.total_mult *= 3.0,
        JokerKind::FlowerPot if flower_pot_matches(score, cards, context.smeared) => {
            score.total_mult *= 3.0
        }
        JokerKind::DriversLicense if context.enhanced_cards_in_deck >= 16 => {
            score.total_mult *= 3.0
        }
        JokerKind::SeeingDouble if seeing_double_matches(score, cards, context.smeared) => {
            score.total_mult *= 2.0
        }
        JokerKind::SteelJoker => {
            score.total_mult *= 1.0 + context.steel_cards_in_deck as f64 * 0.2;
        }
        JokerKind::Glass
        | JokerKind::Hologram
        | JokerKind::Constellation
        | JokerKind::Vampire
        | JokerKind::LuckyCat
        | JokerKind::Campfire
        | JokerKind::Ramen
        | JokerKind::Cavendish
        | JokerKind::HitTheRoad
        | JokerKind::Madness
        | JokerKind::Caino
        | JokerKind::Yorick => score.total_mult *= joker.x_mult,
        JokerKind::Throwback => {
            let x = if joker.x_mult > 1.0 && context.skips == 0 {
                joker.x_mult
            } else {
                1.0 + 0.25 * f64::from(context.skips)
            };
            score.total_mult *= x;
        }
        JokerKind::Obelisk => {
            let x = if joker.x_mult > 1.0 {
                joker.x_mult
            } else {
                1.0 + joker.state as f64 * 0.2
            };
            score.total_mult *= x;
        }
        JokerKind::Stone => {
            score.total_chips += 25.0 * context.stone_cards_in_deck as f64;
        }
        JokerKind::Stencil => {
            let stencils = jokers
                .iter()
                .filter(|other| other.kind == JokerKind::Stencil)
                .count() as i64;
            let x = (context.joker_slots as i64 - context.joker_count as i64 + stencils).max(1);
            score.total_mult *= x as f64;
        }
        JokerKind::Popcorn
        | JokerKind::GreenJoker
        | JokerKind::RideTheBus
        | JokerKind::Trousers
        | JokerKind::RedCard
        | JokerKind::Flash
        | JokerKind::GrosMichel
        | JokerKind::Ceremonial => score.total_mult += joker.state as f64,
        JokerKind::IceCream
        | JokerKind::Square
        | JokerKind::Runner
        | JokerKind::Wee
        | JokerKind::Castle => score.total_chips += joker.state as f64,
        JokerKind::Supernova => score.total_mult += context.current_hand_played_total as f64,
        JokerKind::FortuneTeller => {
            let mult = if context.tarots_used > 0 {
                f64::from(context.tarots_used)
            } else {
                joker.state as f64
            };
            score.total_mult += mult;
        }
        JokerKind::CardSharp if context.hand_repeated => score.total_mult *= 3.0,
        JokerKind::Acrobat if context.last_hand => score.total_mult *= 3.0,
        JokerKind::LoyaltyCard => {
            if joker.state == 0 {
                score.total_mult *= 4.0;
            }
        }
        JokerKind::Erosion => {
            let missing = context
                .starting_deck_size
                .saturating_sub(context.full_deck_len);
            score.total_mult += 4.0 * missing as f64;
        }
        JokerKind::Swashbuckler => {
            let value = jokers
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != target_index)
                .map(|(_, other)| other.sell_value())
                .sum::<i32>();
            score.total_mult += f64::from(value);
        }
        _ => {}
    }
}

fn apply_jokers_with_context_depth(
    score: &mut ScoreResult,
    cards: &[Card],
    jokers: &[Joker],
    context: &JokerContext,
    rng: &mut RunRng,
    depth: usize,
) {
    if depth >= 8 {
        return;
    }
    let baseball_count = (0..jokers.len())
        .filter(|&i| {
            resolve_copy_target(jokers, i)
                .is_some_and(|target| jokers[target].kind == JokerKind::Baseball)
        })
        .count();

    for (joker_index, raw_joker) in jokers.iter().enumerate() {
        if raw_joker.debuffed {
            continue;
        }
        if raw_joker.edition == Edition::Foil {
            score.total_chips += 50.0;
        }
        if raw_joker.edition == Edition::Holographic {
            score.total_mult += 10.0;
        }
        if let Some(target) = resolve_copy_target(jokers, joker_index) {
            let joker = &jokers[target];
            match joker.kind {
                JokerKind::GreedyJoker => {
                    score.total_mult += 3.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_suit(card, Suit::Diamonds, context.smeared)
                        }) as f64;
                }
                JokerKind::LustyJoker => {
                    score.total_mult += 3.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_suit(card, Suit::Hearts, context.smeared)
                        }) as f64;
                }
                JokerKind::WrathfulJoker => {
                    score.total_mult += 3.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_suit(card, Suit::Spades, context.smeared)
                        }) as f64;
                }
                JokerKind::GluttonousJoker => {
                    score.total_mult += 3.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_suit(card, Suit::Clubs, context.smeared)
                        }) as f64;
                }
                JokerKind::RaisedFist if context.lowest_rank > 0 => {
                    score.total_mult += 2.0 * f64::from(context.lowest_rank);
                }
                JokerKind::ShootTheMoon => score.total_mult += 13.0 * context.queens_in_hand as f64,
                JokerKind::WalkieTalkie => {
                    let count = scoring_count(score, cards, context, |card| {
                        card_is_rank(card, Rank::Four) || card_is_rank(card, Rank::Ten)
                    });
                    score.total_chips += 10.0 * count as f64;
                    score.total_mult += 4.0 * count as f64;
                }
                JokerKind::Scholar => {
                    let count =
                        scoring_count(score, cards, context, |card| card_is_rank(card, Rank::Ace));
                    score.total_chips += 20.0 * count as f64;
                    score.total_mult += 4.0 * count as f64;
                }
                JokerKind::Smiley => {
                    score.total_mult += 5.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_face(card, context.pareidolia)
                        }) as f64;
                }
                JokerKind::ScaryFace => {
                    score.total_chips += 30.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_face(card, context.pareidolia)
                        }) as f64;
                }
                JokerKind::Fibonacci => {
                    let count = scoring_count(score, cards, context, |card| {
                        card.enhancement != Enhancement::Stone
                            && matches!(
                                card.rank,
                                Rank::Ace | Rank::Two | Rank::Three | Rank::Five | Rank::Eight
                            )
                    });
                    score.total_mult += 8.0 * count as f64;
                }
                JokerKind::EvenSteven => {
                    let count = scoring_count(score, cards, context, |card| {
                        card.enhancement != Enhancement::Stone
                            && matches!(
                                card.rank,
                                Rank::Two | Rank::Four | Rank::Six | Rank::Eight | Rank::Ten
                            )
                    });
                    score.total_mult += 4.0 * count as f64;
                }
                JokerKind::OddTodd => {
                    let count = scoring_count(score, cards, context, |card| {
                        card.enhancement != Enhancement::Stone
                            && matches!(
                                card.rank,
                                Rank::Ace | Rank::Three | Rank::Five | Rank::Seven | Rank::Nine
                            )
                    });
                    score.total_chips += 31.0 * count as f64;
                }
                JokerKind::Arrowhead => {
                    score.total_chips += 50.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_suit(card, Suit::Spades, context.smeared)
                        }) as f64;
                }
                JokerKind::OnyxAgate => {
                    score.total_mult += 7.0
                        * scoring_count(score, cards, context, |card| {
                            card_is_suit(card, Suit::Clubs, context.smeared)
                        }) as f64;
                }
                JokerKind::Bloodstone => {
                    let count = scoring_count(score, cards, context, |card| {
                        card_is_suit(card, Suit::Hearts, context.smeared)
                    });
                    for _ in 0..count {
                        if chance(rng, context, "bloodstone", 1, 2) {
                            score.total_mult *= 1.5;
                        }
                    }
                }
                JokerKind::Triboulet => {
                    let count = scoring_count(score, cards, context, |card| {
                        card_is_rank(card, Rank::King) || card_is_rank(card, Rank::Queen)
                    });
                    score.total_mult *= 2.0_f64.powi(count as i32);
                }
                JokerKind::Photograph => {
                    if let Some(&index) = score.scoring_indices.iter().find(|&&index| {
                        !cards[index].debuffed && card_is_face(cards[index], context.pareidolia)
                    }) {
                        let retriggers = context.retrigger_counts.get(index).copied().unwrap_or(1);
                        score.total_mult *= 2.0_f64.powi(retriggers as i32);
                    }
                }
                JokerKind::Baron => {
                    score.total_mult *= 1.5_f64.powi(context.kings_in_hand as i32);
                }
                JokerKind::Ancient => {
                    let suit = Suit::from_index((joker.state.saturating_sub(1)) as u8)
                        .unwrap_or(Suit::Spades);
                    let count = scoring_count(score, cards, context, |card| {
                        card_is_suit(card, suit, context.smeared)
                    });
                    score.total_mult *= 1.5_f64.powi(count as i32);
                }
                JokerKind::Idol => {
                    if joker.state > 0 {
                        let encoded = joker.state - 1;
                        let rank = Rank::from_value((encoded / 4) as u8 + 2);
                        let suit = Suit::from_index((encoded % 4) as u8);
                        if let (Some(rank), Some(suit)) = (rank, suit) {
                            let count = scoring_count(score, cards, context, |card| {
                                card_is_rank(card, rank)
                                    && card_is_suit(card, suit, context.smeared)
                            });
                            if count > 0 {
                                score.total_mult *= 2.0_f64.powi(count as i32);
                            }
                        }
                    }
                }
                JokerKind::Baseball => {}
                _ => {
                    apply_single_independent_joker(
                        score, cards, jokers, target, joker, context, rng,
                    );
                }
            }
        }
        if raw_joker.kind.rarity() == Rarity::Uncommon && baseball_count > 0 {
            score.total_mult *= 1.5_f64.powi(baseball_count as i32);
        }
        if raw_joker.edition == Edition::Polychrome {
            score.total_mult *= 1.5;
        }
    }
    score.recalculate();
}

#[derive(Debug, Clone, PartialEq)]
pub enum JokerEvent {
    Money(i32),
    AddTarot(&'static str),
    AddPlanet,
    AddSpectral(&'static str),
    AddJoker(JokerKind),
    AddRandomJokerOfRarity {
        rarity: Rarity,
        append: &'static str,
    },
    DestroyJoker(usize),
    GrosMichelExtinct,
    AddHandSize(i32),
    AddRoundHands(i32),
    AddHands(i32),
    AddDiscards(i32),
    ClearDiscards,
    AddJokerSlots(i32),
    AddConsumableSlots(i32),
    AddTag(TagKind),
    AddCardToHand(Card),
    AddCardToDeck(Card),
    CopyRandomConsumableNegative,
    IncreaseSellValues,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JokerHook {
    BeforeHand,
    AfterHand,
    EndRound,
    Discard {
        count: usize,
    },
    Skip,
    PackSkipped,
    Reroll,
    ConsumableUsed {
        tarot: bool,
        planet: bool,
        spectral: bool,
    },
    CardAdded,
    JokerSold,
    CardSold,
    GlassBroken,
    BlindSelected,
    BossDefeated,
    PackOpened,
    ShopEnd,
}

/// 触发指定生命周期钩子，返回需要 RunState 处理的事件。
/// 缩放/自毁/回合末经济钩子仅由本体触发；可复制的 utility/creation 钩子同步支持 Blueprint/Brainstorm 复制。
pub fn trigger_jokers(
    jokers: &mut [Joker],
    hook: JokerHook,
    context: &JokerContext,
    rng: &mut RunRng,
) -> Vec<JokerEvent> {
    let mut events = Vec::new();
    let joker_count = jokers.len();
    let sell_values: Vec<i32> = jokers.iter().map(|joker| joker.sell_value()).collect();
    let eternal_flags: Vec<bool> = jokers
        .iter()
        .map(|joker| joker.stickers.contains(&Sticker::Eternal))
        .collect();
    let copy_targets: Vec<Option<usize>> = (0..joker_count)
        .map(|index| resolve_copy_target(jokers, index))
        .collect();
    let kinds: Vec<JokerKind> = jokers.iter().map(|joker| joker.kind).collect();

    for index in 0..joker_count {
        if jokers[index].debuffed {
            continue;
        }
        if let Some(target) = copy_targets[index] {
            match (kinds[target], hook) {
                (JokerKind::Burglar, JokerHook::BlindSelected) => {
                    events.push(JokerEvent::AddRoundHands(3));
                    events.push(JokerEvent::ClearDiscards);
                }
                (JokerKind::Certificate, JokerHook::BlindSelected) => {
                    let seals = [Seal::Gold, Seal::Red, Seal::Blue, Seal::Purple];
                    let mut card = Card::new(
                        Rank::ALL[rng.below("cert_fr", 13) as usize],
                        Suit::ALL[rng.below("cert_fr", 4) as usize],
                    );
                    card.seal = seals[rng.below("certsl", 4) as usize];
                    events.push(JokerEvent::AddCardToHand(card));
                }
                (JokerKind::Marble, JokerHook::BlindSelected) => {
                    let mut card = Card::new(
                        Rank::ALL[rng.below("marb_fr", 13) as usize],
                        Suit::ALL[rng.below("marb_fr", 4) as usize],
                    );
                    card.enhancement = Enhancement::Stone;
                    events.push(JokerEvent::AddCardToDeck(card));
                }
                (JokerKind::RiffRaff, JokerHook::BlindSelected) => {
                    events.push(JokerEvent::AddRandomJokerOfRarity {
                        rarity: Rarity::Common,
                        append: "rif",
                    });
                    events.push(JokerEvent::AddRandomJokerOfRarity {
                        rarity: Rarity::Common,
                        append: "rif",
                    });
                }
                (JokerKind::Cartomancer, JokerHook::BlindSelected) => {
                    events.push(JokerEvent::AddTarot("car"));
                }
                (JokerKind::Vagabond, JokerHook::AfterHand) => {
                    if context.money <= 4 {
                        events.push(JokerEvent::AddTarot("vag"));
                    }
                }
                (JokerKind::Superposition, JokerHook::AfterHand)
                    if context
                        .last_hand_type
                        .is_some_and(|hand| hand_contains(hand, PokerHand::Straight))
                        && context.last_hand_had_ace =>
                {
                    events.push(JokerEvent::AddTarot("sup"));
                }
                (JokerKind::Seance, JokerHook::AfterHand)
                    if matches!(
                        context.last_hand_type,
                        Some(PokerHand::StraightFlush | PokerHand::RoyalFlush)
                    ) =>
                {
                    events.push(JokerEvent::AddSpectral("sea"));
                }
                (JokerKind::Hallucination, JokerHook::PackOpened) => {
                    if chance(rng, context, "halu", 1, 2) {
                        events.push(JokerEvent::AddTarot("hal"));
                    }
                }
                (JokerKind::Dna, JokerHook::BeforeHand)
                    if context.hands_played_this_round == 1
                        && context.last_hand_card_count == 1 =>
                {
                    if let Some(card) = context.first_played_card {
                        events.push(JokerEvent::AddCardToHand(card));
                    }
                }
                (JokerKind::Perkeo, JokerHook::ShopEnd) => {
                    events.push(JokerEvent::CopyRandomConsumableNegative);
                }
                _ => {}
            }
        }

        let joker = &mut jokers[index];
        match (joker.kind, hook) {
            (JokerKind::GreenJoker, JokerHook::BeforeHand) => joker.state += 1,
            (JokerKind::GreenJoker, JokerHook::Discard { .. }) => {
                joker.state = (joker.state - 1).max(0);
            }
            (JokerKind::Trousers, JokerHook::BeforeHand)
                if context
                    .last_hand_type
                    .is_some_and(|hand| hand_contains(hand, PokerHand::TwoPair)) =>
            {
                joker.state += 2;
            }
            (JokerKind::Square, JokerHook::BeforeHand) if context.last_hand_card_count == 4 => {
                joker.state += 4;
            }
            (JokerKind::Runner, JokerHook::BeforeHand)
                if context
                    .last_hand_type
                    .is_some_and(|hand| hand_contains(hand, PokerHand::Straight)) =>
            {
                joker.state += 15;
            }
            (JokerKind::Obelisk, JokerHook::BeforeHand) => {
                if context.played_is_most_played {
                    joker.state = 0;
                    joker.x_mult = 1.0;
                } else {
                    joker.state += 1;
                    joker.x_mult = 1.0 + joker.state as f64 * 0.2;
                }
            }
            (JokerKind::LoyaltyCard, JokerHook::AfterHand) => {
                if joker.state == 0 {
                    joker.state = 5;
                } else {
                    joker.state -= 1;
                }
            }
            (JokerKind::RedCard, JokerHook::PackSkipped) => joker.state += 3,
            (JokerKind::Flash, JokerHook::Reroll) => joker.state += 2,
            (JokerKind::FortuneTeller, JokerHook::ConsumableUsed { tarot, .. }) if tarot => {
                joker.state += 1;
            }
            (JokerKind::Constellation, JokerHook::ConsumableUsed { planet, .. }) if planet => {
                joker.x_mult += 0.1;
            }
            (JokerKind::Hologram, JokerHook::CardAdded) => joker.x_mult += 0.25,
            (JokerKind::Glass, JokerHook::GlassBroken) => joker.x_mult += 0.75,
            (JokerKind::Throwback, JokerHook::Skip) => {
                joker.x_mult = 1.0 + 0.25 * f64::from(context.skips);
            }
            (JokerKind::Ramen, JokerHook::Discard { count }) => {
                joker.x_mult = (joker.x_mult - 0.01 * count as f64).max(1.0);
                if joker.x_mult <= 1.0 + 1e-9 {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::HitTheRoad, JokerHook::Discard { .. }) => {
                joker.x_mult += 0.5 * context.discarded_jacks as f64;
            }
            (JokerKind::HitTheRoad, JokerHook::EndRound) => joker.x_mult = 1.0,
            (JokerKind::Yorick, JokerHook::Discard { count }) => {
                joker.state += count as i64;
                let levels = joker.state / 23;
                if levels > 0 {
                    joker.x_mult += levels as f64;
                    joker.state %= 23;
                }
            }
            (JokerKind::Campfire, JokerHook::JokerSold | JokerHook::CardSold) => {
                joker.x_mult += 0.25;
            }
            (JokerKind::Campfire, JokerHook::BossDefeated) => joker.x_mult = 1.0,
            (JokerKind::Egg, JokerHook::EndRound) => joker.sell_bonus += 3,
            (JokerKind::Rocket, JokerHook::EndRound) => {
                if context.boss_blind {
                    joker.state += 1;
                }
            }
            (JokerKind::Popcorn, JokerHook::EndRound) => {
                joker.state -= 4;
                if joker.state <= 0 {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::IceCream, JokerHook::AfterHand) => {
                joker.state -= 5;
                if joker.state <= 0 {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::TurtleBean, JokerHook::EndRound) => {
                joker.state -= 1;
                events.push(JokerEvent::AddHandSize(-1));
                if joker.state <= 0 {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::Cavendish, JokerHook::EndRound) => {
                if chance(rng, context, "cavendish", 1, 1000) {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::GrosMichel, JokerHook::EndRound) => {
                if chance(rng, context, "gros_michel", 1, 6) {
                    events.push(JokerEvent::DestroyJoker(index));
                    events.push(JokerEvent::GrosMichelExtinct);
                }
            }
            (JokerKind::Ancient, JokerHook::EndRound) => {
                let current_suit = (joker.state.saturating_sub(1)) as u8;
                let others: Vec<u8> = (0..4).filter(|&s| s != current_suit).collect();
                let next_suit = others[rng.below("anc", others.len() as u64) as usize];
                joker.state = i64::from(next_suit) + 1;
            }
            (JokerKind::Selzer, JokerHook::AfterHand) if joker.state > 0 => {
                joker.state -= 1;
                if joker.state == 0 {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::Invisible, JokerHook::EndRound) => joker.state += 1,
            (JokerKind::Ceremonial, JokerHook::BlindSelected) => {
                if index + 1 < joker_count && !eternal_flags[index + 1] {
                    let value = sell_values[index + 1];
                    joker.state += i64::from(value * 2);
                    events.push(JokerEvent::DestroyJoker(index + 1));
                }
            }
            (JokerKind::Madness, JokerHook::BlindSelected) if !context.boss_blind => {
                joker.x_mult += 0.5;
                let destructible: Vec<usize> = (0..joker_count)
                    .filter(|&i| i != index && !eternal_flags[i])
                    .collect();
                if !destructible.is_empty() {
                    let target =
                        destructible[rng.below("madness", destructible.len() as u64) as usize];
                    events.push(JokerEvent::DestroyJoker(target));
                }
            }
            (JokerKind::Gift, JokerHook::EndRound) => events.push(JokerEvent::IncreaseSellValues),
            _ => {}
        }
    }
    events
}

/// 回合结算阶段（evaluate_round）由 Joker 提供的金币奖励，不计入本回合利息基数。
pub fn joker_round_dollar_bonus(jokers: &[Joker], context: &JokerContext) -> i32 {
    let mut dollars = 0;
    for joker in jokers {
        if joker.debuffed {
            continue;
        }
        match joker.kind {
            JokerKind::Golden => dollars += 4,
            JokerKind::Rocket => dollars += 1 + joker.state as i32 * 2,
            JokerKind::DelayedGrat if context.round_discards_used == 0 => {
                dollars += 2 * context.discards_left as i32;
            }
            JokerKind::Cloud9 => dollars += context.nine_cards_in_deck as i32,
            JokerKind::Satellite if context.unique_planets_used > 0 => {
                dollars += context.unique_planets_used as i32;
            }
            _ => {}
        }
    }
    dollars
}
