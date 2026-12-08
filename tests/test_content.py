import json

from balatro_rl import RunGame, content_catalog_json


def test_content_catalog_counts():
    catalog = json.loads(content_catalog_json())
    assert len(catalog["jokers"]) == 150
    assert len(catalog["consumables"]) == 52
    assert len(catalog["vouchers"]) == 32
    assert len(catalog["decks"]) == 15
    assert len(catalog["blinds"]) == 30
    assert len(catalog["tags"]) == 24
    assert len(catalog["booster_packs"]) == 15
    assert len(catalog["enhancements"]) == 8
    assert len(catalog["editions"]) == 4
    assert len(catalog["seals"]) == 4
    assert len(catalog["stickers"]) == 3


def test_every_deck_is_selectable_and_persisted():
    for deck in (
        "red",
        "blue",
        "yellow",
        "green",
        "black",
        "magic",
        "nebula",
        "ghost",
        "abandoned",
        "checkered",
        "zodiac",
        "painted",
        "anaglyph",
        "plasma",
        "erratic",
    ):
        run = RunGame(seed=7, deck=deck)
        assert run.deck() == f"b_{deck}"
        assert RunGame.from_json(run.state_json()).deck() == f"b_{deck}"


def test_content_catalog_records_sources():
    catalog = json.loads(content_catalog_json())
    assert catalog["game_version"] == "1.0.1o"
    assert len(catalog["sources"]) >= 6
