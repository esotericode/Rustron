//! Find a game in all systems while typing.
use crate::{app::Key, keyboard::Keyboard, library::Shelf, motion::Spring};

pub const VISIBLE: usize = 8;
pub struct Search {
    pub text: String,
    pub board: Keyboard,
    /// The list is in use instead of the keyboard.
    pub in_list: bool,
    /// Shelf and title of every match, best first.
    pub found: Vec<(usize, usize)>,
    pub pos: usize,
    pub focus: Spring,
    pub top: Spring,
    /// Simplified name, shelf and title of every game.
    all: Vec<(String, usize, usize)>,
}
/// Lower case, without accents and punctuation: "Pokémon: Red" is "pokemon red".
fn simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à'..='å' | 'ā' => 'a',
            'ç' => 'c',
            'è'..='ë' | 'ē' => 'e',
            'ì'..='ï' => 'i',
            'ñ' => 'n',
            'ò'..='ö' | 'ø' | 'ō' => 'o',
            'ù'..='ü' | 'ū' => 'u',
            // Nobody types these: "Yoshi's" is found by "yoshis".
            '\'' | '’' | '.' => continue,
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    out.trim().to_owned()
}
/// How well a name fits, lower is better. Every word has to be in it.
fn rate(name: &str, wanted: &str) -> Option<u32> {
    if name.starts_with(wanted) {
        return Some(0);
    }
    let mut worst = 0;
    for word in wanted.split(' ') {
        let at_start = name.split(' ').any(|w| w.starts_with(word));
        worst = worst.max(match (at_start, name.contains(word)) {
            (true, _) => 1,
            (_, true) => 2,
            _ => return None,
        });
    }
    Some(worst + u32::from(!name.contains(wanted)))
}
impl Search {
    pub fn new(shelves: &[Shelf]) -> Self {
        let own = shelves.iter().enumerate().filter(|(_, s)| !s.is_mixed());
        let all = own
            .flat_map(|(i, s)| s.titles.iter().enumerate().map(move |(k, g)| (simple(&g.name), i, k)))
            .collect();
        Self {
            text: String::new(),
            board: Keyboard::new(
                &["abcdef", "ghijkl", "mnopqr", "stuvwx", "yz1234", "567890"],
                &["Space", "Delete", "Clear"],
            ),
            in_list: false,
            found: vec![],
            pos: 0,
            focus: Spring::default(),
            top: Spring::default(),
            all,
        }
    }
    pub fn add(&mut self, text: &str) {
        for c in text.chars().filter(|c| !c.is_control()) {
            if self.text.chars().count() < 40 && !(c == ' ' && (self.text.is_empty() || self.text.ends_with(' ')))
            {
                self.text.push(c);
            }
        }
        self.look();
    }
    pub fn delete(&mut self) {
        self.text.pop();
        self.look();
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.look();
    }
    fn look(&mut self) {
        let wanted = simple(&self.text);
        let mut rated: Vec<_> = vec![];
        if !wanted.is_empty() {
            for (name, shelf, title) in &self.all {
                if let Some(rate) = rate(name, &wanted) {
                    rated.push((rate, name.as_str(), *shelf, *title));
                }
            }
        }
        rated.sort();
        self.found = rated.into_iter().map(|(_, _, s, t)| (s, t)).collect();
        self.pos = 0;
        self.focus.snap(0.);
        self.top.snap(0.);
    }
    /// Move in the list. Returns whether the keyboard is in use again.
    pub fn walk(&mut self, key: Key) {
        let n = self.found.len();
        match key {
            Key::Up if n > 0 => self.pos = self.pos.saturating_sub(1),
            Key::Down if n > 0 => self.pos = (self.pos + 1).min(n - 1),
            _ => {}
        }
    }
    pub fn first(&self) -> usize {
        self.pos
            .saturating_sub(VISIBLE - 3)
            .min(self.found.len().saturating_sub(VISIBLE))
    }
    pub fn update(&mut self, dt: f64, calm: bool) -> bool {
        self.board.update(dt, calm)
            | self.focus.step(self.pos as f64, dt, calm)
            | self.top.step(self.first() as f64, dt, calm)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_found_the_way_people_type_them() {
        assert_eq!(simple("Pokémon: Red  Version"), "pokemon red version");
        assert_eq!(simple("Yoshi’s Island"), "yoshis island");
        assert_eq!(rate("super mario world", "super m"), Some(0));
        assert_eq!(rate("super mario world", "mario"), Some(1));
        assert!(rate("super mario world", "world mario").is_some());
        assert!(rate("super mario world", "ario") > rate("super mario world", "mario"));
        assert_eq!(rate("super mario world", "zelda"), None);
    }
}
