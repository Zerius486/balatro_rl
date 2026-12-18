"""NumPy & PyTorch bridge over Rust Rayon `balatro_rl._core.VecEnv`."""

from __future__ import annotations

from typing import Any

import numpy as np

from balatro_rl._core import VecEnv as _CoreVecEnv

OP_SELECT_BLIND = 0
OP_SKIP_BLIND = 1
OP_REROLL_BOSS = 2
OP_PLAY = 3
OP_DISCARD = 4
OP_BUY_SHOP = 5
OP_BUY_AND_USE_SHOP = 6
OP_SELL_JOKER = 7
OP_SELL_CONSUMABLE = 8
OP_MOVE_JOKER = 9
OP_USE_CONSUMABLE = 10
OP_REROLL_SHOP = 11
OP_CASH_OUT = 12
OP_PICK_PACK = 13
OP_SKIP_PACK = 14
OP_CONFIRM_PACK_TARGET = 15

NUM_OPS = 16
CARD_STOP = 16
CARD_ACTION_VOCAB = 17

ACTION_OPS: tuple[str, ...] = (
    "select_blind",
    "skip_blind",
    "reroll_boss",
    "play",
    "discard",
    "buy_shop",
    "buy_and_use_shop",
    "sell_joker",
    "sell_consumable",
    "move_joker",
    "use_consumable",
    "reroll_shop",
    "cash_out",
    "pick_pack",
    "skip_pack",
    "confirm_pack_target",
)

_DTYPE_MAP: dict[str, np.dtype[Any]] = {
    "float32": np.dtype(np.float32),
    "int32": np.dtype(np.int32),
    "uint8": np.dtype(np.uint8),
}


class BalatroVecEnv:
    """High-throughput Rayon-parallel Balatro vectorized environment."""

    def __init__(
        self,
        num_envs: int,
        seed: int = 0,
        stake: str = "white",
        deck: str = "red",
        max_steps: int = 512,
        reward_mode: str = "v1",
        failure_restart_prob: float = 0.0,
        *,
        lookahead: bool = True,
        _inner: Any = None,
    ) -> None:
        self._inner = (
            _inner
            if _inner is not None
            else _CoreVecEnv(
                num_envs=num_envs,
                seed=seed,
                stake=stake,
                deck=deck,
                max_steps=max_steps,
                reward_mode=reward_mode,
                failure_restart_prob=failure_restart_prob,
                lookahead=lookahead,
            )
        )
        self.lookahead = lookahead
        self.num_envs = num_envs
        self.stake = stake
        self.deck = deck
        self.max_steps = max_steps
        self.reward_mode = reward_mode
        self.failure_restart_prob = failure_restart_prob
        self.schema = self._inner.schema()
        self.vocabs: dict[str, int] = dict(self.schema["vocabs"])
        self._fields: dict[str, tuple[tuple[int, ...], np.dtype[Any]]] = {
            name: (tuple(shape), _DTYPE_MAP[dtype_name])
            for name, (shape, dtype_name) in self.schema["fields"].items()
        }

    @classmethod
    def _from_inner(
        cls,
        inner: _CoreVecEnv,
        *,
        stake: str,
        deck: str,
        max_steps: int,
        reward_mode: str,
        lookahead: bool,
    ) -> BalatroVecEnv:
        return cls(
            num_envs=inner.num_envs(),
            seed=0,
            stake=stake,
            deck=deck,
            max_steps=max_steps,
            reward_mode=reward_mode,
            failure_restart_prob=0.0,
            lookahead=lookahead,
            _inner=inner,
        )

    def current_obs(self) -> dict[str, np.ndarray]:
        return self._decode_obs(self._inner.current_obs())

    def fork_sanitized_batch(
        self,
        root_env_indices: list[int],
        world_seeds: list[int],
        max_steps: int | None = None,
    ) -> BalatroVecEnv:
        """Fork with the parent's episode clock. Search depth belongs to the caller."""
        if max_steps is not None:
            import warnings

            warnings.warn(
                "fork max_steps is ignored. Forks inherit the parent episode limit.",
                DeprecationWarning,
                stacklevel=2,
            )
        inner = self._inner.fork_sanitized_batch(root_env_indices, world_seeds)
        return self._from_inner(
            inner,
            stake=self.stake,
            deck=self.deck,
            max_steps=self.max_steps,
            reward_mode=self.reward_mode,
            lookahead=self.lookahead,
        )

    def _decode_obs(self, raw: dict[str, bytes]) -> dict[str, np.ndarray]:
        out: dict[str, np.ndarray] = {}
        for name, (shape, dtype) in self._fields.items():
            out[name] = np.frombuffer(raw[name], dtype=dtype).reshape(shape)
        return out

    def set_shaping_scale(self, scale: float) -> None:
        self._inner.set_shaping_scale(float(scale))

    def _decode_ep_info(self, raw: dict[str, bytes]) -> dict[str, np.ndarray]:
        n = self.num_envs
        return {
            "done": np.frombuffer(raw["done"], dtype=np.uint8).reshape((n,)).astype(bool),
            "won": np.frombuffer(raw["won"], dtype=np.uint8).reshape((n,)).astype(bool),
            "ante": np.frombuffer(raw["ante"], dtype=np.int32).reshape((n,)).copy(),
            "blinds_won": np.frombuffer(raw["blinds_won"], dtype=np.int32).reshape((n,)).copy(),
            "ep_return": np.frombuffer(raw["ep_return"], dtype=np.float32).reshape((n,)).copy(),
            "ep_len": np.frombuffer(raw["ep_len"], dtype=np.int32).reshape((n,)).copy(),
            "money": np.frombuffer(raw["money"], dtype=np.int32).reshape((n,)).copy(),
            "is_restarted": (
                np.frombuffer(raw["is_restarted"], dtype=np.uint8).reshape((n,)).astype(bool)
            ),
        }

    def reset(self, seeds: list[int] | None = None) -> dict[str, np.ndarray]:
        raw = self._inner.reset(seeds=seeds)
        return self._decode_obs(raw)

    def step(
        self, actions: dict[str, np.ndarray]
    ) -> tuple[
        dict[str, np.ndarray],
        np.ndarray,
        np.ndarray,
        np.ndarray,
        dict[str, np.ndarray],
    ]:
        op_type = np.ascontiguousarray(actions["op_type"], dtype=np.int32).tobytes()
        slot_primary = np.ascontiguousarray(actions["slot_primary"], dtype=np.int32).tobytes()
        slot_secondary = np.ascontiguousarray(actions["slot_secondary"], dtype=np.int32).tobytes()
        cards = np.ascontiguousarray(actions["cards"], dtype=np.int32).tobytes()

        raw_obs, raw_r, raw_term, raw_trunc, raw_ep = self._inner.step(
            op_type, slot_primary, slot_secondary, cards
        )
        obs = self._decode_obs(raw_obs)
        rewards = np.frombuffer(raw_r, dtype=np.float32).reshape((self.num_envs,)).copy()
        terminated = np.frombuffer(raw_term, dtype=np.uint8).reshape((self.num_envs,)).astype(bool)
        truncated = np.frombuffer(raw_trunc, dtype=np.uint8).reshape((self.num_envs,)).astype(bool)
        ep_info = self._decode_ep_info(raw_ep)
        return obs, rewards, terminated, truncated, ep_info

    def _unpack_actions(self, raw_tuple: tuple[bytes, bytes, bytes, bytes]) -> dict[str, np.ndarray]:
        raw_op, raw_sp, raw_ss, raw_cards = raw_tuple
        n = self.num_envs
        return {
            "op_type": np.frombuffer(raw_op, dtype=np.int32).reshape((n,)).copy(),
            "slot_primary": np.frombuffer(raw_sp, dtype=np.int32).reshape((n,)).copy(),
            "slot_secondary": np.frombuffer(raw_ss, dtype=np.int32).reshape((n,)).copy(),
            "cards": np.frombuffer(raw_cards, dtype=np.int32).reshape((n, 5)).copy(),
        }

    def heuristic_actions(self) -> dict[str, np.ndarray]:
        return self._unpack_actions(self._inner.heuristic_actions())

    def solver_actions(self, mode: str = "fast") -> dict[str, np.ndarray]:
        return self._unpack_actions(self._inner.solver_actions(mode=mode))


def obs_to_torch(obs: dict[str, np.ndarray], device: Any) -> dict[str, Any]:
    """Convert NumPy observation dictionary into device-resident PyTorch tensors."""
    import torch

    out: dict[str, torch.Tensor] = {}
    for key, arr in obs.items():
        if arr.dtype == np.uint8:
            t = torch.from_numpy(np.array(arr, copy=True)).to(dtype=torch.bool)
        elif arr.dtype == np.int32:
            t = torch.from_numpy(np.array(arr, copy=True)).to(dtype=torch.long)
        else:
            t = torch.from_numpy(np.array(arr, copy=True)).to(dtype=torch.float32)
        out[key] = t.to(device=device, non_blocking=True)
    return out
