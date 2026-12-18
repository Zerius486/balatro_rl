use balatro_core::catalog::catalog_json;
use balatro_core::content::DeckKind;
use balatro_core::game::{GameError, GameState};
use balatro_core::run::{RunError, RunState};
use balatro_core::stake::Stake;
use balatro_env::obs::ObsBatch;
use balatro_env::schema::*;
use balatro_env::{EpSummary, FactoredAction, RewardMode, SolverMode, VecEnv};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyType};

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

fn parse_deck(deck: &str) -> PyResult<DeckKind> {
    let deck_id = if deck.starts_with("b_") {
        deck.to_string()
    } else {
        format!("b_{deck}")
    };
    DeckKind::from_id(&deck_id)
        .ok_or_else(|| PyValueError::new_err(format!("unknown deck '{deck}'")))
}

fn parse_stake(stake: &str) -> PyResult<Stake> {
    Stake::from_name(stake).ok_or_else(|| PyValueError::new_err(format!("unknown stake '{stake}'")))
}

fn pack_obs_dict(py: Python<'_>, obs: &ObsBatch) -> PyResult<Py<PyDict>> {
    let d = PyDict::new(py);
    d.set_item(
        "global_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.global_scalars)),
    )?;
    d.set_item(
        "deck_summary",
        PyBytes::new(py, bytemuck::cast_slice(&obs.deck_summary)),
    )?;
    d.set_item(
        "global_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.global_ids)),
    )?;
    d.set_item(
        "vouchers_mask",
        PyBytes::new(py, bytemuck::cast_slice(&obs.vouchers_mask)),
    )?;
    d.set_item(
        "tags_count",
        PyBytes::new(py, bytemuck::cast_slice(&obs.tags_count)),
    )?;
    d.set_item(
        "hand_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.hand_ids)),
    )?;
    d.set_item(
        "hand_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.hand_scalars)),
    )?;
    d.set_item(
        "joker_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.joker_ids)),
    )?;
    d.set_item(
        "joker_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.joker_scalars)),
    )?;
    d.set_item(
        "cons_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.cons_ids)),
    )?;
    d.set_item(
        "cons_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.cons_scalars)),
    )?;
    d.set_item(
        "shop_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.shop_ids)),
    )?;
    d.set_item(
        "shop_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.shop_scalars)),
    )?;
    d.set_item(
        "pack_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.pack_ids)),
    )?;
    d.set_item(
        "pack_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.pack_scalars)),
    )?;
    d.set_item(
        "extra_global_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.extra_global_scalars)),
    )?;
    d.set_item(
        "extra_global_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.extra_global_ids)),
    )?;
    d.set_item(
        "joker_target_ids",
        PyBytes::new(py, bytemuck::cast_slice(&obs.joker_target_ids)),
    )?;
    d.set_item(
        "hand_extra_scalars",
        PyBytes::new(py, bytemuck::cast_slice(&obs.hand_extra_scalars)),
    )?;
    d.set_item(
        "pending_target_id",
        PyBytes::new(py, bytemuck::cast_slice(&obs.pending_target_id)),
    )?;
    d.set_item("op_mask", PyBytes::new(py, &obs.op_mask))?;
    d.set_item("shop_buy_mask", PyBytes::new(py, &obs.shop_buy_mask))?;
    d.set_item(
        "shop_buy_use_mask",
        PyBytes::new(py, &obs.shop_buy_use_mask),
    )?;
    d.set_item("joker_sell_mask", PyBytes::new(py, &obs.joker_sell_mask))?;
    d.set_item(
        "joker_move_src_mask",
        PyBytes::new(py, &obs.joker_move_src_mask),
    )?;
    d.set_item(
        "joker_move_dst_mask",
        PyBytes::new(py, &obs.joker_move_dst_mask),
    )?;
    d.set_item("cons_use_mask", PyBytes::new(py, &obs.cons_use_mask))?;
    d.set_item("cons_sell_mask", PyBytes::new(py, &obs.cons_sell_mask))?;
    d.set_item(
        "cons_target_bounds",
        PyBytes::new(py, bytemuck::cast_slice(&obs.cons_target_bounds)),
    )?;
    d.set_item("cons_aura_mask", PyBytes::new(py, &obs.cons_aura_mask))?;
    d.set_item("pack_pick_mask", PyBytes::new(py, &obs.pack_pick_mask))?;
    d.set_item(
        "pending_target_bounds",
        PyBytes::new(py, bytemuck::cast_slice(&obs.pending_target_bounds)),
    )?;
    d.set_item("pending_is_aura", PyBytes::new(py, &obs.pending_is_aura))?;
    d.set_item("hand_present", PyBytes::new(py, &obs.hand_present))?;
    d.set_item("hand_aura_ok", PyBytes::new(py, &obs.hand_aura_ok))?;
    d.set_item(
        "forced_card_slot",
        PyBytes::new(py, bytemuck::cast_slice(&obs.forced_card_slot)),
    )?;
    Ok(d.unbind())
}

fn pack_ep_summary(py: Python<'_>, ep: &EpSummary) -> PyResult<Py<PyDict>> {
    let d = PyDict::new(py);
    d.set_item("done", PyBytes::new(py, &ep.done))?;
    d.set_item("won", PyBytes::new(py, &ep.won))?;
    d.set_item("ante", PyBytes::new(py, bytemuck::cast_slice(&ep.ante)))?;
    d.set_item(
        "blinds_won",
        PyBytes::new(py, bytemuck::cast_slice(&ep.blinds_won)),
    )?;
    d.set_item(
        "ep_return",
        PyBytes::new(py, bytemuck::cast_slice(&ep.ep_return)),
    )?;
    d.set_item("ep_len", PyBytes::new(py, bytemuck::cast_slice(&ep.ep_len)))?;
    d.set_item("money", PyBytes::new(py, bytemuck::cast_slice(&ep.money)))?;
    d.set_item("is_restarted", PyBytes::new(py, &ep.is_restarted))?;
    Ok(d.unbind())
}

fn read_le_i32(chunk: &[u8]) -> i32 {
    i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
}

type StepTuple = (
    Py<PyDict>,
    Py<PyBytes>,
    Py<PyBytes>,
    Py<PyBytes>,
    Py<PyDict>,
);
type HeuristicTuple = (Py<PyBytes>, Py<PyBytes>, Py<PyBytes>, Py<PyBytes>);

#[pyclass(name = "VecEnv", module = "balatro_rl._core")]
pub struct PyVecEnv {
    inner: VecEnv,
}

fn pack_factored_actions(py: Python<'_>, actions: Vec<FactoredAction>) -> HeuristicTuple {
    let n = actions.len();
    let mut op = Vec::with_capacity(n);
    let mut sp = Vec::with_capacity(n);
    let mut ss = Vec::with_capacity(n);
    let mut cards = Vec::with_capacity(n * MAX_CARD_PICKS);
    for a in actions {
        op.push(a.op_type);
        sp.push(a.slot_primary);
        ss.push(a.slot_secondary);
        cards.extend_from_slice(&a.cards);
    }
    (
        PyBytes::new(py, bytemuck::cast_slice(&op)).unbind(),
        PyBytes::new(py, bytemuck::cast_slice(&sp)).unbind(),
        PyBytes::new(py, bytemuck::cast_slice(&ss)).unbind(),
        PyBytes::new(py, bytemuck::cast_slice(&cards)).unbind(),
    )
}

#[pymethods]
impl PyVecEnv {
    #[new]
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (num_envs, seed=0, stake="white", deck="red", max_steps=512, reward_mode="v1", failure_restart_prob=0.0, lookahead=true))]
    pub fn new(
        num_envs: usize,
        seed: u64,
        stake: &str,
        deck: &str,
        max_steps: u32,
        reward_mode: &str,
        failure_restart_prob: f32,
        lookahead: bool,
    ) -> PyResult<Self> {
        if num_envs == 0 {
            return Err(PyValueError::new_err("num_envs must be positive"));
        }
        let stake = parse_stake(stake)?;
        let deck = parse_deck(deck)?;
        let reward_mode = RewardMode::from_name(reward_mode).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown reward_mode '{reward_mode}'; expected 'v1', 'sts2', or 'sts3'"
            ))
        })?;
        Ok(Self {
            inner: VecEnv::new_with_lookahead(
                num_envs,
                seed,
                stake,
                deck,
                max_steps,
                reward_mode,
                failure_restart_prob,
                lookahead,
            ),
        })
    }

    pub fn set_shaping_scale(&mut self, scale: f32) {
        self.inner.set_shaping_scale(scale);
    }

    pub fn num_envs(&self) -> usize {
        self.inner.num_envs
    }

    pub fn current_obs(&self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        pack_obs_dict(py, &self.inner.obs)
    }

    pub fn fork_sanitized_batch(
        &self,
        py: Python<'_>,
        root_env_indices: Vec<usize>,
        world_seeds: Vec<u64>,
    ) -> PyResult<Self> {
        let forked = py
            .detach(|| {
                self.inner
                    .fork_sanitized_batch(&root_env_indices, &world_seeds)
            })
            .map_err(PyValueError::new_err)?;
        Ok(Self { inner: forked })
    }

    #[pyo3(signature = (seeds=None))]
    pub fn reset(&mut self, py: Python<'_>, seeds: Option<Vec<u64>>) -> PyResult<Py<PyDict>> {
        let res = py.detach(|| self.inner.reset(seeds.as_deref()));
        res.map_err(PyValueError::new_err)?;
        pack_obs_dict(py, &self.inner.obs)
    }

    pub fn step(
        &mut self,
        py: Python<'_>,
        op_type: &[u8],
        slot_primary: &[u8],
        slot_secondary: &[u8],
        cards: &[u8],
    ) -> PyResult<StepTuple> {
        let n = self.inner.num_envs;
        if op_type.len() != n * 4 {
            return Err(PyValueError::new_err(format!(
                "op_type byte length mismatch: expected {}, got {}",
                n * 4,
                op_type.len()
            )));
        }
        if slot_primary.len() != n * 4 {
            return Err(PyValueError::new_err(format!(
                "slot_primary byte length mismatch: expected {}, got {}",
                n * 4,
                slot_primary.len()
            )));
        }
        if slot_secondary.len() != n * 4 {
            return Err(PyValueError::new_err(format!(
                "slot_secondary byte length mismatch: expected {}, got {}",
                n * 4,
                slot_secondary.len()
            )));
        }
        if cards.len() != n * MAX_CARD_PICKS * 4 {
            return Err(PyValueError::new_err(format!(
                "cards byte length mismatch: expected {}, got {}",
                n * MAX_CARD_PICKS * 4,
                cards.len()
            )));
        }

        let mut actions = Vec::with_capacity(n);
        for i in 0..n {
            let c_off = i * MAX_CARD_PICKS * 4;
            actions.push(FactoredAction {
                op_type: read_le_i32(&op_type[i * 4..i * 4 + 4]),
                slot_primary: read_le_i32(&slot_primary[i * 4..i * 4 + 4]),
                slot_secondary: read_le_i32(&slot_secondary[i * 4..i * 4 + 4]),
                cards: [
                    read_le_i32(&cards[c_off..c_off + 4]),
                    read_le_i32(&cards[c_off + 4..c_off + 8]),
                    read_le_i32(&cards[c_off + 8..c_off + 12]),
                    read_le_i32(&cards[c_off + 12..c_off + 16]),
                    read_le_i32(&cards[c_off + 16..c_off + 20]),
                ],
            });
        }

        let res = py.detach(|| self.inner.step_batch(&actions));
        res.map_err(PyValueError::new_err)?;

        let obs_dict = pack_obs_dict(py, &self.inner.obs)?;
        let rewards = PyBytes::new(py, bytemuck::cast_slice(&self.inner.rewards)).unbind();
        let terminated = PyBytes::new(py, &self.inner.terminated).unbind();
        let truncated = PyBytes::new(py, &self.inner.truncated).unbind();
        let ep_dict = pack_ep_summary(py, &self.inner.ep_summary)?;
        Ok((obs_dict, rewards, terminated, truncated, ep_dict))
    }

    pub fn heuristic_actions(&self, py: Python<'_>) -> PyResult<HeuristicTuple> {
        let actions = py.detach(|| self.inner.heuristic_actions());
        Ok(pack_factored_actions(py, actions))
    }

    #[pyo3(signature = (mode="fast"))]
    pub fn solver_actions(&self, py: Python<'_>, mode: &str) -> PyResult<HeuristicTuple> {
        let solver_mode = SolverMode::from_name(mode).ok_or_else(|| {
            PyValueError::new_err(format!(
                "unknown solver mode '{mode}'; expected 'fast' or 'deep'"
            ))
        })?;
        let actions = py.detach(|| self.inner.solver_actions(solver_mode));
        Ok(pack_factored_actions(py, actions))
    }

    pub fn schema(&self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        let d = PyDict::new(py);
        let n = self.inner.num_envs;
        let fields = PyDict::new(py);
        fields.set_item("global_scalars", ((n, GLOBAL_SCALARS_DIM), "float32"))?;
        fields.set_item("deck_summary", ((n, DECK_SUMMARY_DIM), "float32"))?;
        fields.set_item("global_ids", ((n, GLOBAL_IDS_DIM), "int32"))?;
        fields.set_item("vouchers_mask", ((n, VOUCHERS_DIM), "float32"))?;
        fields.set_item("tags_count", ((n, TAGS_DIM), "float32"))?;
        fields.set_item("hand_ids", ((n, MAX_HAND, HAND_IDS_DIM), "int32"))?;
        fields.set_item("hand_scalars", ((n, MAX_HAND, HAND_SCALARS_DIM), "float32"))?;
        fields.set_item("joker_ids", ((n, MAX_JOKERS_OBS, JOKER_IDS_DIM), "int32"))?;
        fields.set_item(
            "joker_scalars",
            ((n, MAX_JOKERS_OBS, JOKER_SCALARS_DIM), "float32"),
        )?;
        fields.set_item(
            "cons_ids",
            ((n, MAX_CONSUMABLES_OBS, CONS_IDS_DIM), "int32"),
        )?;
        fields.set_item(
            "cons_scalars",
            ((n, MAX_CONSUMABLES_OBS, CONS_SCALARS_DIM), "float32"),
        )?;
        fields.set_item("shop_ids", ((n, MAX_SHOP_ITEMS, SHOP_IDS_DIM), "int32"))?;
        fields.set_item(
            "shop_scalars",
            ((n, MAX_SHOP_ITEMS, SHOP_SCALARS_DIM), "float32"),
        )?;
        fields.set_item("pack_ids", ((n, MAX_PACK_OPTIONS, PACK_IDS_DIM), "int32"))?;
        fields.set_item(
            "pack_scalars",
            ((n, MAX_PACK_OPTIONS, PACK_SCALARS_DIM), "float32"),
        )?;
        fields.set_item(
            "extra_global_scalars",
            ((n, EXTRA_GLOBAL_SCALARS_DIM), "float32"),
        )?;
        fields.set_item("extra_global_ids", ((n, EXTRA_GLOBAL_IDS_DIM), "int32"))?;
        fields.set_item(
            "joker_target_ids",
            ((n, MAX_JOKERS_OBS, JOKER_TARGET_IDS_DIM), "int32"),
        )?;
        fields.set_item(
            "hand_extra_scalars",
            ((n, MAX_HAND, HAND_EXTRA_SCALARS_DIM), "float32"),
        )?;
        fields.set_item("pending_target_id", ((n,), "int32"))?;
        fields.set_item("op_mask", ((n, NUM_OPS), "uint8"))?;
        fields.set_item("shop_buy_mask", ((n, MAX_SHOP_ITEMS), "uint8"))?;
        fields.set_item("shop_buy_use_mask", ((n, MAX_SHOP_ITEMS), "uint8"))?;
        fields.set_item("joker_sell_mask", ((n, MAX_JOKERS_OBS), "uint8"))?;
        fields.set_item("joker_move_src_mask", ((n, MAX_JOKERS_OBS), "uint8"))?;
        fields.set_item("joker_move_dst_mask", ((n, MAX_JOKERS_OBS), "uint8"))?;
        fields.set_item("cons_use_mask", ((n, MAX_CONSUMABLES_OBS), "uint8"))?;
        fields.set_item("cons_sell_mask", ((n, MAX_CONSUMABLES_OBS), "uint8"))?;
        fields.set_item("cons_target_bounds", ((n, MAX_CONSUMABLES_OBS, 2), "int32"))?;
        fields.set_item("cons_aura_mask", ((n, MAX_CONSUMABLES_OBS), "uint8"))?;
        fields.set_item("pack_pick_mask", ((n, MAX_PACK_OPTIONS), "uint8"))?;
        fields.set_item("pending_target_bounds", ((n, 2), "int32"))?;
        fields.set_item("pending_is_aura", ((n,), "uint8"))?;
        fields.set_item("hand_present", ((n, MAX_HAND), "uint8"))?;
        fields.set_item("hand_aura_ok", ((n, MAX_HAND), "uint8"))?;
        fields.set_item("forced_card_slot", ((n,), "int32"))?;
        d.set_item("fields", fields)?;

        let vocabs = PyDict::new(py);
        vocabs.set_item("num_ops", NUM_OPS)?;
        vocabs.set_item("card_stop", CARD_STOP)?;
        vocabs.set_item("card_action_vocab", CARD_ACTION_VOCAB)?;
        vocabs.set_item("max_hand", MAX_HAND)?;
        vocabs.set_item("max_jokers", MAX_JOKERS_OBS)?;
        vocabs.set_item("max_consumables", MAX_CONSUMABLES_OBS)?;
        vocabs.set_item("max_shop_items", MAX_SHOP_ITEMS)?;
        vocabs.set_item("max_pack_options", MAX_PACK_OPTIONS)?;
        vocabs.set_item("max_card_picks", MAX_CARD_PICKS)?;
        vocabs.set_item("deck_vocab", DECK_VOCAB)?;
        vocabs.set_item("boss_vocab", BOSS_VOCAB)?;
        vocabs.set_item("tag_vocab", TAG_VOCAB)?;
        vocabs.set_item("joker_vocab", JOKER_VOCAB)?;
        vocabs.set_item("cons_vocab", CONS_VOCAB)?;
        vocabs.set_item("voucher_vocab", VOUCHER_VOCAB)?;
        vocabs.set_item("booster_vocab", BOOSTER_VOCAB)?;
        vocabs.set_item("rank_vocab", RANK_VOCAB)?;
        vocabs.set_item("suit_vocab", SUIT_VOCAB)?;
        vocabs.set_item("enh_vocab", ENH_VOCAB)?;
        vocabs.set_item("edition_vocab", EDITION_VOCAB)?;
        vocabs.set_item("seal_vocab", SEAL_VOCAB)?;
        vocabs.set_item("shop_cat_vocab", SHOP_CAT_VOCAB)?;
        vocabs.set_item("shop_content_vocab", SHOP_CONTENT_VOCAB)?;
        vocabs.set_item("hand_type_vocab", HAND_TYPE_VOCAB)?;
        d.set_item("vocabs", vocabs)?;
        Ok(d.unbind())
    }
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(content_catalog_json, m)?)?;
    m.add_class::<PyGame>()?;
    m.add_class::<PyRunGame>()?;
    m.add_class::<PyVecEnv>()?;
    Ok(())
}
