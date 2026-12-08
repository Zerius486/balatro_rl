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
        };
        match kind {
            JokerKind::GrosMichel => joker.state = 15,
            JokerKind::Cavendish => joker.x_mult = 3.0,
            JokerKind::Ramen => joker.x_mult = 2.0,
            JokerKind::Popcorn => joker.state = 20,
            JokerKind::IceCream => joker.state = 100,
            JokerKind::TurtleBean => joker.state = 5,
            JokerKind::Selzer => joker.state = 10,
            _ => {}
        }
        joker
    }

    pub fn sell_value(&self) -> i32 {
        (self.kind.cost() / 2).max(1) + self.sell_bonus
    }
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
        (self.kind.cost() / 2).max(1) + self.sell_bonus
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
    pub retrigger_counts: [usize; 5],
    pub first_hand: bool,
    pub last_hand: bool,
    pub most_played_hand: PokerHand,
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
            retrigger_counts: [1; 5],
            first_hand: false,
            last_hand: false,
            most_played_hand: PokerHand::HighCard,
        }
    }
}

fn is_face(rank: Rank, pareidolia: bool) -> bool {
    pareidolia || matches!(rank, Rank::Jack | Rank::Queen | Rank::King)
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

fn hand_contains(hand: PokerHand, target: PokerHand) -> bool {
    match target {
        PokerHand::Pair => matches!(
            hand,
            PokerHand::Pair
                | PokerHand::TwoPair
                | PokerHand::ThreeOfAKind
                | PokerHand::FullHouse
                | PokerHand::FourOfAKind
        ),
        PokerHand::ThreeOfAKind => matches!(
            hand,
            PokerHand::ThreeOfAKind | PokerHand::FullHouse | PokerHand::FourOfAKind
        ),
        PokerHand::TwoPair => matches!(hand, PokerHand::TwoPair | PokerHand::FullHouse),
        PokerHand::Straight => matches!(
            hand,
            PokerHand::Straight | PokerHand::StraightFlush | PokerHand::RoyalFlush
        ),
        PokerHand::Flush => matches!(
            hand,
            PokerHand::Flush | PokerHand::StraightFlush | PokerHand::RoyalFlush
        ),
        _ => hand == target,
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

fn blueprint_compat(kind: JokerKind) -> bool {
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

fn resolve_copy_target(jokers: &[Joker], start: usize) -> Option<usize> {
    let mut current = start;
    let mut visited = Vec::new();
    loop {
        if visited.contains(&current) {
            return None;
        }
        visited.push(current);
        match jokers.get(current)?.kind {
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
            _ => return Some(current),
        }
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
    let mut effective_jokers = Vec::with_capacity(jokers.len());
    for (index, joker) in jokers.iter().enumerate() {
        if matches!(joker.kind, JokerKind::Blueprint | JokerKind::Brainstorm) {
            if let Some(target) = resolve_copy_target(jokers, index)
                && blueprint_compat(jokers[target].kind)
            {
                let mut copy = jokers[target].clone();
                copy.edition = joker.edition;
                effective_jokers.push(copy);
            } else {
                effective_jokers.push(joker.clone());
            }
        } else {
            effective_jokers.push(joker.clone());
        }
    }
    for (joker_index, joker) in effective_jokers.iter().enumerate() {
        if joker.debuffed {
            continue;
        }
        match joker.kind {
            JokerKind::Joker => score.total_mult += 4.0,
            JokerKind::GreedyJoker => {
                score.total_mult += 3.0
                    * scoring_count(score, cards, context, |card| card.suit == Suit::Diamonds)
                        as f64;
            }
            JokerKind::LustyJoker => {
                score.total_mult += 3.0
                    * scoring_count(score, cards, context, |card| card.suit == Suit::Hearts) as f64;
            }
            JokerKind::WrathfulJoker => {
                score.total_mult += 3.0
                    * scoring_count(score, cards, context, |card| card.suit == Suit::Spades) as f64;
            }
            JokerKind::GluttonousJoker => {
                score.total_mult += 3.0
                    * scoring_count(score, cards, context, |card| card.suit == Suit::Clubs) as f64;
            }
            JokerKind::Jolly if hand_contains(score.hand, PokerHand::Pair) => {
                score.total_mult += 8.0
            }
            JokerKind::Zany if hand_contains(score.hand, PokerHand::ThreeOfAKind) => {
                score.total_mult += 12.0
            }
            JokerKind::Mad if hand_contains(score.hand, PokerHand::TwoPair) => {
                score.total_mult += 10.0
            }
            JokerKind::Crazy if hand_contains(score.hand, PokerHand::Straight) => {
                score.total_mult += 12.0
            }
            JokerKind::Droll if hand_contains(score.hand, PokerHand::Flush) => {
                score.total_mult += 10.0
            }
            JokerKind::Sly if hand_contains(score.hand, PokerHand::Pair) => score.total_chips += 50,
            JokerKind::Wily if hand_contains(score.hand, PokerHand::ThreeOfAKind) => {
                score.total_chips += 100
            }
            JokerKind::Clever if hand_contains(score.hand, PokerHand::TwoPair) => {
                score.total_chips += 80
            }
            JokerKind::Devious if hand_contains(score.hand, PokerHand::Straight) => {
                score.total_chips += 100
            }
            JokerKind::Crafty if hand_contains(score.hand, PokerHand::Flush) => {
                score.total_chips += 80
            }
            JokerKind::Half if cards.len() <= 3 => score.total_mult += 20.0,
            JokerKind::Banner => score.total_chips += 30 * i64::from(context.discards_left),
            JokerKind::MysticSummit if context.discards_left == 0 => score.total_mult += 15.0,
            JokerKind::Misprint => score.total_mult += rng.below("misprint", 24) as f64,
            JokerKind::BlueJoker => score.total_chips += 2 * context.deck_len as i64,
            JokerKind::Abstract => score.total_mult += 3.0 * context.joker_count as f64,
            JokerKind::Bull => score.total_chips += 2 * i64::from(context.money.max(0) as u32),
            JokerKind::Bootstraps => {
                score.total_mult += 2.0 * (i64::from(context.money.max(0) as u32) / 5) as f64
            }
            JokerKind::RaisedFist if context.lowest_rank > 0 => {
                score.total_mult += 2.0 * i64::from(context.lowest_rank) as f64
            }
            JokerKind::ShootTheMoon => score.total_mult += 13.0 * context.queens_in_hand as f64,
            JokerKind::Stuntman => score.total_chips += 250,
            JokerKind::WalkieTalkie => {
                let count = scoring_count(score, cards, context, |card| {
                    matches!(card.rank, Rank::Four | Rank::Ten)
                });
                score.total_chips += 10 * count as i64;
                score.total_mult += 4.0 * count as f64;
            }
            JokerKind::Scholar => {
                let count = scoring_count(score, cards, context, |card| card.rank == Rank::Ace);
                score.total_chips += 20 * count as i64;
                score.total_mult += 4.0 * count as f64;
            }
            JokerKind::Smiley => {
                score.total_mult += 5.0
                    * scoring_count(score, cards, context, |card| {
                        is_face(card.rank, context.pareidolia)
                    }) as f64;
            }
            JokerKind::ScaryFace => {
                score.total_chips += 30
                    * scoring_count(score, cards, context, |card| {
                        is_face(card.rank, context.pareidolia)
                    }) as i64;
            }
            JokerKind::Fibonacci => {
                let count = scoring_count(score, cards, context, |card| {
                    matches!(
                        card.rank,
                        Rank::Ace | Rank::Two | Rank::Three | Rank::Five | Rank::Eight
                    )
                });
                score.total_mult += 8.0 * count as f64;
            }
            JokerKind::EvenSteven => {
                let count = scoring_count(score, cards, context, |card| {
                    matches!(
                        card.rank,
                        Rank::Two | Rank::Four | Rank::Six | Rank::Eight | Rank::Ten
                    )
                });
                score.total_mult += 4.0 * count as f64;
            }
            JokerKind::OddTodd => {
                let count = scoring_count(score, cards, context, |card| {
                    matches!(
                        card.rank,
                        Rank::Ace | Rank::Three | Rank::Five | Rank::Seven | Rank::Nine
                    )
                });
                score.total_chips += 31 * count as i64;
            }
            JokerKind::Arrowhead => {
                score.total_chips += 50
                    * scoring_count(score, cards, context, |card| card.suit == Suit::Spades) as i64;
            }
            JokerKind::OnyxAgate => {
                score.total_mult += 7.0
                    * scoring_count(score, cards, context, |card| card.suit == Suit::Clubs) as f64;
            }
            JokerKind::RoughGem => {}
            JokerKind::Bloodstone => {
                let count = scoring_count(score, cards, context, |card| card.suit == Suit::Hearts);
                for _ in 0..count {
                    if chance(rng, context, "bloodstone", 1, 2) {
                        score.total_mult *= 1.5;
                    }
                }
            }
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
            JokerKind::Tribe if hand_contains(score.hand, PokerHand::Flush) => {
                score.total_mult *= 2.0
            }
            JokerKind::Triboulet => {
                let count = scoring_count(score, cards, context, |card| {
                    matches!(card.rank, Rank::King | Rank::Queen)
                });
                score.total_mult *= 2.0_f64.powi(count as i32);
            }
            JokerKind::Photograph => {
                if let Some(index) = score
                    .scoring_indices
                    .iter()
                    .find(|index| is_face(cards[**index].rank, context.pareidolia))
                {
                    let _ = index;
                    score.total_mult *= 2.0;
                }
            }
            JokerKind::Blackboard if context.all_cards_black => score.total_mult *= 3.0,
            JokerKind::FlowerPot => {
                let mut suits = [false; 4];
                let mut wilds = 0;
                for index in &score.scoring_indices {
                    if cards[*index].enhancement == Enhancement::Wild {
                        wilds += 1;
                    } else {
                        suits[cards[*index].suit.index() as usize] = true;
                    }
                }
                if wilds >= suits.iter().filter(|present| !**present).count() {
                    score.total_mult *= 3.0;
                }
            }
            JokerKind::DriversLicense if context.enhanced_cards_in_deck >= 16 => {
                score.total_mult *= 3.0
            }
            JokerKind::Baseball => {
                let uncommon = jokers
                    .iter()
                    .enumerate()
                    .filter(|(index, other)| {
                        *index != joker_index && other.kind.rarity() == Rarity::Uncommon
                    })
                    .count();
                score.total_mult *= 1.5_f64.powi(uncommon as i32);
            }
            JokerKind::Baron => {
                score.total_mult *= 1.5_f64.powi(context.kings_in_hand as i32);
            }
            JokerKind::SeeingDouble => {
                let has_club = score
                    .scoring_indices
                    .iter()
                    .any(|index| cards[*index].suit == Suit::Clubs);
                let has_other = score
                    .scoring_indices
                    .iter()
                    .any(|index| cards[*index].suit != Suit::Clubs);
                if has_club && has_other {
                    score.total_mult *= 2.0;
                }
            }
            JokerKind::Ancient => {
                let suit =
                    Suit::from_index((joker.state.saturating_sub(1)) as u8).unwrap_or(Suit::Spades);
                let count = scoring_count(score, cards, context, |card| card.suit == suit);
                score.total_mult *= 1.5_f64.powi(count as i32);
            }
            JokerKind::SteelJoker => {
                score.total_mult *= 1.0 + context.steel_cards_in_deck as f64 * 0.2;
            }
            JokerKind::Glass => score.total_mult *= joker.x_mult,
            JokerKind::Hologram => score.total_mult *= joker.x_mult,
            JokerKind::Constellation => score.total_mult *= joker.x_mult,
            JokerKind::Vampire => score.total_mult *= joker.x_mult,
            JokerKind::LuckyCat => score.total_mult *= joker.x_mult,
            JokerKind::Stone => {
                score.total_chips += 25 * context.stone_cards_in_deck as i64;
            }
            JokerKind::Ticket => {}
            JokerKind::Stencil => {
                let empty = context.joker_slots.saturating_sub(context.joker_count);
                let stencils = jokers
                    .iter()
                    .filter(|other| other.kind == JokerKind::Stencil)
                    .count();
                score.total_mult *= (empty + stencils) as f64;
            }
            JokerKind::Campfire => score.total_mult *= joker.x_mult,
            JokerKind::Ramen => score.total_mult *= joker.x_mult,
            JokerKind::Popcorn => score.total_mult += joker.state as f64,
            JokerKind::IceCream => score.total_chips += joker.state,
            JokerKind::GreenJoker => score.total_mult += joker.state as f64,
            JokerKind::RideTheBus => score.total_mult += joker.state as f64,
            JokerKind::Trousers => score.total_mult += joker.state as f64,
            JokerKind::Square => score.total_chips += joker.state,
            JokerKind::Supernova => score.total_mult += context.current_hand_played_total as f64,
            JokerKind::RedCard => score.total_mult += joker.state as f64,
            JokerKind::Flash => score.total_mult += joker.state as f64,
            JokerKind::FortuneTeller => score.total_mult += joker.state as f64,
            JokerKind::Throwback => score.total_mult *= joker.x_mult,
            JokerKind::Cavendish => score.total_mult *= joker.x_mult,
            JokerKind::GrosMichel => score.total_mult += joker.state as f64,
            JokerKind::CardSharp if context.hand_repeated => score.total_mult *= 3.0,
            JokerKind::HitTheRoad => score.total_mult *= joker.x_mult,
            JokerKind::Acrobat if context.last_hand => score.total_mult *= 3.0,
            JokerKind::Dusk
            | JokerKind::SockAndBuskin
            | JokerKind::Hack
            | JokerKind::HangingChad => {}
            JokerKind::Pareidolia => {
                let faces = scoring_count(score, cards, context, |card| {
                    is_face(card.rank, context.pareidolia)
                });
                let _ = faces;
            }
            JokerKind::Smeared
            | JokerKind::Shortcut
            | JokerKind::FourFingers
            | JokerKind::Splash => {}
            JokerKind::Blueprint | JokerKind::Brainstorm => {}
            JokerKind::Chicot => {}
            JokerKind::LoyaltyCard => {
                if (context.hands_played + 1).is_multiple_of(6) {
                    score.total_mult *= 4.0;
                }
            }
            JokerKind::Runner if score.hand == PokerHand::Straight => {
                score.total_chips += joker.state;
            }
            JokerKind::Hiker => {}
            JokerKind::TodoList => {}
            JokerKind::Obelisk => {
                if score.hand != context.most_played_hand {
                    score.total_mult *= 1.0 + joker.state as f64 * 0.2;
                }
            }
            JokerKind::Erosion => {
                let missing = 52_usize.saturating_sub(context.full_deck_len);
                score.total_mult += 4.0 * missing as f64;
            }
            JokerKind::Swashbuckler => {
                let value = jokers
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != joker_index)
                    .map(|(_, other)| other.sell_value())
                    .sum::<i32>();
                score.total_mult += value as f64;
            }
            JokerKind::Wee => {
                score.total_chips += if joker.state == 0 { 8 } else { joker.state };
            }
            JokerKind::Selzer => {}
            JokerKind::Castle => score.total_chips += joker.state,
            JokerKind::Ceremonial => score.total_mult += joker.state as f64,
            JokerKind::Madness => score.total_mult *= joker.x_mult,
            JokerKind::Caino => score.total_mult *= joker.x_mult,
            JokerKind::Yorick => score.total_mult *= joker.x_mult,
            JokerKind::Idol => {
                if joker.state > 0 {
                    let encoded = joker.state - 1;
                    let rank = Rank::from_value((encoded / 4) as u8 + 2);
                    let suit = Suit::from_index((encoded % 4) as u8);
                    if let (Some(rank), Some(suit)) = (rank, suit)
                        && scoring_count(score, cards, context, |card| {
                            card.rank == rank && card.suit == suit
                        }) > 0
                    {
                        score.total_mult *= 2.0;
                    }
                }
            }
            JokerKind::Business
            | JokerKind::Burglar
            | JokerKind::Burnt
            | JokerKind::Certificate
            | JokerKind::CreditCard
            | JokerKind::Drunkard
            | JokerKind::Faceless
            | JokerKind::Juggler
            | JokerKind::Luchador
            | JokerKind::Mail
            | JokerKind::MerryAndy
            | JokerKind::MidasMask
            | JokerKind::Mime
            | JokerKind::MrBones
            | JokerKind::Oops
            | JokerKind::ReservedParking
            | JokerKind::RingMaster
            | JokerKind::Space
            | JokerKind::ToTheMoon
            | JokerKind::Trading
            | JokerKind::Troubadour => {}
            _ => {}
        }
        if let Edition::Foil = joker.edition {
            score.total_chips += 50;
        }
        if let Edition::Holographic = joker.edition {
            score.total_mult += 10.0;
        }
        if let Edition::Polychrome = joker.edition {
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
    AddHandSize(i32),
    AddHands(i32),
    AddDiscards(i32),
    ClearDiscards,
    AddJokerSlots(i32),
    AddConsumableSlots(i32),
    AddTag(TagKind),
    AddCard(Card),
    CopyRandomConsumableNegative,
    IncreaseSellValues,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JokerHook {
    AfterHand,
    EndRound,
    Discard {
        count: usize,
    },
    Skip,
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
pub fn trigger_jokers(
    jokers: &mut [Joker],
    hook: JokerHook,
    context: &JokerContext,
    rng: &mut RunRng,
) -> Vec<JokerEvent> {
    let mut events = Vec::new();
    let joker_count = jokers.len();
    let sell_values: Vec<i32> = jokers.iter().map(|joker| joker.sell_value()).collect();
    for (index, joker) in jokers.iter_mut().enumerate() {
        if joker.debuffed {
            continue;
        }
        match (joker.kind, hook) {
            (JokerKind::GreenJoker, JokerHook::AfterHand) => joker.state += 1,
            (JokerKind::GreenJoker, JokerHook::Discard { .. }) => joker.state -= 1,

            (JokerKind::Trousers, JokerHook::AfterHand)
                if context
                    .last_hand_type
                    .is_some_and(|hand| hand_contains(hand, PokerHand::TwoPair)) =>
            {
                joker.state += 2
            }
            (JokerKind::Square, JokerHook::AfterHand) if context.last_hand_card_count == 4 => {
                joker.state += 4
            }
            (JokerKind::RedCard, JokerHook::Skip) => joker.state += 3,
            (JokerKind::Flash, JokerHook::Reroll) => joker.state += 2,
            (JokerKind::FortuneTeller, JokerHook::ConsumableUsed { tarot, .. }) if tarot => {
                joker.state += 1
            }
            (JokerKind::Constellation, JokerHook::ConsumableUsed { planet, .. }) if planet => {
                joker.x_mult += 0.1;
            }
            (JokerKind::Hologram, JokerHook::CardAdded) => joker.x_mult += 0.25,
            (JokerKind::Glass, JokerHook::GlassBroken) => joker.x_mult += 0.75,
            (JokerKind::Throwback, JokerHook::Skip) => joker.x_mult += 0.25,
            (JokerKind::Ramen, JokerHook::Discard { count }) => {
                joker.x_mult += 0.01 * count as f64;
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
            (JokerKind::Campfire, JokerHook::CardSold | JokerHook::GlassBroken) => {
                joker.x_mult += 0.25;
            }
            (JokerKind::Campfire, JokerHook::BossDefeated) => joker.x_mult = 1.0,
            (JokerKind::Egg, JokerHook::EndRound) => joker.sell_bonus += 3,
            (JokerKind::Golden, JokerHook::EndRound) => events.push(JokerEvent::Money(4)),
            (JokerKind::Rocket, JokerHook::EndRound) => {
                events.push(JokerEvent::Money(1 + joker.state as i32 * 2));
                if context.boss_blind {
                    joker.state += 2;
                }
            }
            (JokerKind::DelayedGrat, JokerHook::EndRound) => {
                if context.discards_used == 0 {
                    events.push(JokerEvent::Money(2 * context.discards_left as i32));
                }
            }
            (JokerKind::Cloud9, JokerHook::EndRound) => {
                events.push(JokerEvent::Money(context.nine_cards_in_deck as i32));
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
                }
            }
            (JokerKind::Ancient, JokerHook::EndRound) => {
                joker.state = rng.below("anc", 4) as i64 + 1;
            }
            (JokerKind::Selzer, JokerHook::AfterHand) if joker.state > 0 => {
                joker.state -= 1;
                if joker.state == 0 {
                    events.push(JokerEvent::DestroyJoker(index));
                }
            }
            (JokerKind::Invisible, JokerHook::EndRound) => joker.state += 1,
            (JokerKind::Burglar, JokerHook::BlindSelected) => {
                events.push(JokerEvent::AddHands(3));
                events.push(JokerEvent::ClearDiscards);
            }
            (JokerKind::Ceremonial, JokerHook::BlindSelected) => {
                if index + 1 < joker_count {
                    let value = sell_values[index + 1];
                    joker.state += i64::from(value * 2);
                    events.push(JokerEvent::DestroyJoker(index + 1));
                }
            }
            (JokerKind::Madness, JokerHook::BlindSelected) => {
                joker.x_mult += 0.5;
                if joker_count > 1 {
                    let mut target = rng.below("madness", joker_count as u64) as usize;
                    if target == index {
                        target = (target + 1) % joker_count;
                    }
                    events.push(JokerEvent::DestroyJoker(target));
                }
            }
            (JokerKind::Certificate, JokerHook::BlindSelected) => {
                let seals = [Seal::Gold, Seal::Red, Seal::Blue, Seal::Purple];
                let mut card = Card::new(
                    Rank::ALL[rng.below("cert_fr", 13) as usize],
                    Suit::ALL[rng.below("cert_fr", 4) as usize],
                );
                card.seal = seals[rng.below("certsltype", 4) as usize];
                events.push(JokerEvent::AddCard(card));
            }
            (JokerKind::Marble, JokerHook::BlindSelected) => {
                let mut card = Card::new(
                    Rank::ALL[rng.below("marb_fr", 13) as usize],
                    Suit::ALL[rng.below("marb_fr", 4) as usize],
                );
                card.enhancement = Enhancement::Stone;
                events.push(JokerEvent::AddCard(card));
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
            (JokerKind::Vagabond, JokerHook::EndRound) => {
                if context.money <= 4 {
                    events.push(JokerEvent::AddTarot("vag"));
                }
            }
            (JokerKind::Cartomancer, JokerHook::BlindSelected) => {
                events.push(JokerEvent::AddTarot("car"))
            }
            (JokerKind::Superposition, JokerHook::AfterHand)
                if context.last_hand_type == Some(PokerHand::Straight)
                    && context.last_hand_had_ace =>
            {
                events.push(JokerEvent::AddTarot("sup"))
            }
            (JokerKind::Seance, JokerHook::AfterHand)
                if matches!(
                    context.last_hand_type,
                    Some(PokerHand::StraightFlush | PokerHand::RoyalFlush)
                ) =>
            {
                events.push(JokerEvent::AddSpectral("sea"))
            }
            (JokerKind::Hallucination, JokerHook::PackOpened) => {
                if chance(rng, context, "halu", 1, 2) {
                    events.push(JokerEvent::AddTarot("hal"));
                }
            }
            (JokerKind::Dna, JokerHook::AfterHand)
                if context.hands_played_this_round == 1 && context.last_hand_card_count == 1 =>
            {
                if let Some(card) = context.first_played_card {
                    events.push(JokerEvent::AddCard(card));
                }
            }
            (JokerKind::Gift, JokerHook::EndRound) => events.push(JokerEvent::IncreaseSellValues),
            (JokerKind::DietCola, JokerHook::JokerSold) => {
                events.push(JokerEvent::AddTag(TagKind::Double))
            }
            (JokerKind::Perkeo, JokerHook::ShopEnd) => {
                events.push(JokerEvent::CopyRandomConsumableNegative)
            }
            (JokerKind::Satellite, JokerHook::EndRound) if context.unique_planets_used > 0 => {
                events.push(JokerEvent::Money(context.unique_planets_used as i32));
            }
            _ => {}
        }
    }
    events
}
