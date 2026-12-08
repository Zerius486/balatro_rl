"""Python-facing game helpers.

The deterministic rules live in the Rust extension. This module only re-exports
the native ``Game`` type and provides small conversion helpers.
"""

from balatro_rl._core import Game

RANKS = ("2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A")
SUITS = ("♣", "♦", "♥", "♠")
STAKE_NAMES = ("white", "red", "green", "black", "blue", "purple", "orange", "gold")


def card_label(card: tuple[int, int]) -> str:
    """Convert a native ``(rank, suit)`` pair to a compact label."""
    rank, suit = card
    if not 2 <= rank <= 14:
        raise ValueError(f"invalid rank: {rank}")
    if not 0 <= suit < 4:
        raise ValueError(f"invalid suit: {suit}")
    return f"{RANKS[rank - 2]}{SUITS[suit]}"


__all__ = ["RANKS", "STAKE_NAMES", "SUITS", "Game", "card_label"]
