//! The keyboard on screen. Search and the Wi-Fi password use the same one.
use crate::{app::Key, motion::Spring};

pub struct Keyboard {
    pub rows: Vec<Vec<String>>,
    pub row: usize,
    pub col: usize,
    /// The highlight: its row, and its left and right edge as parts of the width.
    pub mark: [Spring; 3],
}
impl Keyboard {
    pub fn new(letters: &[&str], last: &[&str]) -> Self {
        let mut board = Self {
            rows: vec![],
            row: 0,
            col: 0,
            mark: [Spring::default(); 3],
        };
        board.fill(letters, last);
        board.mark = board.goal().map(Spring::new);
        board
    }
    /// Change the keys and keep the place.
    pub fn fill(&mut self, letters: &[&str], last: &[&str]) {
        self.rows = letters.iter().map(|s| s.chars().map(String::from).collect()).collect();
        self.rows.push(last.iter().map(|s| s.to_string()).collect());
    }
    pub fn key(&self) -> &str {
        &self.rows[self.row][self.col]
    }
    /// Returns false at the right edge, where another part of the screen may follow.
    pub fn go(&mut self, key: Key) -> bool {
        let (rows, n) = (self.rows.len(), self.rows[self.row].len());
        match key {
            Key::Up | Key::Down => {
                // Go to the key that is straight above or below.
                let middle = (self.col as f64 + 0.5) / n as f64;
                self.row = (self.row + if key == Key::Up { rows - 1 } else { 1 }) % rows;
                let n = self.rows[self.row].len();
                self.col = ((middle * n as f64) as usize).min(n - 1);
            }
            Key::Left => self.col = (self.col + n - 1) % n,
            _ if self.col + 1 == n => return false,
            _ => self.col += 1,
        }
        true
    }
    pub fn pick(&mut self, row: usize, col: usize) -> bool {
        let there = self.rows.get(row).is_some_and(|r| col < r.len());
        if there {
            (self.row, self.col) = (row, col);
        }
        there
    }
    fn goal(&self) -> [f64; 3] {
        let n = self.rows[self.row].len() as f64;
        [self.row as f64, self.col as f64 / n, (self.col + 1) as f64 / n]
    }
    pub fn update(&mut self, dt: f64, calm: bool) -> bool {
        let goal = self.goal();
        self.mark.iter_mut().zip(goal).fold(false, |moved, (spring, goal)| {
            spring.step_at(42., goal, dt, calm) | moved
        })
    }
}
