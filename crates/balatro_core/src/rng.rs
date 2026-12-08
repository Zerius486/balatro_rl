//! 确定性 RNG 与游戏内随机调用追踪。
//!
//! native 用于快速训练；balatro_compat 复刻 LuaJIT 与 Balatro 字符串种子流。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RngError {
    #[error("random range must be non-zero")]
    ZeroRange,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RngCall {
    pub sequence: u64,
    pub operation: String,
    pub arguments: Vec<u64>,
    pub result: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RngTrace {
    pub enabled: bool,
    pub calls: Vec<RngCall>,
}

impl RngTrace {
    pub fn record(&mut self, operation: &str, arguments: Vec<u64>, result: u64) {
        if !self.enabled {
            return;
        }
        let sequence = self.calls.len() as u64 + 1;
        self.calls.push(RngCall {
            sequence,
            operation: operation.to_string(),
            arguments,
            result,
        });
    }

    pub fn clear(&mut self) {
        self.calls.clear();
    }
}

pub trait RngCore {
    fn next_u64(&mut self) -> u64;
    fn below(&mut self, n: u64) -> u64;
    fn chance(&mut self, numerator: u64, denominator: u64) -> bool;
    fn coin(&mut self) -> bool;
}

fn splitmix64(x: &mut u64) -> u64 {
    *x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn derive_seed(master_seed: u64, env_id: u64, run_id: u64, episode_index: u64) -> u64 {
    let mut state = master_seed;
    for value in [env_id, run_id, episode_index] {
        state = splitmix64(&mut state) ^ value;
    }
    splitmix64(&mut state)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NativeRng {
    state: [u64; 4],
    pub trace: RngTrace,
}

impl NativeRng {
    pub fn new(seed: u64) -> Self {
        let mut state = seed;
        Self {
            state: [
                splitmix64(&mut state),
                splitmix64(&mut state),
                splitmix64(&mut state),
                splitmix64(&mut state),
            ],
            trace: RngTrace::default(),
        }
    }

    pub fn from_state(state: [u64; 4]) -> Self {
        Self {
            state,
            trace: RngTrace::default(),
        }
    }

    pub fn state(&self) -> [u64; 4] {
        self.state
    }

    pub fn enable_trace(&mut self, enabled: bool) {
        self.trace.enabled = enabled;
        if !enabled {
            self.trace.clear();
        }
    }

    pub fn take_trace(&mut self) -> Vec<RngCall> {
        std::mem::take(&mut self.trace.calls)
    }

    fn next_u64_raw(&mut self) -> u64 {
        let result = self.state[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.state[1] << 17;
        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];
        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);
        result
    }

    fn below_raw(&mut self, n: u64) -> u64 {
        assert!(n > 0, "random range must be non-zero");
        loop {
            let m = u128::from(self.next_u64_raw()) * u128::from(n);
            let low = m as u64;
            if low >= n.wrapping_neg() % n {
                return (m >> 64) as u64;
            }
        }
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let n = i as u64 + 1;
            let j = self.below_raw(n) as usize;
            self.trace.record("shuffle.below", vec![n], j as u64);
            items.swap(i, j);
        }
    }

    pub fn sample_indices(&mut self, n: usize, k: usize) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..n).collect();
        let k = k.min(n);
        for i in 0..k {
            let remaining = n - i;
            let j = i + self.below_raw(remaining as u64) as usize;
            self.trace
                .record("sample.below", vec![remaining as u64], (j - i) as u64);
            indices.swap(i, j);
        }
        indices.truncate(k);
        indices
    }

    pub fn fork(&mut self) -> Self {
        let seed = self.next_u64_raw();
        self.trace.record("fork", vec![], seed);
        Self::new(seed)
    }
}

impl RngCore for NativeRng {
    fn next_u64(&mut self) -> u64 {
        let result = self.next_u64_raw();
        self.trace.record("next_u64", vec![], result);
        result
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            panic!("{}", RngError::ZeroRange);
        }
        let result = self.below_raw(n);
        self.trace.record("below", vec![n], result);
        result
    }

    fn chance(&mut self, numerator: u64, denominator: u64) -> bool {
        assert!(denominator > 0, "chance denominator must be non-zero");
        let result = self.below_raw(denominator) < numerator;
        self.trace
            .record("chance", vec![numerator, denominator], u64::from(result));
        result
    }

    fn coin(&mut self) -> bool {
        let result = self.next_u64_raw() & 1 == 1;
        self.trace.record("coin", vec![], u64::from(result));
        result
    }
}

/// Balatro `math.random` 使用的 LuaJIT 223-bit Tausworthe 生成器。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BalatroCompatRng {
    state: [u64; 4],
}

impl BalatroCompatRng {
    /// 按 LuaJIT 的双精度种子初始化四个 64 位状态并预热。
    pub fn new(seed: f64) -> Self {
        let mut state = [0_u64; 4];
        let mut value = seed;
        let mut constants = 0x1109_0601_u32;
        for slot in &mut state {
            let minimum = 1_u64 << (constants & 0xff);
            constants >>= 8;
            value = value * std::f64::consts::PI + std::f64::consts::E;
            let mut bits = value.to_bits();
            if bits < minimum {
                bits += minimum;
            }
            *slot = bits;
        }
        let mut rng = Self { state };
        for _ in 0..10 {
            rng.step();
        }
        rng
    }

    pub fn from_state(state: [u64; 4]) -> Self {
        Self { state }
    }

    pub fn state(&self) -> [u64; 4] {
        self.state
    }

    fn step(&mut self) -> u64 {
        let mut result = 0_u64;
        for (index, (k, q, s)) in [(63, 31, 18), (58, 19, 28), (55, 24, 7), (47, 21, 8)]
            .into_iter()
            .enumerate()
        {
            let value = self.state[index];
            let mask = u64::MAX << (64 - k);
            let next = (((value << q) ^ value) >> (k - s)) ^ ((value & mask) << s);
            self.state[index] = next;
            result ^= next;
        }
        result
    }

    /// 生成 `[0, 1)` 浮点数，保留 LuaJIT 的 52 位输出精度。
    pub fn random(&mut self) -> f64 {
        let bits = self.step();
        let value = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
        value - 1.0
    }

    pub fn random_int(&mut self, minimum: i64, maximum: i64) -> i64 {
        let width = (maximum - minimum + 1) as f64;
        (self.random() * width).floor() as i64 + minimum
    }

    pub fn random_one(&mut self, maximum: i64) -> i64 {
        self.random_int(1, maximum)
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            let target = self.random_one(index as i64 + 1) as usize - 1;
            items.swap(index, target);
        }
    }
}

impl RngCore for BalatroCompatRng {
    fn next_u64(&mut self) -> u64 {
        self.step()
    }

    fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "random range must be non-zero");
        self.random_int(0, n as i64 - 1) as u64
    }

    fn chance(&mut self, numerator: u64, denominator: u64) -> bool {
        assert!(denominator > 0, "chance denominator must be non-zero");
        self.random_one(denominator as i64) <= numerator as i64
    }

    fn coin(&mut self) -> bool {
        self.random() < 0.5
    }
}

/// Balatro 字符串种子伪随机流：每个逻辑 key 维护独立状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BalatroPseudoRandom {
    pub seed: String,
    pub hashed_seed: f64,
    pub states: BTreeMap<String, f64>,
}

impl BalatroPseudoRandom {
    pub fn new(seed: impl Into<String>) -> Self {
        let seed = seed.into();
        let hashed_seed = pseudohash(&seed);
        Self {
            seed,
            hashed_seed,
            states: BTreeMap::new(),
        }
    }

    /// 取得并推进指定 key 的伪随机种子，对应 Lua 的 `pseudoseed(key)`。
    pub fn pseudoseed(&mut self, key: &str) -> f64 {
        if !self.states.contains_key(key) {
            let value = pseudohash(&format!("{key}{}", self.seed));
            self.states.insert(key.to_string(), value);
        }
        let value = self.states.get_mut(key).unwrap();
        *value = format_thirteen((2.134_453_429_141 + *value * 1.724_312_34) % 1.0).abs();
        (*value + self.hashed_seed) / 2.0
    }

    /// 不修改运行状态，预测某个 key 在给定种子下的下一次伪随机种子。
    pub fn predict_seed(key: &str, seed: &str) -> f64 {
        let value = format_thirteen(
            (2.134_453_429_141 + pseudohash(&format!("{key}{seed}")) * 1.724_312_34) % 1.0,
        )
        .abs();
        (value + pseudohash(seed)) / 2.0
    }

    pub fn random(&mut self, key: &str) -> f64 {
        BalatroCompatRng::new(self.pseudoseed(key)).random()
    }

    pub fn random_int(&mut self, key: &str, minimum: i64, maximum: i64) -> i64 {
        BalatroCompatRng::new(self.pseudoseed(key)).random_int(minimum, maximum)
    }

    pub fn random_index(&mut self, key: &str, length: usize) -> usize {
        assert!(length > 0, "random index needs a non-empty collection");
        self.random_int(key, 1, length as i64) as usize - 1
    }
}

/// Balatro's deterministic string hash used to derive per-key random seeds.
pub fn pseudohash(input: &str) -> f64 {
    let mut value = 1.0_f64;
    let bytes = input.as_bytes();
    for (offset, byte) in bytes.iter().enumerate().rev() {
        let position = (offset + 1) as f64;
        value = ((1.123_928_502_3 / value) * f64::from(*byte) * std::f64::consts::PI
            + std::f64::consts::PI * position)
            % 1.0;
    }
    value
}

fn format_thirteen(value: f64) -> f64 {
    format!("{value:.13}")
        .parse()
        .expect("formatted f64 must parse")
}

/// Runtime-selectable RNG backend used by a standard run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum RunRng {
    Native(NativeRng),
    Balatro(BalatroPseudoRandom),
}

impl RunRng {
    pub fn new_native(seed: u64) -> Self {
        Self::Native(NativeRng::new(seed))
    }

    pub fn new_balatro(seed: impl Into<String>) -> Self {
        Self::Balatro(BalatroPseudoRandom::new(seed))
    }

    pub fn is_balatro_compat(&self) -> bool {
        matches!(self, Self::Balatro(_))
    }

    pub fn below(&mut self, key: &str, n: u64) -> u64 {
        match self {
            Self::Native(rng) => rng.below(n),
            Self::Balatro(rng) => rng.random_index(key, n as usize) as u64,
        }
    }

    pub fn random(&mut self, key: &str) -> f64 {
        match self {
            Self::Native(rng) => rng.next_u64() as f64 / u64::MAX as f64,
            Self::Balatro(rng) => rng.random(key),
        }
    }

    pub fn chance(&mut self, key: &str, numerator: u64, denominator: u64) -> bool {
        match self {
            Self::Native(rng) => rng.chance(numerator, denominator),
            Self::Balatro(_) => self.random(key) < numerator as f64 / denominator as f64,
        }
    }

    pub fn coin(&mut self, key: &str) -> bool {
        match self {
            Self::Native(rng) => rng.coin(),
            Self::Balatro(rng) => rng.random(key) < 0.5,
        }
    }

    pub fn shuffle<T>(&mut self, key: &str, items: &mut [T]) {
        match self {
            Self::Native(rng) => rng.shuffle(items),
            Self::Balatro(rng) => BalatroCompatRng::new(rng.pseudoseed(key)).shuffle(items),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_answer_u64() {
        let mut rng = NativeRng::new(42);
        let expected = [
            1_546_998_764_402_558_742,
            6_990_951_692_964_543_102,
            12_544_586_762_248_559_009,
            17_057_574_109_182_124_193,
            18_295_552_978_065_317_476,
            14_199_186_830_065_750_584,
            13_267_978_908_934_200_754,
            15_679_888_225_317_814_407,
            14_044_878_350_692_344_958,
            10_760_895_422_300_929_085,
        ];
        for value in expected {
            assert_eq!(rng.next_u64(), value);
        }
    }

    #[test]
    fn known_answer_shuffle_and_ranges() {
        let mut rng = NativeRng::new(42);
        let mut values: Vec<u64> = (0..10).collect();
        rng.shuffle(&mut values);
        assert_eq!(values, vec![9, 1, 4, 2, 8, 7, 6, 5, 3, 0]);

        let mut rng = NativeRng::new(42);
        let expected = [0, 1, 3, 4, 4, 3, 3, 4, 3, 2];
        for value in expected {
            assert_eq!(rng.below(5), value);
        }
    }

    #[test]
    fn seed_derivation_is_stable() {
        assert_eq!(derive_seed(123, 4, 5, 6), 18_178_966_457_915_771_267);
        assert_ne!(derive_seed(123, 4, 5, 6), derive_seed(123, 4, 5, 7));
    }

    #[test]
    fn trace_records_logical_calls() {
        let mut rng = NativeRng::new(7);
        rng.enable_trace(true);
        let _ = rng.below(10);
        let _ = rng.coin();
        let mut values = [0_u64, 1, 2];
        rng.shuffle(&mut values);
        let trace = rng.take_trace();
        assert_eq!(trace[0].operation, "below");
        assert_eq!(trace[1].operation, "coin");
        assert_eq!(trace[2].operation, "shuffle.below");
        assert_eq!(trace[3].operation, "shuffle.below");
        assert_eq!(
            trace.iter().map(|call| call.sequence).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
    }

    #[test]
    fn state_round_trip_continues_identically() {
        let mut a = NativeRng::new(99);
        let _ = a.next_u64();
        let json = serde_json::to_string(&a).unwrap();
        let mut b: NativeRng = serde_json::from_str(&json).unwrap();
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn sample_indices_are_distinct() {
        let mut rng = NativeRng::new(1);
        let mut sample = rng.sample_indices(10, 4);
        assert_eq!(sample.len(), 4);
        assert!(sample.iter().all(|index| *index < 10));
        sample.sort_unstable();
        assert!(sample.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn luajit_known_answers() {
        let mut rng = BalatroCompatRng::new(0.123_456_789);
        let expected = [
            0.799_184_233_377_726_4,
            0.736_921_151_604_619_2,
            0.751_169_797_923_527_2,
            0.851_299_475_649_187_2,
            0.649_381_445_394_237,
        ];
        for value in expected {
            assert!((rng.random() - value).abs() < 1e-15);
        }

        let mut rng = BalatroCompatRng::new(0.123_456_789);
        let _ = rng.random();
        assert_eq!(rng.random_int(1, 100), 74);
        assert_eq!(rng.random_one(52), 40);
    }

    #[test]
    fn balatro_pseudohash_and_pseudoseed_known_answers() {
        let hashed = pseudohash("ABCDEFGH");
        assert!((hashed - 0.074_964_212_416_716_69).abs() < 1e-15);

        let mut random = BalatroPseudoRandom::new("ABCDEFGH");
        let expected = [
            0.305_987_971_136_108_37,
            0.067_696_797_036_158_34,
            0.156_808_385_022_508_35,
            0.310_464_595_824_358_37,
            0.075_415_896_227_658_35,
        ];
        for value in expected {
            let actual = random.pseudoseed("boss");
            assert!((actual - value).abs() < 1e-15, "{actual} != {value}");
        }

        let mut random = BalatroPseudoRandom::new("ABCDEFGH");
        assert!((random.random("boss") - 0.224_477_718_498_907_08).abs() < 1e-15);
        let mut random = BalatroPseudoRandom::new("ABCDEFGH");
        assert_eq!(random.random_int("boss", 1, 100), 23);
    }

    #[test]
    fn balatro_rng_state_round_trip() {
        let mut a = BalatroCompatRng::new(0.987_654_321);
        let _ = a.random();
        let json = serde_json::to_string(&a).unwrap();
        let mut b: BalatroCompatRng = serde_json::from_str(&json).unwrap();
        for _ in 0..100 {
            assert_eq!(a.random().to_bits(), b.random().to_bits());
        }
    }
}
