"""Tests for hierarchical, two-sided Fibonacci structure."""

from dataclasses import replace
from datetime import UTC, datetime, timedelta
from decimal import Decimal
from typing import Any

import pytest

from laakhay.ta.core.dataset import Dataset
from laakhay.ta.core.ohlcv import OHLCV
from laakhay.ta.core.series import Series
from laakhay.ta.core.types import Price
from laakhay.ta.indicators.pattern import fib_structure
from laakhay.ta.registry.models import SeriesContext


def _bars() -> OHLCV:
    highs = [10, 12, 11, 14, 13, 16, 15, 15, 14, 6]
    lows = [9, 10, 8, 13, 12, 13, 7, 12, 11, 4]
    closes = [9, 11, 10, 13, 12, 15, 14, 14, 13, 4]
    timestamps = tuple(datetime(2024, 1, 1, tzinfo=UTC) + timedelta(minutes=30 * i) for i in range(len(highs)))

    def prices(values: list[int]) -> tuple[Decimal, ...]:
        return tuple(Decimal(str(value)) for value in values)

    return OHLCV(
        timestamps=timestamps,
        opens=prices(closes),
        highs=prices(highs),
        lows=prices(lows),
        closes=prices(closes),
        volumes=tuple(Decimal("1") for _ in highs),
        is_closed=tuple(True for _ in highs),
        symbol="BTCUSDT",
        timeframe="30m",
    )


def _context(bars: OHLCV) -> SeriesContext:
    return SeriesContext(
        high=bars.to_series("high"),
        low=bars.to_series("low"),
        close=bars.to_series("close"),
    )


def _options() -> dict[str, Any]:
    return {
        "left": 1,
        "right": 1,
        "atr_period": 14,
        "min_extension_atr": 0,
        "anchor_break_atr": 1,
        "touch_tolerance_atr": 0,
        "break_buffer_atr": 100,
        "rejection_atr": 100,
        "cluster_tolerance_atr": 0,
    }


def test_builds_both_directions_from_native_ohlcv_and_dataset_view() -> None:
    bars = _bars()
    result = fib_structure(bars, **_options())

    assert len(result.long_levels) == 2
    assert len(result.short_levels) == 2
    assert result.short_levels[0].tested_before_available
    assert not any(result.short_levels[0].active_mask)

    first_long = result.long_levels[0]
    assert first_long.anchor_price == Decimal("8")
    assert first_long.extension_price == Decimal("14")
    assert first_long.price == Decimal("10.292")
    assert first_long.available_index == 4  # Pivot at 3, confirmed one bar later.
    assert first_long.active_mask[4]
    assert first_long.active_mask[5]
    assert not first_long.active_mask[6]
    assert first_long.touch_mask[6]
    assert first_long.retired_mask[9]
    assert not first_long.valid_mask[9]
    assert result.long_levels[1].anchor_price == first_long.anchor_price

    first_short, second_short = result.short_levels
    assert first_short.retired_index == 5
    assert second_short.epoch > first_short.epoch
    assert second_short.anchor_price == Decimal("16")

    line = result.series_for(first_long, state="active")
    assert isinstance(line, Series)
    assert line.timestamps == result.timestamps
    assert line.values[4] == first_long.price
    assert line.availability_mask == first_long.active_mask

    dataset = Dataset()
    dataset.add_series("BTCUSDT", "30m", bars)
    from_dataset = fib_structure(dataset, **_options())
    from_view = fib_structure(dataset.select(symbol="BTCUSDT", timeframe="30m"), **_options())
    assert from_dataset.levels == result.levels
    assert from_view.levels == result.levels

    multi_market = Dataset()
    multi_market.add_series("BTCUSDT", "30m", bars)
    multi_market.add_series("ETHUSDT", "30m", replace(bars, symbol="ETHUSDT"))
    with pytest.raises(ValueError, match="Select one symbol and timeframe"):
        fib_structure(multi_market, **_options())


def test_high_pivot_alone_does_not_seed_a_bullish_anchor() -> None:
    highs = [10, 12, 11, 12]
    lows = [8, 9, 10, 11]
    timestamps = tuple(datetime(2024, 1, 1, tzinfo=UTC) + timedelta(minutes=30 * i) for i in range(4))

    def series(values: list[int]) -> Series[Price]:
        return Series(
            timestamps=timestamps,
            values=tuple(Decimal(value) for value in values),
            symbol="BTCUSDT",
            timeframe="30m",
        )

    context = SeriesContext(high=series(highs), low=series(lows), close=series([9, 11, 10, 10]))
    result = fib_structure(context, left=1, right=1)

    assert result.long_levels == ()


def test_level_break_and_rejection_events_are_timestamp_aligned() -> None:
    bars = _bars()
    options = _options()
    options["anchor_break_atr"] = 100
    options["break_buffer_atr"] = 0
    options["rejection_atr"] = 0

    result = fib_structure(bars, **options)
    first_long = result.long_levels[0]

    assert first_long.first_touch_index == 6
    assert first_long.rejected_index == 6
    assert first_long.rejected_mask[6]
    assert first_long.broken_index == 9
    assert first_long.broken_mask[9]
    assert not first_long.valid_mask[9]


def test_misaligned_context_is_rejected() -> None:
    bars = _bars()
    close = bars.to_series("close")
    mismatched_close = Series[Price](
        timestamps=close.timestamps[:-1],
        values=close.values[:-1],
        symbol=close.symbol,
        timeframe=close.timeframe,
    )
    context = SeriesContext(
        high=bars.to_series("high"),
        low=bars.to_series("low"),
        close=mismatched_close,
    )

    with pytest.raises(ValueError, match="align"):
        fib_structure(context)
