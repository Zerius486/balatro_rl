//! Non-cheating observation sanitization and deterministic sandbox construction.

use balatro_core::cards::Card;
use balatro_core::content::{BossId, Joker, JokerKind};
use balatro_core::rng::RunRng;
use balatro_core::run::RunState;

const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01B3;

#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn gen_range(&mut self, n: usize) -> usize {
        debug_assert!(n > 0);
        (self.next_u64() as usize) % n
    }

    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = self.gen_range(i + 1);
            slice.swap(i, j);
        }
    }
}

#[inline]
fn hash_u64(acc: &mut u64, v: u64) {
    *acc ^= v;
    *acc = acc.wrapping_mul(FNV_PRIME);
}

#[inline]
fn hash_card_unseen(acc: &mut u64, card: Card) {
    hash_u64(acc, u64::from(card.rank.value()));
    hash_u64(acc, u64::from(card.suit.index()));
    hash_u64(acc, card.enhancement as u64);
    hash_u64(acc, card.edition as u64);
    hash_u64(acc, card.seal as u64);
    hash_u64(acc, card.bonus_chips as i64 as u64);
    hash_u64(acc, u64::from(card.played_this_ante));
}

#[inline]
fn hash_card_public(acc: &mut u64, card: Card) {
    hash_card_unseen(acc, card);
    hash_u64(acc, u64::from(card.debuffed));
}

/// Returns the slot index in `run.hand` forced by Cerulean Bell, if any.
pub fn forced_card_slot(run: &RunState) -> Option<usize> {
    if !run.boss_active() || run.boss != BossId::FinalBell {
        return None;
    }
    if let Some(serial) = run.forced_card_serial {
        run.hand.iter().position(|c| c.serial_id == serial)
    } else if let Some(fid) = run.forced_card_id {
        run.hand.iter().position(|c| c.id() == fid)
    } else {
        None
    }
}

/// Derives a solver seed strictly from publicly observable run state.
///
/// Never reads `run.seed`, `run.rng`, draw-pile order, face-down hand card identities,
/// or face-down Joker identities/order (`Amber Acorn`).
pub fn derive_state_seed(run: &RunState, base_seed: u64) -> u64 {
    let mut h = FNV_OFFSET ^ base_seed;
    hash_u64(&mut h, u64::from(run.ante));
    hash_u64(&mut h, run.blind as u64);
    hash_u64(&mut h, run.boss as u64);
    hash_u64(&mut h, u64::from(run.boss_disabled()));
    hash_u64(&mut h, u64::from(run.hands_left));
    hash_u64(&mut h, u64::from(run.discards_left));
    hash_u64(&mut h, run.round_score.to_bits());
    hash_u64(&mut h, run.target_score.to_bits());
    hash_u64(&mut h, run.money as i64 as u64);
    hash_u64(&mut h, run.hand.len() as u64);
    hash_u64(&mut h, run.deck.cards.len() as u64);
    hash_u64(&mut h, run.jokers.len() as u64);
    hash_u64(&mut h, run.consumables.len() as u64);
    hash_u64(&mut h, u64::from(run.round_discards_used));
    hash_u64(&mut h, run.seen_hands.len() as u64);
    if let Some(cur) = run.current_hand_type {
        hash_u64(&mut h, u64::from(cur.index()) + 1);
    }
    if let Some(slot) = forced_card_slot(run) {
        hash_u64(&mut h, (slot as u64).wrapping_add(0xA5A5));
    }

    let mut unseen_xor = 0_u64;
    let mut unseen_sum = 0_u64;
    let mut mix_unseen = |card: Card| {
        let mut ch = 0x517C_C1B7_2722_0A95_u64;
        hash_card_unseen(&mut ch, card);
        unseen_xor ^= ch;
        unseen_sum = unseen_sum.wrapping_add(ch);
    };

    for &card in &run.hand {
        if run.is_card_hidden(card) {
            hash_u64(&mut h, 0xDEAD_BEEF);
            mix_unseen(card);
        } else {
            hash_card_public(&mut h, card);
        }
    }

    for &card in &run.deck.cards {
        mix_unseen(card);
    }
    hash_u64(&mut h, unseen_xor);
    hash_u64(&mut h, unseen_sum);

    if !run.jokers_flipped {
        for j in &run.jokers {
            hash_u64(&mut h, j.kind as u64);
            hash_u64(&mut h, j.edition as u64);
            hash_u64(&mut h, u64::from(j.debuffed));
            hash_u64(&mut h, j.state as u64);
            hash_u64(&mut h, j.aux_state as u64);
            hash_u64(&mut h, j.x_mult.to_bits());
            hash_u64(&mut h, u64::from(j.pinned));
        }
    } else {
        let mut jk_xor = 0_u64;
        let mut jk_sum = 0_u64;
        for j in &run.jokers {
            let mut jh = 0x9E37_79B9_7F4A_7C15_u64;
            hash_u64(&mut jh, j.kind as u64);
            hash_u64(&mut jh, j.edition as u64);
            hash_u64(&mut jh, u64::from(j.debuffed));
            hash_u64(&mut jh, j.state as u64);
            hash_u64(&mut jh, j.aux_state as u64);
            hash_u64(&mut jh, j.x_mult.to_bits());
            hash_u64(&mut jh, u64::from(j.pinned));
            jk_xor ^= jh;
            jk_sum = jk_sum.wrapping_add(jh);
        }
        hash_u64(&mut h, 0xFACE_0FF1);
        hash_u64(&mut h, jk_xor);
        hash_u64(&mut h, jk_sum);
    }

    h
}

/// Pre-stripped, canonically sorted template for fast, strictly non-cheating sandbox creation.
#[derive(Debug, Clone)]
pub struct SandboxTemplate {
    base_stripped: RunState,
    hidden_slots: Vec<usize>,
    forced_slot: Option<usize>,
    unseen_pool: Vec<Card>,
    sorted_jokers: Option<Vec<Joker>>,
}

impl SandboxTemplate {
    /// Constructs a sanitized template without leaking deck order, hidden hand cards,
    /// flipped Joker order, or RNG state. When `preserve_macro` is true, publicly
    /// visible macro state (`shop`, `pack`, `queued_packs`, `used_jokers`, `bosses_used`)
    /// is retained so shop/blind/pack actions can be simulated faithfully.
    fn build(run: &RunState, preserve_macro: bool) -> Self {
        let forced_slot = forced_card_slot(run);
        let mut base = run.clone();

        if !preserve_macro {
            base.used_jokers.clear();
            base.bosses_used.clear();
            base.shop = None;
            base.pack = None;
            base.queued_packs.clear();
        } else {
            base.seed = 0;
        }
        let last_played = base.played_hands.last().cloned();
        base.played_hands.clear();
        if let Some(last) = last_played {
            base.played_hands.push(last);
        }
        base.rng = RunRng::new_native(0);

        let hidden_slots: Vec<usize> = run
            .hand
            .iter()
            .enumerate()
            .filter(|&(_, c)| run.is_card_hidden(*c))
            .map(|(i, _)| i)
            .collect();

        let mut unseen_pool = Vec::with_capacity(base.deck.cards.len() + hidden_slots.len());
        for mut card in base.deck.cards.drain(..) {
            card.debuffed = false;
            unseen_pool.push(card);
        }
        for &slot in &hidden_slots {
            let mut card = base.hand[slot];
            card.debuffed = false;
            unseen_pool.push(card);
        }
        unseen_pool.sort_by_key(|c| {
            (
                c.rank.value(),
                c.suit.index(),
                c.enhancement as u8,
                c.edition as u8,
                c.seal as u8,
                c.bonus_chips,
                c.played_this_ante,
            )
        });

        let sorted_jokers = if base.jokers_flipped && base.jokers.len() > 1 {
            let mut jokers = std::mem::take(&mut base.jokers);
            jokers.sort_by_key(|j| {
                (
                    j.kind as u16,
                    j.edition as u8,
                    j.state,
                    j.aux_state,
                    j.x_mult.to_bits(),
                    j.sell_bonus,
                    j.debuffed,
                    j.perishable_left,
                    j.pinned,
                )
            });
            Some(jokers)
        } else {
            None
        };

        Self {
            base_stripped: base,
            hidden_slots,
            forced_slot,
            unseen_pool,
            sorted_jokers,
        }
    }

    /// Constructs a sanitized combat template once per decision without leaking deck order,
    /// hidden hand cards, flipped Joker order, or RNG state.
    pub fn new(run: &RunState) -> Self {
        Self::build(run, false)
    }

    /// Constructs a sanitized macro search template preserving publicly visible Shop/Pack
    /// offerings while still stripping RNG/seed and deck order.
    pub fn new_macro(run: &RunState) -> Self {
        Self::build(run, true)
    }

    /// Instantiates a fresh shuffled sandbox deterministically from `solver_seed`.
    pub fn instantiate(&self, solver_seed: u64) -> RunState {
        let mut sim = self.base_stripped.clone();
        sim.seed = solver_seed;
        sim.rng = RunRng::new_native(solver_seed ^ 0xA076_1D64_78BD_642F);

        let mut prng = SplitMix64::new(solver_seed);
        let mut pool = self.unseen_pool.clone();
        prng.shuffle(&mut pool);

        for &slot in &self.hidden_slots {
            // Keep slot-bound hidden/forced references valid. Exchange serials
            // with the displaced card, including when it is another hidden draw.
            let mut drawn = pool.pop().expect("pool includes every hidden slot");
            let serial = sim.hand[slot].serial_id;
            if drawn.serial_id != serial {
                let displaced = pool
                    .iter_mut()
                    .find(|card| card.serial_id == serial)
                    .expect("hidden serial must remain in the unseen pool");
                std::mem::swap(&mut displaced.serial_id, &mut drawn.serial_id);
            }
            sim.hand[slot] = drawn;
        }
        sim.deck.cards = pool;

        if let Some(slot) = self.forced_slot
            && sim.forced_card_serial.is_none()
            && sim.forced_card_id.is_some()
            && let Some(card) = sim.hand.get(slot)
        {
            sim.forced_card_id = Some(card.id());
        }

        if let Some(ref sorted) = self.sorted_jokers {
            let mut jokers = sorted.clone();
            prng.shuffle(&mut jokers);
            sim.jokers = jokers;
        }

        sim
    }
}

/// Builds a lightweight, strictly non-cheating `RunState` sandbox for simulation.
pub fn make_sanitized_sandbox(run: &RunState, solver_seed: u64) -> RunState {
    SandboxTemplate::new(run).instantiate(solver_seed)
}

/// Returns true if scoring `indices` invokes stochastic effects that benefit from averaging.
pub fn has_stochastic_scoring(run: &RunState, indices: &[usize]) -> bool {
    if run.jokers_flipped || run.hand.iter().any(|&c| run.is_card_hidden(c)) {
        return true;
    }
    if run.boss_active() && matches!(run.boss, BossId::Hook | BossId::FinalHeart) {
        return true;
    }
    if indices.iter().any(|&idx| {
        run.hand.get(idx).is_some_and(|c| {
            !c.debuffed && c.enhancement == balatro_core::content::Enhancement::Lucky
        })
    }) {
        return true;
    }
    run.jokers.iter().any(|j| {
        !j.debuffed
            && matches!(
                j.kind,
                JokerKind::Bloodstone
                    | JokerKind::Misprint
                    | JokerKind::Space
                    | JokerKind::Number8Ball
                    | JokerKind::ReservedParking
                    | JokerKind::Business
                    | JokerKind::Oops
                    | JokerKind::Glass
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use balatro_core::content::DeckKind;
    use balatro_core::run::{Phase, RunAction};
    use balatro_core::stake::Stake;

    #[test]
    fn hidden_draws_preserve_serials_and_slot_references() {
        let mut run = RunState::new_with_deck(111, Stake::Gold, DeckKind::Red);
        run.apply(&RunAction::SelectBlind).unwrap();
        let serials = |r: &RunState| {
            let mut ids: Vec<_> = r
                .hand
                .iter()
                .chain(&r.deck.cards)
                .map(|c| c.serial_id)
                .collect();
            ids.sort_unstable();
            ids
        };
        let expected = serials(&run);
        assert!(expected.windows(2).all(|w| w[0] != w[1]));
        run.blind = balatro_core::run::BlindKind::Boss;
        run.boss = BossId::FinalBell;
        run.forced_card_serial = Some(run.hand[0].serial_id);
        for n in [1, 3, run.hand.len()] {
            run.hidden_card_serials = run.hand[..n].iter().map(|c| c.serial_id).collect();
            for template in [SandboxTemplate::new(&run), SandboxTemplate::new_macro(&run)] {
                for seed in 0..100 {
                    let sim = template.instantiate(seed);
                    assert_eq!(serials(&sim), expected);
                    assert_eq!(forced_card_slot(&sim), Some(0));
                    assert_eq!(sim.hand[n..], run.hand[n..]);
                    assert!(sim.hand[..n].iter().all(|&c| sim.is_card_hidden(c)));
                    assert!(!sim.deck.cards.iter().any(|&c| sim.is_card_hidden(c)));
                }
            }
        }
    }

    #[test]
    fn macro_sandbox_template_preserves_shop_and_hides_deck_and_seed() {
        let mut run_a = RunState::new_with_deck(111, Stake::Gold, DeckKind::Red);
        run_a.apply(&RunAction::SelectBlind).unwrap();
        run_a.round_score = run_a.target_score;
        run_a.apply(&RunAction::Play(vec![0])).unwrap();
        assert_eq!(run_a.phase, Phase::RoundEnd);
        run_a.apply(&RunAction::Continue).unwrap();
        assert_eq!(run_a.phase, Phase::Shop);
        assert!(run_a.shop.is_some());

        let mut run_b = run_a.clone();
        run_b.seed = 999_999;
        run_b.rng = RunRng::new_native(777_777);
        run_b.deck.cards.reverse();

        let sim_a = SandboxTemplate::new_macro(&run_a).instantiate(4242);
        let sim_b = SandboxTemplate::new_macro(&run_b).instantiate(4242);
        assert_eq!(sim_a.phase, Phase::Shop);
        assert!(sim_a.shop.is_some());
        assert_eq!(sim_a.seed, 4242);
        assert_eq!(sim_a.deck.cards, sim_b.deck.cards);
        assert_eq!(
            sim_a.shop.as_ref().map(|s| s.items.len()),
            run_a.shop.as_ref().map(|s| s.items.len())
        );
    }
}
