//! A treemap: every program is a rectangle as large as its share.

use std::collections::HashMap;

use crate::canvas::{Canvas, Rect};
use crate::display::{format_memory, program_name};
use crate::process::Process;
use crate::ui::*;

/// Programs beyond this many are collected in one tile.
const TILES: usize = 24;
const MIN_WIDTH: usize = 8;
const MIN_HEIGHT: usize = 3;
pub const OTHERS: &str = "others";

/// White text on muted backgrounds.
const COLORS: [&str; 8] = [
    "38;5;255;48;5;24",
    "38;5;255;48;5;60",
    "38;5;255;48;5;30",
    "38;5;255;48;5;96",
    "38;5;255;48;5;66",
    "38;5;255;48;5;94",
    "38;5;255;48;5;23",
    "38;5;255;48;5;54",
];
const SELECTED: &str = "1;38;5;16;48;5;222";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measure {
    Memory,
    Cpu,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub name: String,
    pub count: usize,
    pub value: f64,
}

/// Adds up the processes of each program, largest first.
pub fn programs(processes: &[Process], measure: Measure) -> Vec<Item> {
    let mut sums: HashMap<String, (usize, f64)> = HashMap::new();
    for p in processes {
        let value = match measure {
            Measure::Memory => p.rss_kib as f64,
            Measure::Cpu => p.cpu_percent,
        };
        if value > 0.0 {
            let sum = sums.entry(program_name(&p.command)).or_default();
            sum.0 += 1;
            sum.1 += value;
        }
    }
    let mut items: Vec<Item> = sums
        .into_iter()
        .map(|(name, (count, value))| Item { name, count, value })
        .collect();
    items.sort_by(|a, b| {
        b.value
            .total_cmp(&a.value)
            .then_with(|| a.name.cmp(&b.name))
    });
    if items.len() > TILES {
        let rest = items.split_off(TILES - 1);
        items.push(Item {
            name: OTHERS.to_string(),
            count: rest.iter().map(|i| i.count).sum(),
            value: rest.iter().map(|i| i.value).sum(),
        });
    }
    items
}

/// Divides `area` among the items by splitting both in two halves of about the
/// same weight, again and again. Returns the index of each placed item.
pub fn layout(items: &[Item], area: Rect) -> Vec<(usize, Rect)> {
    let mut tiles = Vec::new();
    split(items, 0, area, &mut tiles);
    tiles
}

fn split(items: &[Item], first: usize, area: Rect, tiles: &mut Vec<(usize, Rect)>) {
    if items.is_empty() {
        return;
    }
    let side_by_side = area.w >= 2 * MIN_WIDTH;
    let stacked = area.h >= 2 * MIN_HEIGHT;
    // With no room left to split, the largest item takes the rest.
    if items.len() == 1 || !(side_by_side || stacked) {
        tiles.push((first, area));
        return;
    }

    let total: f64 = items.iter().map(|i| i.value).sum();
    let (mut middle, mut sum) = (0, 0.0);
    while middle < items.len() - 1 && (middle == 0 || sum + items[middle].value / 2.0 < total / 2.0)
    {
        sum += items[middle].value;
        middle += 1;
    }
    let share = if total > 0.0 { sum / total } else { 0.5 };

    // Cut the longer side; a character cell is about twice as high as wide.
    let (near, far) = if side_by_side && (!stacked || area.w as f64 > area.h as f64 * 2.2) {
        let w = ((area.w as f64 * share).round() as usize).clamp(MIN_WIDTH, area.w - MIN_WIDTH);
        (
            Rect { w, ..area },
            Rect {
                x: area.x + w,
                w: area.w - w,
                ..area
            },
        )
    } else {
        let h = ((area.h as f64 * share).round() as usize).clamp(MIN_HEIGHT, area.h - MIN_HEIGHT);
        (
            Rect { h, ..area },
            Rect {
                y: area.y + h,
                h: area.h - h,
                ..area
            },
        )
    };
    split(&items[..middle], first, near, tiles);
    split(&items[middle..], first + middle, far, tiles);
}

/// The tile next to `from` in a direction given as (x, y).
pub fn neighbour(tiles: &[(usize, Rect)], from: usize, (dx, dy): (f64, f64)) -> usize {
    let Some((_, start)) = tiles.iter().find(|(i, _)| *i == from) else {
        return 0;
    };
    let (x, y) = start.center();
    tiles
        .iter()
        .filter_map(|&(i, area)| {
            let (cx, cy) = area.center();
            // Rows count double, as cells are higher than wide.
            let (rx, ry) = (cx - x, (cy - y) * 2.0);
            let ahead = rx * dx + ry * dy;
            let aside = (rx * dy - ry * dx).abs();
            (ahead > 0.5).then_some((i, ahead + 2.0 * aside))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(from, |(i, _)| i)
}

pub fn value_label(value: f64, measure: Measure) -> String {
    match measure {
        Measure::Memory => format_memory(value as u64),
        Measure::Cpu => format!("{value:.1}% CPU"),
    }
}

pub struct Drawing {
    pub lines: Vec<Line>,
    /// The rectangle of each shown item, by its index.
    pub tiles: Vec<(usize, Rect)>,
}

pub fn render(
    items: &[Item],
    selected: usize,
    measure: Measure,
    columns: usize,
    rows: usize,
) -> Drawing {
    let height = rows.saturating_sub(2);
    let total: f64 = items.iter().map(|i| i.value).sum();
    let mut canvas = Canvas::new(columns, height);
    let area = Rect {
        x: 0,
        y: 0,
        w: columns,
        h: height,
    };
    let tiles = if columns >= MIN_WIDTH && height >= MIN_HEIGHT {
        layout(items, area)
    } else {
        Vec::new()
    };

    for &(index, tile) in &tiles {
        let item = &items[index];
        let marked = index == selected;
        let style = if marked {
            SELECTED
        } else {
            COLORS[index % COLORS.len()]
        };
        canvas.fill(tile, style);
        canvas.frame(tile, style, marked);
        let room = tile.w.saturating_sub(4);
        let count = if item.count > 1 {
            format!(" ×{}", item.count)
        } else {
            String::new()
        };
        let labels = [
            narrow(&item.name) + &count,
            value_label(item.value, measure),
            format!("{:.1}% of total", item.value / total.max(1.0) * 100.0),
        ];
        for (row, label) in labels.iter().take(tile.h.saturating_sub(2)).enumerate() {
            canvas.text(tile.x + 2, tile.y + 1 + row, &truncate(label, room), style);
        }
    }

    let what = match measure {
        Measure::Memory => "resident memory",
        Measure::Cpu => "CPU usage",
    };
    let title = vec![
        span(TITLE, "  Treemap "),
        span(TEXT, format!("of {what} by program")),
        span(MUTED, format!("  total {}", value_label(total, measure))),
    ];
    let mut lines = vec![title];
    lines.extend(canvas.lines());
    lines.push(vec![span(
        FAINT,
        "  arrows select   enter shows its processes   m memory   c CPU",
    )]);
    let tiles = tiles
        .into_iter()
        .map(|(i, mut area)| {
            area.y += 1;
            (i, area)
        })
        .collect();
    Drawing { lines, tiles }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(values: &[f64]) -> Vec<Item> {
        values
            .iter()
            .enumerate()
            .map(|(i, &value)| Item {
                name: format!("p{i}"),
                count: 1,
                value,
            })
            .collect()
    }

    #[test]
    fn tiles_cover_the_area_without_overlap() {
        let area = Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 30,
        };
        let tiles = layout(&items(&[50.0, 20.0, 10.0, 10.0, 5.0, 5.0]), area);
        assert_eq!(tiles.len(), 6);
        for y in 0..area.h {
            for x in 0..area.w {
                let covering = tiles.iter().filter(|(_, t)| t.contains(x, y)).count();
                assert_eq!(covering, 1, "cell {x},{y}");
            }
        }
        // The first item has half of the weight and about half of the cells.
        let first = tiles[0].1.w * tiles[0].1.h;
        assert!((1350..=1650).contains(&first), "{first}");
    }

    #[test]
    fn moves_between_tiles() {
        let tiles = [
            (
                0,
                Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 10,
                },
            ),
            (
                1,
                Rect {
                    x: 10,
                    y: 0,
                    w: 10,
                    h: 10,
                },
            ),
        ];
        assert_eq!(neighbour(&tiles, 0, (1.0, 0.0)), 1);
        assert_eq!(neighbour(&tiles, 1, (-1.0, 0.0)), 0);
        assert_eq!(neighbour(&tiles, 1, (1.0, 0.0)), 1);
    }
}
