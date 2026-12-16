//! Where the user is and how they got there.
//!
//! Every tab has its own trail of pages. Digging into something adds a page to
//! the current trail, even if it looks like another tab, and going back removes
//! it again. Switching tabs leaves the trails as they are.

use super::explore;

pub const TABS: [&str; 6] = [
    "Processes",
    "Graph",
    "Memory map",
    "Performance",
    "System",
    "Web",
];
/// The tab of the live web.
pub const WEB: usize = 5;

/// Longer trails forget their oldest steps.
const LIMIT: usize = 20;

/// The selected line of the list. It stays with a process while the list is
/// re-sorted; before the user moves it, it stays at the top.
#[derive(Clone, Default)]
pub struct Cursor {
    pub pid: Option<u32>,
    pub row: usize,
}

impl Cursor {
    pub fn on(pid: u32) -> Self {
        Cursor {
            pid: Some(pid),
            row: 0,
        }
    }

    /// Finds the line to select in a list showing `pids`.
    pub fn locate(&mut self, pids: &[u32]) -> usize {
        self.row = match self.pid {
            Some(pid) => pids
                .iter()
                .position(|&p| p == pid)
                // The process is gone, so stay where it was.
                .unwrap_or(self.row),
            None => 0,
        };
        self.row = self.row.min(pids.len().saturating_sub(1));
        self.row
    }

    pub fn move_to(&mut self, row: usize, pids: &[u32]) {
        self.row = row.min(pids.len().saturating_sub(1));
        self.pid = pids.get(self.row).copied();
    }
}

/// The process list, with or without the detail panel.
#[derive(Clone, Default)]
pub struct ListPage {
    pub cursor: Cursor,
    pub scroll: usize,
    pub search: String,
    pub detail: bool,
}

#[derive(Clone)]
pub enum Page {
    List(ListPage),
    Graph {
        focus: Option<u32>,
        /// The parent of the focus, to go to if the focus exits.
        parent: Option<u32>,
    },
    Map {
        /// The selected program.
        tile: Option<String>,
    },
    Performance,
    System(explore::Frame),
    Web,
}

impl Page {
    fn root(tab: usize) -> Page {
        match tab {
            0 => Page::List(ListPage::default()),
            1 => Page::Graph {
                focus: None,
                parent: None,
            },
            2 => Page::Map { tile: None },
            3 => Page::Performance,
            4 => Page::System(explore::Frame::new(explore::Level::Overview)),
            _ => Page::Web,
        }
    }
}

pub struct Nav {
    tab: usize,
    trails: Vec<Vec<Page>>,
}

impl Default for Nav {
    fn default() -> Self {
        Nav {
            tab: 0,
            trails: (0..TABS.len()).map(|tab| vec![Page::root(tab)]).collect(),
        }
    }
}

impl Nav {
    pub fn tab(&self) -> usize {
        self.tab
    }

    /// The pages of the current tab, the shown one last.
    pub fn trail(&self) -> &[Page] {
        &self.trails[self.tab]
    }

    pub fn page(&self) -> &Page {
        &self.trail()[self.trail().len() - 1]
    }

    pub fn page_mut(&mut self) -> &mut Page {
        let trail = &mut self.trails[self.tab];
        let last = trail.len() - 1;
        &mut trail[last]
    }

    /// Whether a tab is somewhere below its top.
    pub fn is_deep(&self, tab: usize) -> bool {
        self.trails[tab].len() > 1
    }

    pub fn push(&mut self, page: Page) {
        let trail = &mut self.trails[self.tab];
        trail.push(page);
        if trail.len() > LIMIT {
            trail.remove(1);
        }
    }

    /// Returns to the previous page, if there is one.
    pub fn back(&mut self) -> bool {
        let trail = &mut self.trails[self.tab];
        if trail.len() < 2 {
            return false;
        }
        let left = trail.pop();
        // Closing the detail panel keeps the line that was reached with it.
        if let (Some(Page::List(left)), Some(Page::List(now))) = (left, trail.last_mut()) {
            now.cursor = left.cursor;
            now.scroll = left.scroll;
        }
        true
    }

    /// Goes back to the page at `depth`, counted from 0 at the top of the tab.
    pub fn back_to(&mut self, depth: usize) {
        while self.trail().len() > depth + 1 && self.back() {}
    }

    /// Switches tabs. Choosing the current tab again goes to its top.
    pub fn switch(&mut self, tab: usize) {
        if tab == self.tab {
            self.back_to(0);
        } else {
            self.tab = tab;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(pid: u32, detail: bool) -> Page {
        Page::List(ListPage {
            cursor: Cursor::on(pid),
            detail,
            ..ListPage::default()
        })
    }

    #[test]
    fn every_tab_keeps_its_own_trail() {
        let mut nav = Nav::default();
        nav.push(Page::Performance);
        nav.switch(4);
        assert_eq!((nav.tab(), nav.trail().len()), (4, 1));
        assert!(nav.is_deep(0));
        nav.switch(0);
        assert_eq!(nav.trail().len(), 2);
        // The same tab again goes to the top.
        nav.switch(0);
        assert_eq!(nav.trail().len(), 1);
        assert!(!nav.back());
    }

    #[test]
    fn closing_details_keeps_the_reached_line() {
        let mut nav = Nav::default();
        nav.push(list(7, true));
        assert!(nav.back());
        assert!(matches!(nav.page(), Page::List(l) if l.cursor.pid == Some(7) && !l.detail));
    }

    #[test]
    fn long_trails_keep_the_top() {
        let mut nav = Nav::default();
        (0..50).for_each(|_| nav.push(Page::Performance));
        assert_eq!(nav.trail().len(), LIMIT);
        assert!(matches!(nav.trail()[0], Page::List(_)));
    }

    #[test]
    fn cursor_stays_with_its_process() {
        let mut cursor = Cursor::default();
        assert_eq!(cursor.locate(&[5, 6, 7]), 0);
        cursor.move_to(1, &[5, 6, 7]);
        assert_eq!(cursor.locate(&[6, 7, 5]), 0);
        // Process 6 exits: the cursor stays on the same line.
        assert_eq!(cursor.locate(&[7, 5]), 0);
    }
}
