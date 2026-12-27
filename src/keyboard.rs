//! The keyboard on screen. Search, the Wi-Fi password and the terminal use it.
use crate::{app::Key, motion::Spring};

pub struct Keyboard {
    pub rows: Vec<Vec<String>>,
    /// Where the keys of each row begin and the last one ends, from 0 to 1.
    edges: Vec<Vec<f64>>,
    pub row: usize,
    pub col: usize,
    /// Up and Down aim here, so that the way back over a wide key is the same.
    aim: f64,
    /// The highlight: its row, and its left and right edge as parts of the width.
    pub mark: [Spring; 3],
}
impl Keyboard {
    pub fn new(letters: &[&str], last: &[&str]) -> Self {
        let mut board = Self {
            rows: vec![],
            edges: vec![],
            row: 0,
            col: 0,
            aim: 0.,
            mark: [Spring::default(); 3],
        };
        board.fill(letters, last);
        board.pick(0, 0);
        board.mark = board.goal().map(Spring::new);
        board
    }
    /// Change the keys and keep the place. All keys of a row are equally wide.
    pub fn fill(&mut self, letters: &[&str], last: &[&str]) {
        let mut rows: Vec<Vec<_>> = letters
            .iter()
            .map(|s| s.chars().map(|c| (c.to_string(), 1.)).collect())
            .collect();
        rows.push(last.iter().map(|s| (s.to_string(), 1.)).collect());
        self.shape(rows);
    }
    /// The same with a width for each key.
    pub fn shape(&mut self, rows: Vec<Vec<(String, f64)>>) {
        let edges = |row: &Vec<(String, f64)>| {
            let all: f64 = row.iter().map(|(_, wide)| wide).sum();
            let mut at = 0.;
            let ends = row.iter().map(|(_, wide)| {
                at += wide / all;
                at
            });
            [0.].into_iter().chain(ends).collect()
        };
        self.edges = rows.iter().map(edges).collect();
        let names = |row: Vec<(String, f64)>| row.into_iter().map(|(name, _)| name).collect();
        self.rows = rows.into_iter().map(names).collect();
    }
    pub fn key(&self) -> &str {
        &self.rows[self.row][self.col]
    }
    /// The left and right edge of a key as parts of the width.
    pub fn span(&self, row: usize, col: usize) -> (f64, f64) {
        (self.edges[row][col], self.edges[row][col + 1])
    }
    /// Returns false at the right edge, where another part of the screen may follow.
    pub fn go(&mut self, key: Key) -> bool {
        let (rows, n) = (self.rows.len(), self.rows[self.row].len());
        let col = match key {
            Key::Up | Key::Down => {
                // Go to the key that is straight above or below.
                self.row = (self.row + if key == Key::Up { rows - 1 } else { 1 }) % rows;
                let ends = &self.edges[self.row][1..];
                let there = ends.iter().position(|end| *end > self.aim);
                self.col = there.unwrap_or(ends.len() - 1);
                return true;
            }
            Key::Left => (self.col + n - 1) % n,
            _ if self.col + 1 == n => return false,
            _ => self.col + 1,
        };
        self.pick(self.row, col)
    }
    pub fn pick(&mut self, row: usize, col: usize) -> bool {
        let there = self.rows.get(row).is_some_and(|r| col < r.len());
        if there {
            (self.row, self.col) = (row, col);
            let (from, to) = self.span(row, col);
            self.aim = (from + to) / 2.;
        }
        there
    }
    fn goal(&self) -> [f64; 3] {
        let (from, to) = self.span(self.row, self.col);
        [self.row as f64, from, to]
    }
    pub fn update(&mut self, dt: f64, calm: bool) -> bool {
        let goal = self.goal();
        self.mark.iter_mut().zip(goal).fold(false, |moved, (spring, goal)| {
            spring.step_at(42., goal, dt, calm) | moved
        })
    }
}
