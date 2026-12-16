//! A canvas of dots, eight to a character cell, for slanted lines and smooth
//! movement. Characters such as labels can be laid on top.

use crate::ui::{span, Line, TEXT};

#[derive(Clone, Copy)]
struct Cell {
    dots: u8,
    /// The most important thing drawn into the cell decides its color.
    rank: u8,
    style: &'static str,
    text: Option<char>,
}

pub struct Dots {
    pub columns: usize,
    pub rows: usize,
    cells: Vec<Cell>,
}

impl Dots {
    pub fn new(columns: usize, rows: usize) -> Self {
        let empty = Cell {
            dots: 0,
            rank: 0,
            style: TEXT,
            text: None,
        };
        Dots {
            columns,
            rows,
            cells: vec![empty; columns * rows],
        }
    }

    pub fn set(&mut self, x: f64, y: f64, style: &'static str, rank: u8) {
        if x < 0.0 || y < 0.0 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        if x >= self.columns * 2 || y >= self.rows * 4 {
            return;
        }
        // The order in which Unicode numbers the braille dots.
        const BITS: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
        let cell = &mut self.cells[y / 4 * self.columns + x / 2];
        cell.dots |= BITS[x % 2][y % 4];
        if rank >= cell.rank {
            (cell.rank, cell.style) = (rank, style);
        }
    }

    pub fn line(&mut self, from: (f64, f64), to: (f64, f64), style: &'static str, rank: u8) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0);
        for i in 0..=steps as usize {
            let at = i as f64 / steps;
            self.set(from.0 + dx * at, from.1 + dy * at, style, rank);
        }
    }

    /// Writes characters into cells, over whatever dots are there.
    pub fn text(&mut self, column: usize, row: usize, text: &str, style: &'static str) {
        if row >= self.rows {
            return;
        }
        for (i, c) in text.chars().enumerate() {
            if column + i < self.columns {
                let cell = &mut self.cells[row * self.columns + column + i];
                (cell.text, cell.style, cell.rank) = (Some(c), style, u8::MAX);
            }
        }
    }

    pub fn lines(&self) -> Vec<Line> {
        self.cells
            .chunks(self.columns.max(1))
            .map(|row| {
                let mut line = Line::new();
                for cell in row {
                    let c = cell.text.unwrap_or(match cell.dots {
                        0 => ' ',
                        dots => char::from_u32(0x2800 + dots as u32).unwrap_or(' '),
                    });
                    let style = if c == ' ' { TEXT } else { cell.style };
                    match line.last_mut() {
                        Some((last, text)) if *last == style => text.push(c),
                        _ => line.push(span(style, c.to_string())),
                    }
                }
                line
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::paint;

    #[test]
    fn draws_braille() {
        let mut dots = Dots::new(3, 1);
        dots.line((0.0, 0.0), (0.0, 3.0), TEXT, 1);
        dots.set(3.0, 3.0, TEXT, 1);
        dots.set(99.0, -1.0, TEXT, 1);
        dots.text(2, 0, "x", TEXT);
        assert_eq!(paint(&dots.lines()[0], false), "⡇⢀x");
    }
}
