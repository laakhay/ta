"""Rust-backed structural Fibonacci analysis over Laakhay TA data."""

from __future__ import annotations

import math
from dataclasses import dataclass
from decimal import Decimal
from typing import Any, Literal

from ...core.dataset import Dataset, DatasetView
from ...core.ohlcv import OHLCV
from ...core.series import Series
from ...core.types import Price, Timestamp
from ...registry.models import SeriesContext

FibSide = Literal["long", "short"]
FibLevelState = Literal["valid", "active"]


def _mask(length: int, start: int, end: int) -> tuple[bool, ...]:
    start = max(0, min(length, start))
    end = max(start, min(length, end))
    return tuple(start <= index < end for index in range(length))


@dataclass(frozen=True, slots=True)
class FibStructureLevel:
    """One fixed-price retracement level and its causal lifecycle."""

    level_id: str
    side: FibSide
    epoch: int
    cluster_id: str
    confluence_count_at_creation: int
    ratio: Decimal
    price: Decimal
    anchor_price: Decimal
    anchor_timestamp: Timestamp
    extension_price: Decimal
    extension_timestamp: Timestamp
    available_at: Timestamp
    available_index: int
    bars_count: int
    strength_at_creation_atr: float
    first_touch_index: int | None = None
    broken_index: int | None = None
    retired_index: int | None = None
    rejected_index: int | None = None
    tested_before_available: bool = False

    def _valid_end(self) -> int:
        ends = [value for value in (self.broken_index, self.retired_index) if value is not None]
        return min(ends) if ends else self.bars_count

    def _active_end(self) -> int:
        ends = [value for value in (self.first_touch_index, self.broken_index, self.retired_index) if value is not None]
        return min(ends) if ends else self.bars_count

    @property
    def valid_mask(self) -> tuple[bool, ...]:
        """True once knowable and until the level breaks or its anchor retires."""
        return _mask(self.bars_count, self.available_index, self._valid_end())

    @property
    def active_mask(self) -> tuple[bool, ...]:
        """True while valid and not yet tested by price."""
        return _mask(self.bars_count, self.available_index, self._active_end())

    @property
    def touch_mask(self) -> tuple[bool, ...]:
        """One-bar event at first known touch, or availability if tested earlier."""
        if self.first_touch_index is None:
            return tuple(False for _ in range(self.bars_count))
        event_index = max(self.available_index, self.first_touch_index)
        return tuple(index == event_index for index in range(self.bars_count))

    @property
    def broken_mask(self) -> tuple[bool, ...]:
        """One-bar event when a close invalidates this price level."""
        if self.broken_index is None:
            return tuple(False for _ in range(self.bars_count))
        event_index = max(self.available_index, self.broken_index)
        return tuple(index == event_index for index in range(self.bars_count))

    @property
    def retired_mask(self) -> tuple[bool, ...]:
        """One-bar event when the parent anchor epoch ends."""
        if self.retired_index is None:
            return tuple(False for _ in range(self.bars_count))
        event_index = max(self.available_index, self.retired_index)
        return tuple(index == event_index for index in range(self.bars_count))

    @property
    def rejected_mask(self) -> tuple[bool, ...]:
        """One-bar event when price moves away from a tested level."""
        if self.rejected_index is None or self.rejected_index < self.available_index:
            return tuple(False for _ in range(self.bars_count))
        return tuple(index == self.rejected_index for index in range(self.bars_count))

    def is_valid_at(self, index: int) -> bool:
        return 0 <= index < self.bars_count and self.available_index <= index < self._valid_end()

    def is_active_at(self, index: int) -> bool:
        return 0 <= index < self.bars_count and self.available_index <= index < self._active_end()


@dataclass(frozen=True, slots=True)
class FibStructureResult:
    """Variable-cardinality levels aligned to one symbol and timeframe."""

    timestamps: tuple[Timestamp, ...]
    symbol: str
    timeframe: str
    levels: tuple[FibStructureLevel, ...]

    @property
    def long_levels(self) -> tuple[FibStructureLevel, ...]:
        return tuple(level for level in self.levels if level.side == "long")

    @property
    def short_levels(self) -> tuple[FibStructureLevel, ...]:
        return tuple(level for level in self.levels if level.side == "short")

    def series_for(
        self,
        level: FibStructureLevel | str,
        *,
        state: FibLevelState = "valid",
    ) -> Series[Price]:
        """Materialize a level as a standard TA Series for plotting or analysis."""
        if state not in {"valid", "active"}:
            raise ValueError("state must be 'valid' or 'active'")
        if isinstance(level, str):
            try:
                selected = next(item for item in self.levels if item.level_id == level)
            except StopIteration as exc:
                raise KeyError(f"Unknown Fib level: {level}") from exc
        else:
            selected = level
            if selected not in self.levels:
                raise ValueError("level does not belong to this FibStructureResult")

        availability = selected.valid_mask if state == "valid" else selected.active_mask
        return Series[Price](
            timestamps=self.timestamps,
            values=tuple(selected.price for _ in self.timestamps),
            symbol=self.symbol,
            timeframe=self.timeframe,
            availability_mask=availability,
        )

    def lines(
        self,
        *,
        side: FibSide | None = None,
        state: FibLevelState = "valid",
        include_inactive: bool = True,
    ) -> dict[str, Series[Price]]:
        """Return labeled level series ready for chart overlays."""
        selected = self.levels if side is None else tuple(level for level in self.levels if level.side == side)
        output: dict[str, Series[Price]] = {}
        for level in selected:
            if not include_inactive and not any(level.active_mask):
                continue
            label = f"{level.side.title()} Fib {level.ratio} · {level.level_id} · {level.cluster_id}"
            output[label] = self.series_for(level, state=state)
        return output


def _context_from_input(data: SeriesContext | OHLCV | Dataset | DatasetView) -> SeriesContext:
    if isinstance(data, SeriesContext):
        return data
    if isinstance(data, OHLCV):
        return SeriesContext(
            high=data.to_series("high"),
            low=data.to_series("low"),
            close=data.to_series("close"),
        )
    if isinstance(data, Dataset | DatasetView):
        if len(data.symbols) > 1 or len(data.timeframes) > 1:
            raise ValueError("Select one symbol and timeframe from Dataset before building Fib structure")
        return data.to_context()
    raise TypeError("data must be an OHLCV, SeriesContext, Dataset, or DatasetView")


def _aligned_context(
    data: SeriesContext | OHLCV | Dataset | DatasetView,
) -> tuple[Series[Price], Series[Price], Series[Price]]:
    context = _context_from_input(data)
    if not all(name in context.available_series for name in ("high", "low", "close")):
        raise ValueError("fib_structure requires high, low, and close series")
    high, low, close = context.high, context.low, context.close
    for name, series in (("low", low), ("close", close)):
        if (
            series.symbol != high.symbol
            or series.timeframe != high.timeframe
            or series.timestamps != high.timestamps
        ):
            raise ValueError(f"high and {name} series must align by symbol, timeframe, and timestamp")
    if not high.timestamps:
        raise ValueError("fib_structure requires at least one bar")
    for name, series in (("high", high), ("low", low), ("close", close)):
        if series.availability_mask is not None and not all(series.availability_mask):
            raise ValueError(f"{name} series contains unavailable values")
        if any(not math.isfinite(float(value)) for value in series.values):
            raise ValueError(f"{name} series must contain finite values")
    return high, low, close


def fib_structure(
    data: SeriesContext | OHLCV | Dataset | DatasetView,
    *,
    left: int = 2,
    right: int = 2,
    ratio: float | Decimal = 0.618,
    atr_period: int = 14,
    min_extension_atr: float = 0.5,
    anchor_break_atr: float = 1.0,
    touch_tolerance_atr: float = 0.1,
    break_buffer_atr: float = 0.25,
    rejection_atr: float = 0.5,
    rejection_window: int = 8,
    cluster_tolerance_atr: float = 0.25,
    allow_equal_extremes: bool = False,
) -> FibStructureResult:
    """Build two-sided Fib levels from Rust-confirmed swing pivots.

    Bullish epochs start at a confirmed swing low and add levels as higher
    highs extend. Bearish epochs start at a confirmed swing high and add
    levels as lower lows extend. ATR-buffered anchor breaks retire each epoch.

    ``data`` may be OHLCV, a SeriesContext, a single-market Dataset, or a
    filtered DatasetView. Each level is available only after pivot
    confirmation, carries lifecycle masks, and can be materialized as a normal
    TA Series with ``result.series_for(level)``.
    """
    integer_params = (left, right, atr_period, rejection_window)
    if any(not isinstance(value, int) or isinstance(value, bool) for value in integer_params):
        raise ValueError("left, right, atr_period, and rejection_window must be integers")
    if left < 1 or right < 1 or atr_period < 1:
        raise ValueError("left, right, and atr_period must be positive")
    if rejection_window < 0:
        raise ValueError("rejection_window must be nonnegative")

    ratio_decimal = ratio if isinstance(ratio, Decimal) else Decimal(str(ratio))
    numeric_params = (
        float(ratio_decimal),
        min_extension_atr,
        anchor_break_atr,
        touch_tolerance_atr,
        break_buffer_atr,
        rejection_atr,
        cluster_tolerance_atr,
    )
    if not all(math.isfinite(value) for value in numeric_params):
        raise ValueError("ratio and ATR parameters must be finite")
    if not 0 < ratio_decimal < 1:
        raise ValueError("ratio must be between 0 and 1")
    if min_extension_atr < 0 or anchor_break_atr <= 0:
        raise ValueError("min_extension_atr must be nonnegative and anchor_break_atr must be positive")
    if min(touch_tolerance_atr, break_buffer_atr, rejection_atr, cluster_tolerance_atr) < 0:
        raise ValueError("level tolerances and rejection_atr must be nonnegative")

    high, low, close = _aligned_context(data)
    try:
        import ta_py
    except ImportError as exc:  # pragma: no cover - runtime packaging error
        raise ImportError("ta_py is required to compute fib_structure") from exc

    rust_fib_structure = ta_py.fib_structure_raw  # type: ignore[attr-defined]
    raw_levels: list[dict[str, Any]] = rust_fib_structure(
        [float(value) for value in high.values],
        [float(value) for value in low.values],
        [float(value) for value in close.values],
        left,
        right,
        float(ratio_decimal),
        atr_period,
        min_extension_atr,
        anchor_break_atr,
        touch_tolerance_atr,
        break_buffer_atr,
        rejection_atr,
        rejection_window,
        cluster_tolerance_atr,
        allow_equal_extremes,
    )

    levels = []
    for raw in raw_levels:
        side: FibSide = "long" if raw["side"] == "long" else "short"
        anchor_index = raw["anchor_index"]
        extension_index = raw["extension_index"]
        levels.append(
            FibStructureLevel(
                level_id=f"{side}-e{raw['epoch']}-l{raw['level_number']}",
                side=side,
                epoch=raw["epoch"],
                cluster_id=f"{side}-cluster-{raw['cluster_id']}",
                confluence_count_at_creation=raw["confluence_count_at_creation"],
                ratio=ratio_decimal,
                price=Decimal(str(raw["price"])),
                anchor_price=low.values[anchor_index] if side == "long" else high.values[anchor_index],
                anchor_timestamp=high.timestamps[anchor_index],
                extension_price=high.values[extension_index] if side == "long" else low.values[extension_index],
                extension_timestamp=high.timestamps[extension_index],
                available_at=high.timestamps[raw["available_index"]],
                available_index=raw["available_index"],
                bars_count=len(high),
                strength_at_creation_atr=raw["strength_at_creation_atr"],
                first_touch_index=raw["first_touch_index"],
                broken_index=raw["broken_index"],
                retired_index=raw["retired_index"],
                rejected_index=raw["rejected_index"],
                tested_before_available=raw["tested_before_available"],
            )
        )

    return FibStructureResult(
        timestamps=high.timestamps,
        symbol=high.symbol,
        timeframe=high.timeframe,
        levels=tuple(levels),
    )


__all__ = ["FibStructureLevel", "FibStructureResult", "fib_structure"]
