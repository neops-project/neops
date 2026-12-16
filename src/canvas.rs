//! A grid of characters for free-form drawings such as graphs.

use crate::ui::{span, Line, TEXT};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub fn contains(&self, x: usize, y: usize) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn center(&self) -> (f64, f64) {
        (
            self.x as f64 + self.w as f64 / 2.0,
            self.y as f64 + self.h as f64 / 2.0,
        )
    }
}

// Directions in which a line leaves a cell.
const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;

fn junction(directions: u8) -> char {
    match directions {
        d if d == UP | DOWN || d == UP || d == DOWN => '│',
        d if d == DOWN | RIGHT => '╭',
        d if d == DOWN | LEFT => '╮',
        d if d == UP | RIGHT => '╰',
        d if d == UP | LEFT => '╯',
        d if d == UP | DOWN | RIGHT => '├',
        d if d == UP | DOWN | LEFT => '┤',
        d if d == LEFT | RIGHT | DOWN => '┬',
        d if d == LEFT | RIGHT | UP => '┴',
        d if d == UP | DOWN | LEFT | RIGHT => '┼',
        _ => '─',
    }
}

pub struct Canvas {
    width: usize,
    height: usize,
    cells: Vec<(char, &'static str)>,
    links: Vec<u8>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Canvas {
            width,
            height,
            cells: vec![(' ', TEXT); width * height],
            links: vec![0; width * height],
        }
    }

    /// Writes one character; anything outside the canvas is ignored.
    pub fn put(&mut self, x: usize, y: usize, c: char, style: &'static str) {
        if x < self.width && y < self.height {
            self.cells[y * self.width + x] = (c, style);
        }
    }

    pub fn text(&mut self, x: usize, y: usize, text: &str, style: &'static str) {
        for (i, c) in text.chars().enumerate() {
            self.put(x + i, y, c, style);
        }
    }

    pub fn line(&mut self, x: usize, y: usize, line: &[(&'static str, String)]) {
        let mut at = x;
        for (style, text) in line {
            self.text(at, y, text, style);
            at += text.chars().count();
        }
    }

    pub fn fill(&mut self, area: Rect, style: &'static str) {
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                self.put(x, y, ' ', style);
            }
        }
    }

    /// Draws a border, with double lines to mark a selection.
    pub fn frame(&mut self, area: Rect, style: &'static str, double: bool) {
        if area.w < 2 || area.h < 2 {
            return;
        }
        let [top_left, top_right, bottom_left, bottom_right, across, down] = if double {
            ['╔', '╗', '╚', '╝', '═', '║']
        } else {
            ['╭', '╮', '╰', '╯', '─', '│']
        };
        let (right, bottom) = (area.x + area.w - 1, area.y + area.h - 1);
        for x in area.x + 1..right {
            self.put(x, area.y, across, style);
            self.put(x, bottom, across, style);
        }
        for y in area.y + 1..bottom {
            self.put(area.x, y, down, style);
            self.put(right, y, down, style);
        }
        self.put(area.x, area.y, top_left, style);
        self.put(right, area.y, top_right, style);
        self.put(area.x, bottom, bottom_left, style);
        self.put(right, bottom, bottom_right, style);
    }

    fn connect(&mut self, x: usize, y: usize, direction: u8, style: &'static str) {
        if x < self.width && y < self.height {
            let i = y * self.width + x;
            self.links[i] |= direction;
            self.cells[i] = (junction(self.links[i]), style);
        }
    }

    /// A horizontal connection; where lines meet they are joined.
    pub fn across(&mut self, from: usize, to: usize, y: usize, style: &'static str) {
        for x in from..to {
            self.connect(x, y, RIGHT, style);
            self.connect(x + 1, y, LEFT, style);
        }
    }

    /// A vertical connection.
    pub fn down(&mut self, x: usize, from: usize, to: usize, style: &'static str) {
        for y in from..to {
            self.connect(x, y, DOWN, style);
            self.connect(x, y + 1, UP, style);
        }
    }

    /// Turns the grid into lines, merging neighbours of the same style.
    pub fn lines(&self) -> Vec<Line> {
        self.cells
            .chunks(self.width.max(1))
            .map(|row| {
                let mut line = Line::new();
                for &(c, style) in row {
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
    fn joins_connections() {
        let mut canvas = Canvas::new(5, 3);
        canvas.across(0, 2, 1, TEXT);
        canvas.down(2, 0, 2, TEXT);
        canvas.across(2, 4, 0, TEXT);
        canvas.across(2, 4, 2, TEXT);
        let drawn: Vec<String> = canvas.lines().iter().map(|l| paint(l, false)).collect();
        assert_eq!(drawn, ["  ╭──", "──┤  ", "  ╰──"]);
    }

    #[test]
    fn ignores_what_is_outside() {
        let mut canvas = Canvas::new(3, 1);
        canvas.text(1, 0, "abcdef", TEXT);
        canvas.text(0, 5, "x", TEXT);
        assert_eq!(paint(&canvas.lines()[0], false), " ab");
    }
}
