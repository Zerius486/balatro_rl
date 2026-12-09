use balatro_core::catalog::catalog_json;
use balatro_core::content::DeckKind;
use balatro_core::game::{GameError, GameState};
use balatro_core::run::{RunError, RunState};
use balatro_core::stake::Stake;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyType;

fn game_error(error: GameError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

fn run_error(error: RunError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

#[pyfunction]
fn version() -> String {
    balatro_core::ENGINE_VERSION.to_string()
}

#[pyfunction]
fn content_catalog_json() -> String {
    catalog_json().to_string()
}

#[pyclass(name = "Game", module = "balatro_rl._core")]
pub struct PyGame {
    inner: GameState,
}

#[pymethods]
impl PyGame {
    #[new]
    #[pyo3(signature = (seed=0, hand_size=8, stake="white"))]
    pub fn new(seed: u64, hand_size: usize, stake: &str) -> PyResult<Self> {
        let stake = Stake::from_name(stake).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown stake '{stake}'; expected one of: white, red, green, black, blue, purple, orange, gold"
            ))
        })?;
        GameState::new_with_stake(seed, hand_size, stake)
            .map(|inner| Self { inner })
            .map_err(game_error)
    }

    pub fn seed(&self) -> u64 {
        self.inner.seed
    }

    pub fn stake(&self) -> &'static str {
        self.inner.stake.name()
    }

    pub fn stake_rules_json(&self) -> String {
        serde_json::to_string(&self.inner.stake_rules()).expect("stake rules must serialize")
    }

    pub fn hand_size(&self) -> usize {
        self.inner.hand_size
    }

    pub fn hand(&self) -> Vec<(u8, u8)> {
        self.inner
            .hand
            .iter()
            .map(|card| (card.rank.value(), card.suit.index()))
            .collect()
    }

    pub fn hand_ids(&self) -> Vec<u8> {
        self.inner.hand_ids()
    }

    pub fn deck_len(&self) -> usize {
        self.inner.deck.len()
    }

    pub fn play(&mut self, indices: Vec<usize>) -> PyResult<String> {
        let score = self.inner.play(&indices).map_err(game_error)?;
        serde_json::to_string(&score).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    pub fn discard(&mut self, indices: Vec<usize>) -> PyResult<()> {
        self.inner.discard(&indices).map_err(game_error)
    }

    pub fn state_json(&self) -> String {
        self.inner.to_json()
    }

    #[staticmethod]
    pub fn from_json(state: &str) -> PyResult<Self> {
        GameState::from_json(state)
            .map(|inner| Self { inner })
            .map_err(game_error)
    }

    pub fn state_hash(&self) -> u64 {
        self.inner.state_hash()
    }

    pub fn copy(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

#[pyclass(name = "RunGame", module = "balatro_rl._core")]
pub struct PyRunGame {
    inner: RunState,
}

#[pymethods]
impl PyRunGame {
    #[new]
    #[pyo3(signature = (seed=0, stake="white", deck="red"))]
    pub fn new(seed: u64, stake: &str, deck: &str) -> PyResult<Self> {
        let stake = Stake::from_name(stake)
            .ok_or_else(|| PyValueError::new_err(format!("unknown stake '{stake}'")))?;
        let deck_id = if deck.starts_with("b_") {
            deck.to_string()
        } else {
            format!("b_{deck}")
        };
        let deck = DeckKind::from_id(&deck_id)
            .ok_or_else(|| PyValueError::new_err(format!("unknown deck '{deck}'")))?;
        Ok(Self {
            inner: RunState::new_with_deck(seed, stake, deck),
        })
    }

    #[classmethod]
    #[pyo3(signature = (seed, stake="white", deck="red"))]
    pub fn new_balatro(
        _cls: &Bound<'_, PyType>,
        seed: &str,
        stake: &str,
        deck: &str,
    ) -> PyResult<Self> {
        let stake = Stake::from_name(stake)
            .ok_or_else(|| PyValueError::new_err(format!("unknown stake '{stake}'")))?;
        let deck_id = if deck.starts_with("b_") {
            deck.to_string()
        } else {
            format!("b_{deck}")
        };
        let deck = DeckKind::from_id(&deck_id)
            .ok_or_else(|| PyValueError::new_err(format!("unknown deck '{deck}'")))?;
        Ok(Self {
            inner: RunState::new_with_deck_balatro(seed, stake, deck),
        })
    }

    #[classmethod]
    #[pyo3(signature = (seed, stake="white", deck="red"))]
    pub fn new_endless(
        _cls: &Bound<'_, PyType>,
        seed: u64,
        stake: &str,
        deck: &str,
    ) -> PyResult<Self> {
        let stake = Stake::from_name(stake)
            .ok_or_else(|| PyValueError::new_err(format!("unknown stake '{stake}'")))?;
        let deck_id = if deck.starts_with("b_") {
            deck.to_string()
        } else {
            format!("b_{deck}")
        };
        let deck = DeckKind::from_id(&deck_id)
            .ok_or_else(|| PyValueError::new_err(format!("unknown deck '{deck}'")))?;
        Ok(Self {
            inner: RunState::new_endless(seed, stake, deck),
        })
    }

    #[classmethod]
    #[pyo3(signature = (seed, stake="white", deck="red"))]
    pub fn new_endless_balatro(
        _cls: &Bound<'_, PyType>,
        seed: &str,
        stake: &str,
        deck: &str,
    ) -> PyResult<Self> {
        let stake = Stake::from_name(stake)
            .ok_or_else(|| PyValueError::new_err(format!("unknown stake '{stake}'")))?;
        let deck_id = if deck.starts_with("b_") {
            deck.to_string()
        } else {
            format!("b_{deck}")
        };
        let deck = DeckKind::from_id(&deck_id)
            .ok_or_else(|| PyValueError::new_err(format!("unknown deck '{deck}'")))?;
        Ok(Self {
            inner: RunState::new_endless_balatro(seed, stake, deck),
        })
    }

    #[classmethod]
    #[pyo3(signature = (seed, challenge))]
    pub fn new_challenge(_cls: &Bound<'_, PyType>, seed: u64, challenge: &str) -> PyResult<Self> {
        if balatro_core::challenge::ChallengeDefinition::find(challenge).is_none() {
            return Err(PyValueError::new_err(format!(
                "unknown challenge '{challenge}'"
            )));
        }
        Ok(Self {
            inner: RunState::new_challenge(seed, challenge),
        })
    }

    #[classmethod]
    #[pyo3(signature = (seed, challenge))]
    pub fn new_challenge_balatro(
        _cls: &Bound<'_, PyType>,
        seed: &str,
        challenge: &str,
    ) -> PyResult<Self> {
        if balatro_core::challenge::ChallengeDefinition::find(challenge).is_none() {
            return Err(PyValueError::new_err(format!(
                "unknown challenge '{challenge}'"
            )));
        }
        Ok(Self {
            inner: RunState::new_challenge_balatro(seed, challenge),
        })
    }

    pub fn seed(&self) -> u64 {
        self.inner.seed
    }

    pub fn endless(&self) -> bool {
        self.inner.endless
    }

    pub fn challenge(&self) -> Option<String> {
        self.inner
            .challenge
            .as_ref()
            .map(|challenge| challenge.id.clone())
    }

    pub fn rng_mode(&self) -> &'static str {
        if self.inner.rng.is_balatro_compat() {
            "balatro_compat"
        } else {
            "native"
        }
    }

    pub fn stake(&self) -> &'static str {
        self.inner.stake.name()
    }

    pub fn deck(&self) -> &'static str {
        self.inner.deck_kind.id()
    }

    pub fn vouchers(&self) -> Vec<String> {
        self.inner
            .vouchers
            .iter()
            .map(|voucher| voucher.id().to_string())
            .collect()
    }

    pub fn joker_slots(&self) -> usize {
        self.inner.joker_slots
    }

    pub fn consumable_slots(&self) -> usize {
        self.inner.consumable_slots
    }

    pub fn stake_rules_json(&self) -> String {
        serde_json::to_string(&self.inner.stake_rules()).unwrap()
    }

    pub fn phase(&self) -> &'static str {
        self.inner.phase.name()
    }

    pub fn ante(&self) -> u32 {
        self.inner.ante
    }

    pub fn blind(&self) -> &'static str {
        self.inner.blind.name()
    }

    pub fn boss(&self) -> &'static str {
        self.inner.boss.name()
    }

    pub fn money(&self) -> i32 {
        self.inner.money
    }

    pub fn hands_left(&self) -> u32 {
        self.inner.hands_left
    }

    pub fn discards_left(&self) -> u32 {
        self.inner.discards_left
    }

    pub fn round_score(&self) -> f64 {
        self.inner.round_score
    }

    pub fn target_score(&self) -> f64 {
        self.inner.target_score
    }

    pub fn hand(&self) -> Vec<(u8, u8)> {
        self.inner
            .hand
            .iter()
            .map(|card| (card.rank.value(), card.suit.index()))
            .collect()
    }

    pub fn hand_ids(&self) -> Vec<u8> {
        self.inner.hand_ids()
    }

    pub fn deck_len(&self) -> usize {
        self.inner.deck.len()
    }

    pub fn jokers(&self) -> Vec<String> {
        self.inner
            .jokers
            .iter()
            .map(|joker| joker.kind.name().to_string())
            .collect()
    }

    pub fn consumables(&self) -> Vec<String> {
        self.inner
            .consumables
            .iter()
            .map(|consumable| consumable.kind.name())
            .collect()
    }

    pub fn shop_json(&self) -> Option<String> {
        self.inner
            .shop
            .as_ref()
            .map(|shop| serde_json::to_string(shop).unwrap())
    }

    pub fn pack_json(&self) -> Option<String> {
        self.inner
            .pack
            .as_ref()
            .map(|pack| serde_json::to_string(pack).unwrap())
    }

    pub fn legal_actions(&self) -> Vec<String> {
        self.inner.legal_action_names()
    }

    pub fn observation_json(&self) -> String {
        self.inner.observation_json()
    }

    pub fn select_blind(&mut self) -> PyResult<()> {
        self.inner.select_blind().map_err(run_error)
    }

    pub fn skip_blind(&mut self) -> PyResult<()> {
        self.inner.skip_blind().map_err(run_error)
    }

    pub fn reroll_boss(&mut self) -> PyResult<()> {
        self.inner.reroll_boss().map_err(run_error)
    }

    pub fn play(&mut self, indices: Vec<usize>) -> PyResult<String> {
        let score = self.inner.play(&indices).map_err(run_error)?;
        serde_json::to_string(&score).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    pub fn discard(&mut self, indices: Vec<usize>) -> PyResult<()> {
        self.inner.discard(&indices).map_err(run_error)
    }

    pub fn continue_run(&mut self) -> PyResult<()> {
        self.inner.continue_run().map_err(run_error)
    }

    pub fn buy(&mut self, index: usize) -> PyResult<()> {
        self.inner.buy(index).map_err(run_error)
    }

    #[pyo3(signature = (index, targets=vec![]))]
    pub fn buy_and_use(&mut self, index: usize, targets: Vec<usize>) -> PyResult<()> {
        self.inner.buy_and_use(index, &targets).map_err(run_error)
    }

    pub fn sell_joker(&mut self, index: usize) -> PyResult<()> {
        self.inner.sell_joker(index).map_err(run_error)
    }

    pub fn sell_consumable(&mut self, index: usize) -> PyResult<()> {
        self.inner.sell_consumable(index).map_err(run_error)
    }

    pub fn move_joker(&mut self, from: usize, to: usize) -> PyResult<()> {
        self.inner.move_joker(from, to).map_err(run_error)
    }

    pub fn move_hand_card(&mut self, from: usize, to: usize) -> PyResult<()> {
        self.inner.move_hand_card(from, to).map_err(run_error)
    }

    pub fn sort_hand(&mut self, by_suit: bool) -> PyResult<()> {
        self.inner.sort_hand(by_suit).map_err(run_error)
    }

    pub fn enter_endless(&mut self) -> PyResult<()> {
        self.inner.enter_endless().map_err(run_error)
    }

    pub fn reroll(&mut self) -> PyResult<()> {
        self.inner.reroll().map_err(run_error)
    }

    pub fn use_consumable(&mut self, index: usize, targets: Vec<usize>) -> PyResult<()> {
        self.inner
            .use_consumable(index, &targets)
            .map_err(run_error)
    }

    pub fn open_pack(&mut self, index: usize) -> PyResult<()> {
        self.inner.open_pack(index).map_err(run_error)
    }

    pub fn skip_pack(&mut self) -> PyResult<()> {
        self.inner.skip_pack().map_err(run_error)
    }

    pub fn cash_out(&mut self) -> PyResult<()> {
        self.inner.cash_out().map_err(run_error)
    }

    pub fn state_json(&self) -> String {
        self.inner.to_json()
    }

    #[staticmethod]
    pub fn from_json(state: &str) -> PyResult<Self> {
        RunState::from_json(state)
            .map(|inner| Self { inner })
            .map_err(run_error)
    }

    pub fn state_hash(&self) -> u64 {
        self.inner.state_hash()
    }

    pub fn copy(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(content_catalog_json, m)?)?;
    m.add_class::<PyGame>()?;
    m.add_class::<PyRunGame>()?;
    Ok(())
}
