//! Stateful, two-sided Fibonacci structure analysis.

use crate::indicators::trend::swing_points_raw;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FibSide {
    Long,
    Short,
}

impl FibSide {
    fn index(self) -> usize {
        match self {
            Self::Long => 0,
            Self::Short => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FibStructureLevel {
    pub side: FibSide,
    pub epoch: usize,
    pub level_number: usize,
    pub cluster_id: usize,
    pub confluence_count_at_creation: usize,
    pub ratio: f64,
    pub price: f64,
    pub anchor_price: f64,
    pub anchor_index: usize,
    pub extension_price: f64,
    pub extension_index: usize,
    pub available_index: usize,
    pub strength_at_creation_atr: f64,
    pub first_touch_index: Option<usize>,
    pub broken_index: Option<usize>,
    pub retired_index: Option<usize>,
    pub rejected_index: Option<usize>,
    pub tested_before_available: bool,
}

#[derive(Debug, Clone, Copy)]
struct Pivot {
    index: usize,
    price: f64,
}

#[derive(Debug, Clone)]
struct Epoch {
    number: usize,
    anchor_index: usize,
    anchor_price: f64,
    last_extension_price: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct LifecycleParams {
    touch_tolerance_atr: f64,
    break_buffer_atr: f64,
    rejection_atr: f64,
    rejection_window: usize,
    cluster_tolerance_atr: f64,
}

/// Build long and short retracement levels from confirmed pivot structure.
#[allow(clippy::too_many_arguments)]
pub fn fib_structure(
    high: &[f64],
    low: &[f64],
    close: &[f64],
    left: usize,
    right: usize,
    ratio: f64,
    atr_period: usize,
    min_extension_atr: f64,
    anchor_break_atr: f64,
    touch_tolerance_atr: f64,
    break_buffer_atr: f64,
    rejection_atr: f64,
    rejection_window: usize,
    cluster_tolerance_atr: f64,
    allow_equal_extremes: bool,
) -> Result<Vec<FibStructureLevel>, &'static str> {
    validate_inputs(
        high,
        low,
        close,
        left,
        right,
        ratio,
        atr_period,
        min_extension_atr,
        anchor_break_atr,
        touch_tolerance_atr,
        break_buffer_atr,
        rejection_atr,
        cluster_tolerance_atr,
    )?;

    let length = high.len();
    let atrs = rolling_atr(high, low, close, atr_period);
    let (high_confirmations, low_confirmations) =
        swing_points_raw(high, low, left, right, allow_equal_extremes);
    let mut epochs: [Option<Epoch>; 2] = [None, None];
    let mut epoch_levels: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    let mut epoch_counts = [0_usize; 2];
    let mut level_counts = [0_usize; 2];
    let mut restart_after: [Option<usize>; 2] = [None, None];
    let mut levels = Vec::new();

    for index in 0..length {
        if epochs[0]
            .as_ref()
            .is_some_and(|epoch| close[index] < epoch.anchor_price - anchor_break_atr * atrs[index])
        {
            retire_epoch(
                0,
                index,
                &mut epochs,
                &mut epoch_levels,
                &mut levels,
                &mut restart_after,
            );
        }
        if epochs[1]
            .as_ref()
            .is_some_and(|epoch| close[index] > epoch.anchor_price + anchor_break_atr * atrs[index])
        {
            retire_epoch(
                1,
                index,
                &mut epochs,
                &mut epoch_levels,
                &mut levels,
                &mut restart_after,
            );
        }

        // The swing kernel flags pivots at confirmation time. Subtract right
        // to recover the candle where each extreme occurred.
        if high_confirmations[index] {
            let pivot = Pivot {
                index: index - right,
                price: high[index - right],
            };

            if let Some(epoch) = epochs[0].as_mut() {
                if pivot.index > epoch.anchor_index {
                    if let Some(level) = create_level(
                        FibSide::Long,
                        epoch,
                        pivot,
                        index,
                        ratio,
                        atrs[index],
                        min_extension_atr,
                        &mut level_counts[0],
                    ) {
                        let level_index = levels.len();
                        levels.push(level);
                        epoch_levels[0].push(level_index);
                    }
                }
            }

            let short_epoch = epochs[1].as_ref();
            if let Some(epoch) = short_epoch {
                if pivot.price - epoch.anchor_price > anchor_break_atr * atrs[index] {
                    retire_epoch(
                        1,
                        index,
                        &mut epochs,
                        &mut epoch_levels,
                        &mut levels,
                        &mut restart_after,
                    );
                    start_epoch(1, pivot, &mut epochs, &mut epoch_counts, &mut restart_after);
                }
            } else if restart_after[1].is_none_or(|reset| pivot.index >= reset) {
                start_epoch(1, pivot, &mut epochs, &mut epoch_counts, &mut restart_after);
            }
        }

        if low_confirmations[index] {
            let pivot = Pivot {
                index: index - right,
                price: low[index - right],
            };

            if let Some(epoch) = epochs[1].as_mut() {
                if pivot.index > epoch.anchor_index {
                    if let Some(level) = create_level(
                        FibSide::Short,
                        epoch,
                        pivot,
                        index,
                        ratio,
                        atrs[index],
                        min_extension_atr,
                        &mut level_counts[1],
                    ) {
                        let level_index = levels.len();
                        levels.push(level);
                        epoch_levels[1].push(level_index);
                    }
                }
            }

            let long_epoch = epochs[0].as_ref();
            if let Some(epoch) = long_epoch {
                if epoch.anchor_price - pivot.price > anchor_break_atr * atrs[index] {
                    retire_epoch(
                        0,
                        index,
                        &mut epochs,
                        &mut epoch_levels,
                        &mut levels,
                        &mut restart_after,
                    );
                    start_epoch(0, pivot, &mut epochs, &mut epoch_counts, &mut restart_after);
                }
            } else if restart_after[0].is_none_or(|reset| pivot.index >= reset) {
                start_epoch(0, pivot, &mut epochs, &mut epoch_counts, &mut restart_after);
            }
        }
    }

    track_lifecycle(
        &mut levels,
        high,
        low,
        close,
        &atrs,
        LifecycleParams {
            touch_tolerance_atr,
            break_buffer_atr,
            rejection_atr,
            rejection_window,
            cluster_tolerance_atr,
        },
    );
    Ok(levels)
}

#[allow(clippy::too_many_arguments)]
fn validate_inputs(
    high: &[f64],
    low: &[f64],
    close: &[f64],
    left: usize,
    right: usize,
    ratio: f64,
    atr_period: usize,
    min_extension_atr: f64,
    anchor_break_atr: f64,
    touch_tolerance_atr: f64,
    break_buffer_atr: f64,
    rejection_atr: f64,
    cluster_tolerance_atr: f64,
) -> Result<(), &'static str> {
    if high.len() != low.len() || high.len() != close.len() {
        return Err("high, low, and close must have equal lengths");
    }
    if left == 0 || right == 0 {
        return Err("left and right must be positive");
    }
    if left.checked_add(right).is_none() {
        return Err("left plus right is too large");
    }
    if atr_period == 0 {
        return Err("atr_period must be positive");
    }
    if !(0.0 < ratio && ratio < 1.0) {
        return Err("ratio must be between zero and one");
    }
    let params = [
        ratio,
        min_extension_atr,
        anchor_break_atr,
        touch_tolerance_atr,
        break_buffer_atr,
        rejection_atr,
        cluster_tolerance_atr,
    ];
    if params.iter().any(|value| !value.is_finite()) {
        return Err("ratio and ATR parameters must be finite");
    }
    if min_extension_atr < 0.0 || anchor_break_atr <= 0.0 {
        return Err("extension threshold must be nonnegative and anchor break must be positive");
    }
    if touch_tolerance_atr < 0.0 || break_buffer_atr < 0.0 || rejection_atr < 0.0 {
        return Err("level tolerances and rejection threshold must be nonnegative");
    }
    if cluster_tolerance_atr < 0.0 {
        return Err("cluster tolerance must be nonnegative");
    }
    if high
        .iter()
        .chain(low)
        .chain(close)
        .any(|value| !value.is_finite())
    {
        return Err("OHLC inputs must be finite");
    }
    if high.iter().zip(low).any(|(high, low)| high < low) {
        return Err("high values must be greater than or equal to low values");
    }
    Ok(())
}

fn rolling_atr(high: &[f64], low: &[f64], close: &[f64], period: usize) -> Vec<f64> {
    let mut true_ranges = Vec::with_capacity(high.len());
    let mut atrs = Vec::with_capacity(high.len());
    for index in 0..high.len() {
        let previous_close = if index == 0 {
            close[index]
        } else {
            close[index - 1]
        };
        true_ranges.push(
            (high[index] - low[index])
                .max((high[index] - previous_close).abs())
                .max((low[index] - previous_close).abs()),
        );
        let start = (index + 1).saturating_sub(period);
        let window = &true_ranges[start..=index];
        atrs.push(window.iter().sum::<f64>() / window.len() as f64);
    }
    atrs
}

fn start_epoch(
    side: usize,
    pivot: Pivot,
    epochs: &mut [Option<Epoch>; 2],
    epoch_counts: &mut [usize; 2],
    restart_after: &mut [Option<usize>; 2],
) {
    epoch_counts[side] += 1;
    epochs[side] = Some(Epoch {
        number: epoch_counts[side],
        anchor_index: pivot.index,
        anchor_price: pivot.price,
        last_extension_price: None,
    });
    restart_after[side] = None;
}

fn retire_epoch(
    side: usize,
    index: usize,
    epochs: &mut [Option<Epoch>; 2],
    epoch_levels: &mut [Vec<usize>; 2],
    levels: &mut [FibStructureLevel],
    restart_after: &mut [Option<usize>; 2],
) {
    if epochs[side].take().is_some() {
        for level_index in epoch_levels[side].drain(..) {
            levels[level_index].retired_index = Some(index);
        }
    }
    restart_after[side] = Some(index);
}

#[allow(clippy::too_many_arguments)]
fn create_level(
    side: FibSide,
    epoch: &mut Epoch,
    pivot: Pivot,
    available_index: usize,
    ratio: f64,
    atr: f64,
    min_extension_atr: f64,
    level_number: &mut usize,
) -> Option<FibStructureLevel> {
    let distance = match side {
        FibSide::Long => pivot.price - epoch.anchor_price,
        FibSide::Short => epoch.anchor_price - pivot.price,
    };
    let threshold = min_extension_atr * atr;
    if distance <= 0.0 || distance < threshold {
        return None;
    }

    if let Some(last_extension) = epoch.last_extension_price {
        let extension = match side {
            FibSide::Long => pivot.price - last_extension,
            FibSide::Short => last_extension - pivot.price,
        };
        if extension <= 0.0 || extension < threshold {
            return None;
        }
    }

    let price = match side {
        FibSide::Long => pivot.price - ratio * distance,
        FibSide::Short => pivot.price + ratio * distance,
    };
    *level_number += 1;
    epoch.last_extension_price = Some(pivot.price);
    Some(FibStructureLevel {
        side,
        epoch: epoch.number,
        level_number: *level_number,
        cluster_id: 0,
        confluence_count_at_creation: 1,
        ratio,
        price,
        anchor_price: epoch.anchor_price,
        anchor_index: epoch.anchor_index,
        extension_price: pivot.price,
        extension_index: pivot.index,
        available_index,
        strength_at_creation_atr: distance / atr.max(1e-12),
        first_touch_index: None,
        broken_index: None,
        retired_index: None,
        rejected_index: None,
        tested_before_available: false,
    })
}

fn touches(price: f64, high: f64, low: f64, tolerance: f64) -> bool {
    low <= price + tolerance && high >= price - tolerance
}

fn update_level(
    level: &mut FibStructureLevel,
    index: usize,
    high: &[f64],
    low: &[f64],
    close: &[f64],
    atrs: &[f64],
    params: LifecycleParams,
) {
    if level.first_touch_index.is_none()
        && touches(
            level.price,
            high[index],
            low[index],
            atrs[index] * params.touch_tolerance_atr,
        )
    {
        level.first_touch_index = Some(index);
    }
    let break_buffer = atrs[index] * params.break_buffer_atr;
    if level.broken_index.is_none() {
        let is_broken = match level.side {
            FibSide::Long => close[index] < level.price - break_buffer,
            FibSide::Short => close[index] > level.price + break_buffer,
        };
        if is_broken {
            level.broken_index = Some(index);
        }
    }
    if level.rejected_index.is_none() {
        if let Some(touch_index) = level.first_touch_index {
            let reaction_start = touch_index.max(level.available_index);
            if (reaction_start..=reaction_start.saturating_add(params.rejection_window))
                .contains(&index)
            {
                let reaction = atrs[index] * params.rejection_atr;
                let rejected = match level.side {
                    FibSide::Long => close[index] >= level.price + reaction,
                    FibSide::Short => close[index] <= level.price - reaction,
                };
                if rejected {
                    level.rejected_index = Some(index);
                }
            }
        }
    }
}

fn initialize_level_history(
    level: &mut FibStructureLevel,
    high: &[f64],
    low: &[f64],
    close: &[f64],
    atrs: &[f64],
    params: LifecycleParams,
) {
    for index in level.extension_index..=level.available_index {
        update_level(level, index, high, low, close, atrs, params);
        if level.broken_index.is_some() {
            break;
        }
    }
    level.tested_before_available = level
        .first_touch_index
        .is_some_and(|touch_index| touch_index <= level.available_index);
}

struct FenwickTree {
    tree: Vec<usize>,
}

impl FenwickTree {
    fn new(size: usize) -> Self {
        Self {
            tree: vec![0; size + 1],
        }
    }

    #[allow(unknown_lints, clippy::manual_isolate_lowest_one)] // Keep compatibility with older Clippy versions.
    fn add(&mut self, index: usize, delta: isize) {
        let mut cursor = index + 1;
        while cursor < self.tree.len() {
            if delta < 0 {
                self.tree[cursor] -= delta.unsigned_abs();
            } else {
                self.tree[cursor] += delta as usize;
            }
            cursor += cursor & cursor.wrapping_neg();
        }
    }

    fn prefix(&self, end: usize) -> usize {
        let mut cursor = end;
        let mut total = 0;
        while cursor > 0 {
            total += self.tree[cursor];
            cursor &= cursor - 1;
        }
        total
    }

    fn total(&self) -> usize {
        self.prefix(self.tree.len() - 1)
    }

    fn find_by_order(&self, order: usize) -> usize {
        let mut remaining = order;
        let mut index = 0;
        let size = self.tree.len() - 1;
        let mut bit = size.next_power_of_two();
        if bit > size {
            bit >>= 1;
        }
        while bit > 0 {
            let candidate = index + bit;
            if candidate < self.tree.len() && self.tree[candidate] < remaining {
                index = candidate;
                remaining -= self.tree[candidate];
            }
            bit >>= 1;
        }
        index
    }
}

fn track_lifecycle(
    levels: &mut [FibStructureLevel],
    high: &[f64],
    low: &[f64],
    close: &[f64],
    atrs: &[f64],
    params: LifecycleParams,
) {
    for level in levels.iter_mut() {
        initialize_level_history(level, high, low, close, atrs, params);
    }

    let mut side_levels: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
    for (level_index, level) in levels.iter().enumerate() {
        side_levels[level.side.index()].push(level_index);
    }
    for indices in &mut side_levels {
        indices.sort_by(|left_index, right_index| {
            levels[*left_index]
                .price
                .total_cmp(&levels[*right_index].price)
                .then_with(|| {
                    levels[*left_index]
                        .available_index
                        .cmp(&levels[*right_index].available_index)
                })
                .then_with(|| {
                    levels[*left_index]
                        .level_number
                        .cmp(&levels[*right_index].level_number)
                })
        });
    }

    let prices: [Vec<f64>; 2] = std::array::from_fn(|side| {
        side_levels[side]
            .iter()
            .map(|level_index| levels[*level_index].price)
            .collect()
    });
    let coordinates: [Vec<usize>; 2] = std::array::from_fn(|side| {
        let mut coordinates = vec![0; levels.len()];
        for (coordinate, level_index) in side_levels[side].iter().enumerate() {
            coordinates[*level_index] = coordinate;
        }
        coordinates
    });
    let mut valid_trees = [
        FenwickTree::new(side_levels[0].len()),
        FenwickTree::new(side_levels[1].len()),
    ];
    let mut untouched_trees = [
        FenwickTree::new(side_levels[0].len()),
        FenwickTree::new(side_levels[1].len()),
    ];
    let mut valid = [
        vec![false; side_levels[0].len()],
        vec![false; side_levels[1].len()],
    ];
    let mut untouched = [
        vec![false; side_levels[0].len()],
        vec![false; side_levels[1].len()],
    ];
    let mut available_at = vec![Vec::new(); high.len()];
    let mut retiring_at = vec![Vec::new(); high.len()];
    for (level_index, level) in levels.iter().enumerate() {
        available_at[level.available_index].push(level_index);
        if let Some(retired_index) = level.retired_index {
            retiring_at[retired_index].push(level_index);
        }
    }
    let mut cluster_counts = [0_usize; 2];
    let mut pending_reactions = Vec::new();

    for index in 0..high.len() {
        let mut newly_touched = Vec::new();
        for side in 0..2 {
            let left_price = low[index] - atrs[index] * params.touch_tolerance_atr;
            let right_price = high[index] + atrs[index] * params.touch_tolerance_atr;
            let left = prices[side].partition_point(|price| *price < left_price);
            let right = prices[side].partition_point(|price| *price <= right_price);
            while untouched_trees[side].prefix(right) > untouched_trees[side].prefix(left) {
                let rank = untouched_trees[side].prefix(left) + 1;
                let coordinate = untouched_trees[side].find_by_order(rank);
                let level_index = side_levels[side][coordinate];
                untouched_trees[side].add(coordinate, -1);
                untouched[side][coordinate] = false;
                levels[level_index].first_touch_index = Some(index);
                newly_touched.push(level_index);
            }
        }

        for side in 0..2 {
            if side == FibSide::Long.index() {
                let boundary = close[index] + atrs[index] * params.break_buffer_atr;
                let first_broken = prices[side].partition_point(|price| *price <= boundary);
                let first_rank = valid_trees[side].prefix(first_broken);
                while valid_trees[side].total() > first_rank {
                    let coordinate = valid_trees[side].find_by_order(first_rank + 1);
                    let level_index = side_levels[side][coordinate];
                    valid_trees[side].add(coordinate, -1);
                    valid[side][coordinate] = false;
                    if untouched[side][coordinate] {
                        untouched_trees[side].add(coordinate, -1);
                        untouched[side][coordinate] = false;
                    }
                    levels[level_index].broken_index = Some(index);
                }
            } else {
                let boundary = close[index] - atrs[index] * params.break_buffer_atr;
                let first_not_broken = prices[side].partition_point(|price| *price < boundary);
                while valid_trees[side].prefix(first_not_broken) > 0 {
                    let coordinate = valid_trees[side].find_by_order(1);
                    let level_index = side_levels[side][coordinate];
                    valid_trees[side].add(coordinate, -1);
                    valid[side][coordinate] = false;
                    if untouched[side][coordinate] {
                        untouched_trees[side].add(coordinate, -1);
                        untouched[side][coordinate] = false;
                    }
                    levels[level_index].broken_index = Some(index);
                }
            }
        }

        pending_reactions.extend(newly_touched);
        let mut remaining_reactions = Vec::new();
        for level_index in pending_reactions.drain(..) {
            let level = &mut levels[level_index];
            let touch_index = level.first_touch_index.unwrap_or(index);
            let reaction_start = touch_index.max(level.available_index);
            let reaction_end = reaction_start.saturating_add(params.rejection_window);
            if index > reaction_end {
                continue;
            }
            if level.rejected_index.is_none() {
                let reaction = atrs[index] * params.rejection_atr;
                let rejected = match level.side {
                    FibSide::Long => close[index] >= level.price + reaction,
                    FibSide::Short => close[index] <= level.price - reaction,
                };
                if rejected {
                    level.rejected_index = Some(index);
                    continue;
                }
            }
            if level.broken_index.is_none()
                && level
                    .retired_index
                    .is_none_or(|retired_index| retired_index > index)
            {
                remaining_reactions.push(level_index);
            }
        }
        pending_reactions = remaining_reactions;

        for level_index in &retiring_at[index] {
            let level = &levels[*level_index];
            let side = level.side.index();
            let coordinate = coordinates[side][*level_index];
            if valid[side][coordinate] {
                valid_trees[side].add(coordinate, -1);
                valid[side][coordinate] = false;
            }
            if untouched[side][coordinate] {
                untouched_trees[side].add(coordinate, -1);
                untouched[side][coordinate] = false;
            }
        }

        for level_index in &available_at[index] {
            let side = levels[*level_index].side.index();
            let coordinate = coordinates[side][*level_index];
            if levels[*level_index].cluster_id == 0 {
                let tolerance = params.cluster_tolerance_atr * atrs[index];
                let price = levels[*level_index].price;
                let left = prices[side].partition_point(|candidate| *candidate < price - tolerance);
                let right =
                    prices[side].partition_point(|candidate| *candidate <= price + tolerance);
                let prior_count = valid_trees[side].prefix(right) - valid_trees[side].prefix(left);
                if prior_count > 0 {
                    let first_rank = valid_trees[side].prefix(left) + 1;
                    let nearest_index = (first_rank..first_rank + prior_count)
                        .map(|rank| side_levels[side][valid_trees[side].find_by_order(rank)])
                        .min_by(|left_index, right_index| {
                            (levels[*left_index].price - price)
                                .abs()
                                .total_cmp(&(levels[*right_index].price - price).abs())
                        })
                        .expect("positive prior count has a nearest level");
                    let cluster_id = levels[nearest_index].cluster_id;
                    let confluence_count = (first_rank..first_rank + prior_count)
                        .map(|rank| side_levels[side][valid_trees[side].find_by_order(rank)])
                        .filter(|candidate_index| levels[*candidate_index].cluster_id == cluster_id)
                        .count()
                        + 1;
                    levels[*level_index].cluster_id = cluster_id;
                    levels[*level_index].confluence_count_at_creation = confluence_count;
                } else {
                    cluster_counts[side] += 1;
                    levels[*level_index].cluster_id = cluster_counts[side];
                    levels[*level_index].confluence_count_at_creation = 1;
                }
            }

            let level = &levels[*level_index];
            if level
                .broken_index
                .is_some_and(|broken_index| broken_index <= index)
                || level
                    .retired_index
                    .is_some_and(|retired_index| retired_index <= index)
            {
                continue;
            }

            valid_trees[side].add(coordinate, 1);
            valid[side][coordinate] = true;
            if levels[*level_index].first_touch_index.is_none() {
                untouched_trees[side].add(coordinate, 1);
                untouched[side][coordinate] = true;
            } else if levels[*level_index].rejected_index.is_none() {
                pending_reactions.push(*level_index);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FenwickTree;

    #[test]
    fn fenwick_tree_finds_single_and_sparse_coordinates() {
        let mut single = FenwickTree::new(1);
        single.add(0, 1);
        assert_eq!(single.find_by_order(1), 0);

        let mut sparse = FenwickTree::new(5);
        sparse.add(1, 1);
        sparse.add(4, 1);
        assert_eq!(sparse.find_by_order(1), 1);
        assert_eq!(sparse.find_by_order(2), 4);
        sparse.add(1, -1);
        assert_eq!(sparse.find_by_order(1), 4);
    }
}
