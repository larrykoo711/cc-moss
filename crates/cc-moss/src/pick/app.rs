//! Picker state and key handling, independent of the terminal.
//!
//! Made for people, not for muscle memory: type to search, ↑↓ to move,
//! Enter to open, → for everything else (a small menu), Esc to go back.
//! Sessions are grouped by project (their folder): the folder is written
//! once, and each session takes one line. When a newer cc-moss is out, the
//! first line offers it: Enter there updates, nothing new to learn.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use super::source::{Item, SessionRow, SlotRow};

/// What a session is doing, for its status dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Working,
    Waiting,
    Interrupted,
    /// A tmux session without Claude Code in it.
    Plain,
    /// In the archive.
    Archived,
}

impl State {
    pub fn of(item: &Item) -> Option<State> {
        Some(match item {
            Item::Session(s) => match &s.claude {
                Some(c) if c.busy => State::Working,
                Some(_) => State::Waiting,
                None => State::Plain,
            },
            Item::Interrupted(_) => State::Interrupted,
            Item::Archived(_) => State::Archived,
            Item::New => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            State::Working => tr!("Working", "在忙"),
            State::Waiting => tr!("Waiting for you", "在等你"),
            State::Interrupted => tr!("Interrupted", "已中断"),
            State::Plain => tr!("tmux session", "tmux 会话"),
            State::Archived => tr!("Archived", "已归档"),
        }
    }
}

/// When the item was last active, for ordering.
pub fn activity(item: &Item) -> i64 {
    match item {
        Item::Session(s) => s.activity_ms,
        Item::Interrupted(r) | Item::Archived(r) => r.last_active_ms,
        Item::New => i64::MIN,
    }
}

/// Sessions sharing a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub path: String,
    pub items: Vec<Item>,
    /// Set when the folder is a git linked worktree.
    pub worktree: Option<moss_core::worktree::Worktree>,
    /// The archive's group (last, and only while searching), not a folder.
    pub archived: bool,
}

/// One entry of the list (a project title, or something you can select).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Header(usize),
    /// Project index, item index within it.
    Item(usize, usize),
    New,
    /// "Update to X.Y.Z", above everything else.
    Update,
}

impl Row {
    pub fn selectable(self) -> bool {
        !matches!(self, Row::Header(_))
    }
}

/// The choices in the → menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Open,
    Restore,
    Note,
    End,
    Remove,
    /// Take it out of the archive, back into the list.
    BringBack,
}

impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Choice::Open => tr!("Open", "打开"),
            Choice::Restore => tr!("Restore", "恢复"),
            Choice::Note => tr!("Write a note", "写备注"),
            Choice::End => tr!("End session", "结束会话"),
            Choice::Remove => tr!("Remove from list", "从列表移除"),
            Choice::BringBack => tr!("Bring back", "拿回来"),
        }
    }

    fn for_item(item: &Item) -> Vec<Choice> {
        match item {
            Item::New => vec![],
            // cc-moss keeps Moss running: there is no ending it here.
            Item::Session(s) if s.claude.as_ref().is_some_and(|c| c.moss) => {
                vec![Choice::Open, Choice::Note]
            }
            Item::Session(s) if s.claude.is_some() => vec![Choice::Open, Choice::Note, Choice::End],
            Item::Session(_) => vec![Choice::Open, Choice::End],
            Item::Interrupted(_) => vec![Choice::Restore, Choice::Note, Choice::Remove],
            Item::Archived(_) => vec![Choice::BringBack],
        }
    }
}

/// Whether `item` is Moss's session.
fn is_moss(item: &Item) -> bool {
    match item {
        Item::Session(s) => s.claude.as_ref().is_some_and(|c| c.moss),
        Item::Interrupted(r) | Item::Archived(r) => r.moss,
        Item::New => false,
    }
}

/// What is on top of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Browse,
    Menu {
        choices: Vec<Choice>,
        cursor: usize,
    },
    /// "End <name>?" with Yes / Cancel; `yes` is the highlighted button.
    Confirm {
        yes: bool,
    },
    Note {
        text: String,
    },
}

/// What the caller should do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Attach(SessionRow),
    /// Start a session in the current directory, named by the query if any.
    New {
        name: Option<String>,
    },
    Restore(SlotRow),
    /// End a session (its tmux session and the Claude Code inside it).
    End(Item),
    /// Stop offering an interrupted session.
    Remove(SlotRow),
    /// Take an archived session back into the list.
    Unarchive(SlotRow),
    SetNote {
        slot_id: String,
        text: String,
    },
    /// Leave the picker and run `cc-moss update`.
    Update,
}

pub struct App {
    pub query: String,
    pub mode: Mode,
    projects: Vec<Project>,
    rows: Vec<Row>,
    /// Index into `rows`; always a selectable row.
    pub cursor: usize,
    pub message: Option<String>,
    /// Matching items / all items, for the search line.
    pub matched: usize,
    pub total: usize,
    /// A newer cc-moss that is out, e.g. `0.2.0`.
    pub update: Option<String>,
    matcher: Matcher,
}

impl App {
    pub fn new(sessions: Vec<Item>, interrupted: Vec<Item>) -> Self {
        let mut app = App {
            query: String::new(),
            mode: Mode::Browse,
            projects: Vec::new(),
            rows: Vec::new(),
            cursor: 0,
            message: None,
            matched: 0,
            total: 0,
            update: None,
            matcher: Matcher::new(Config::DEFAULT),
        };
        app.set_items(sessions, interrupted);
        app
    }

    /// Start with `query` in the search line (`cc-moss pick api`).
    pub fn set_query(&mut self, query: &str) {
        self.query = query.to_string();
        self.refilter();
    }

    /// Replace the data, keeping the selection on the same item if it still exists.
    pub fn set_items(&mut self, sessions: Vec<Item>, interrupted: Vec<Item>) {
        self.keeping_selection(|app| app.group(sessions, interrupted));
    }

    /// A newer version is known (or no longer); the selection stays put.
    pub fn set_update(&mut self, version: Option<String>) {
        if self.update != version {
            self.keeping_selection(|app| {
                app.update = version;
                app.refilter();
            });
        }
    }

    /// Run `change`, then put the cursor back on what was selected, if it is
    /// still there.
    fn keeping_selection(&mut self, change: impl FnOnce(&mut Self)) {
        let on_update = self.on_update();
        let keep = self.selected();
        change(self);
        if on_update {
            if let Some(i) = self.rows.iter().position(|r| *r == Row::Update) {
                self.cursor = i;
                return;
            }
        }
        if let Some(keep) = keep {
            if let Some(i) = (0..self.rows.len()).find(|&i| self.item_at(i).as_ref() == Some(&keep))
            {
                self.cursor = i;
            }
        }
    }

    /// The "Update to X.Y.Z" line is selected.
    pub fn on_update(&self) -> bool {
        self.rows.get(self.cursor) == Some(&Row::Update)
    }

    fn group(&mut self, sessions: Vec<Item>, interrupted: Vec<Item>) {
        let mut projects: Vec<Project> = Vec::new();
        let mut archive = Project {
            path: String::new(),
            items: Vec::new(),
            worktree: None,
            archived: true,
        };
        for item in sessions
            .into_iter()
            .chain(interrupted)
            .filter(|i| *i != Item::New)
        {
            if matches!(item, Item::Archived(_)) {
                archive.items.push(item);
                continue;
            }
            let path = item.dir().unwrap_or_default().to_string();
            match projects.iter_mut().find(|p| p.path == path) {
                Some(p) => p.items.push(item),
                None => projects.push(Project {
                    worktree: moss_core::worktree::of(&path),
                    path,
                    items: vec![item],
                    archived: false,
                }),
            }
        }
        // Most recently active first, for projects and for sessions in them.
        for p in &mut projects {
            p.items.sort_by_key(|i| std::cmp::Reverse(activity(i)));
        }
        projects.sort_by_key(|p| std::cmp::Reverse(p.items.first().map_or(i64::MIN, activity)));
        if !archive.items.is_empty() {
            archive
                .items
                .sort_by_key(|i| std::cmp::Reverse(activity(i)));
            projects.push(archive);
        }
        self.projects = projects;
        self.refilter();
    }

    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// How many sessions are in each state.
    pub fn count(&self, state: State) -> usize {
        self.projects
            .iter()
            .flat_map(|p| &p.items)
            .filter(|i| State::of(i) == Some(state))
            .count()
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn item(&self, row: Row) -> Option<&Item> {
        match row {
            Row::Item(p, i) => self.projects.get(p)?.items.get(i),
            _ => None,
        }
    }

    pub fn selected(&self) -> Option<Item> {
        self.item_at(self.cursor)
    }

    fn item_at(&self, row: usize) -> Option<Item> {
        match self.rows.get(row)? {
            Row::New => Some(Item::New),
            row => self.item(*row).cloned(),
        }
    }

    /// Search runs over every project; projects keep their order, sessions in
    /// a project are ranked by score. Projects without matches disappear.
    fn refilter(&mut self) {
        let query = self.query.trim().to_string();
        let mut rows = Vec::new();
        // A new version tops the list, but not while searching for a session.
        if query.is_empty() && self.update.is_some() {
            rows.push(Row::Update);
        }
        // "New" comes first, one step up from the first session. An exact
        // name means the session exists: names are unique (T1.5).
        if query.is_empty() || !self.names_exactly(&query) {
            rows.push(Row::New);
        }
        let pattern = Pattern::parse(&query, CaseMatching::Ignore, Normalization::Smart);
        let mut buf = Vec::new();
        let (mut matched, mut total) = (0, 0);
        let mut groups: Vec<(usize, Vec<(usize, u32)>)> = Vec::new();
        for (p, project) in self.projects.iter().enumerate() {
            // The archive shows only in search results.
            if project.archived && query.is_empty() {
                continue;
            }
            total += project.items.len();
            let mut hits: Vec<(usize, u32)> = project
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if query.is_empty() {
                        return Some((i, 0));
                    }
                    let text = item.search_text();
                    pattern
                        .score(Utf32Str::new(&text, &mut buf), &mut self.matcher)
                        .map(|s| (i, s))
                })
                .collect();
            if hits.is_empty() {
                continue;
            }
            if !query.is_empty() {
                hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            }
            matched += hits.len();
            groups.push((p, hits));
        }
        // While searching, the project holding the best match comes first;
        // the archive always last.
        if !query.is_empty() {
            let archived = |p: usize| self.projects[p].archived;
            groups.sort_by(|a, b| {
                archived(a.0)
                    .cmp(&archived(b.0))
                    .then(b.1[0].1.cmp(&a.1[0].1))
                    .then(a.0.cmp(&b.0))
            });
        }
        for (p, hits) in groups {
            rows.push(Row::Header(p));
            rows.extend(hits.into_iter().map(|(i, _)| Row::Item(p, i)));
        }
        self.rows = rows;
        self.matched = matched;
        self.total = total;
        // Land on the first (best) session, else on "new".
        self.cursor = self
            .rows
            .iter()
            .position(|r| matches!(r, Row::Item(..)))
            .or_else(|| self.rows.iter().position(|r| *r == Row::New))
            .or_else(|| self.rows.iter().position(|r| r.selectable()))
            .unwrap_or(0);
    }

    fn names_exactly(&self, query: &str) -> bool {
        self.projects
            .iter()
            .flat_map(|p| &p.items)
            .any(|i| match i {
                Item::Session(s) => {
                    s.claude
                        .as_ref()
                        .is_some_and(|c| c.name.as_deref() == Some(query))
                        || s.tmux_name == query
                }
                Item::Interrupted(r) | Item::Archived(r) => r.name.as_deref() == Some(query),
                Item::New => false,
            })
    }

    /// Move to the next selectable row, without wrapping (like a list should).
    fn move_cursor(&mut self, forward: bool) {
        let mut i = self.cursor;
        loop {
            let next = if forward {
                i + 1
            } else {
                match i.checked_sub(1) {
                    Some(n) => n,
                    None => return,
                }
            };
            match self.rows.get(next) {
                Some(r) if r.selectable() => {
                    self.cursor = next;
                    return;
                }
                Some(_) => i = next,
                None => return,
            }
        }
    }

    /// Select a row by index (mouse); true if it was already selected.
    pub fn click(&mut self, row: usize) -> bool {
        if self.mode != Mode::Browse || !self.rows.get(row).is_some_and(|r| r.selectable()) {
            return false;
        }
        let again = self.cursor == row;
        self.cursor = row;
        again
    }

    pub fn scroll(&mut self, down: bool) {
        if self.mode == Mode::Browse {
            self.move_cursor(down);
        }
    }

    pub fn handle(&mut self, key: KeyEvent) -> Action {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        self.message = None;
        match self.mode.clone() {
            Mode::Browse => self.browse(key, ctrl),
            Mode::Menu { choices, cursor } => self.menu(key, choices, cursor),
            Mode::Confirm { yes } => self.confirm(key, yes),
            Mode::Note { text } => self.note(key, text),
        }
    }

    /// Enter (or a second click): open what is selected.
    pub fn open(&mut self) -> Action {
        if self.on_update() {
            return Action::Update;
        }
        match self.selected() {
            None => Action::None,
            Some(Item::New) => Action::New {
                name: Some(self.query.trim().to_string()).filter(|q| !q.is_empty()),
            },
            Some(Item::Session(s)) => Action::Attach(s),
            Some(Item::Interrupted(r)) => Action::Restore(r),
            Some(Item::Archived(r)) => Action::Unarchive(r),
        }
    }

    fn browse(&mut self, key: KeyEvent, ctrl: bool) -> Action {
        match key.code {
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refilter();
                Action::None
            }
            KeyCode::Esc => Action::Quit,
            KeyCode::Up => {
                self.move_cursor(false);
                Action::None
            }
            KeyCode::Down => {
                self.move_cursor(true);
                Action::None
            }
            // Not advertised; there for people who expect them.
            KeyCode::Char('p') if ctrl => {
                self.move_cursor(false);
                Action::None
            }
            KeyCode::Char('n') if ctrl => {
                self.move_cursor(true);
                Action::None
            }
            KeyCode::Right => {
                if let Some(item) = self.selected().filter(|i| *i != Item::New) {
                    if is_moss(&item) {
                        self.message = Some(crate::cmd::moss::protected_hint());
                    }
                    self.mode = Mode::Menu {
                        choices: Choice::for_item(&item),
                        cursor: 0,
                    };
                }
                Action::None
            }
            KeyCode::Enter => self.open(),
            // Every printable character is search input.
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.query.push(c);
                self.refilter();
                Action::None
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter();
                Action::None
            }
            _ => Action::None,
        }
    }

    fn menu(&mut self, key: KeyEvent, choices: Vec<Choice>, cursor: usize) -> Action {
        let last = choices.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc | KeyCode::Left => {
                self.mode = Mode::Browse;
                Action::None
            }
            KeyCode::Up | KeyCode::Down => {
                let cursor = if key.code == KeyCode::Up {
                    cursor.saturating_sub(1)
                } else {
                    (cursor + 1).min(last)
                };
                self.mode = Mode::Menu { choices, cursor };
                Action::None
            }
            KeyCode::Enter => {
                self.mode = Mode::Browse;
                match (choices.get(cursor).copied(), self.selected()) {
                    (Some(Choice::Open | Choice::Restore), _) => self.open(),
                    (Some(Choice::Note), Some(item)) => {
                        let current = match &item {
                            Item::Session(s) => s.claude.as_ref().and_then(|c| c.note.clone()),
                            Item::Interrupted(r) | Item::Archived(r) => r.note.clone(),
                            Item::New => None,
                        };
                        self.mode = Mode::Note {
                            text: current.unwrap_or_default(),
                        };
                        Action::None
                    }
                    (Some(Choice::End), Some(_)) => {
                        // Cancel is the default: ending a session cannot be undone here.
                        self.mode = Mode::Confirm { yes: false };
                        Action::None
                    }
                    (Some(Choice::Remove), Some(Item::Interrupted(r))) => Action::Remove(r),
                    (Some(Choice::BringBack), Some(Item::Archived(r))) => Action::Unarchive(r),
                    _ => Action::None,
                }
            }
            _ => Action::None,
        }
    }

    fn confirm(&mut self, key: KeyEvent, yes: bool) -> Action {
        let end = |app: &mut App| {
            app.mode = Mode::Browse;
            match app.selected() {
                Some(item) if is_moss(&item) => {
                    app.message = Some(crate::cmd::moss::protected_hint());
                    Action::None
                }
                selected => selected.map_or(Action::None, Action::End),
            }
        };
        match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                self.mode = Mode::Confirm { yes: !yes };
                Action::None
            }
            KeyCode::Char('y') | KeyCode::Char('Y') => end(self),
            KeyCode::Enter if yes => end(self),
            KeyCode::Enter | KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                self.mode = Mode::Browse;
                Action::None
            }
            _ => Action::None,
        }
    }

    fn note(&mut self, key: KeyEvent, mut text: String) -> Action {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Browse;
                Action::None
            }
            KeyCode::Enter => {
                self.mode = Mode::Browse;
                let slot_id = match self.selected() {
                    Some(Item::Session(s)) => s.claude.map(|c| c.slot_id),
                    Some(Item::Interrupted(r)) => Some(r.slot_id),
                    _ => None,
                };
                slot_id.map_or(Action::None, |slot_id| Action::SetNote {
                    slot_id,
                    text: text.trim().to_string(),
                })
            }
            KeyCode::Backspace => {
                text.pop();
                self.mode = Mode::Note { text };
                Action::None
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                text.push(c);
                self.mode = Mode::Note { text };
                Action::None
            }
            _ => Action::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn slot(name: &str, dir: &str, at: i64) -> SlotRow {
        SlotRow {
            slot_id: format!("slot-{name}"),
            agent: "claude".into(),
            session_id: format!("{name}-id"),
            name: Some(name.into()),
            note: None,
            cwd: dir.into(),
            last_active_ms: at,
            busy: false,
            preview: None,
            moss: false,
        }
    }

    fn claude(name: &str, dir: &str, at: i64, busy: bool) -> Item {
        let mut c = slot(name, dir, at);
        c.busy = busy;
        Item::Session(SessionRow {
            tmux_id: format!("${name}"),
            tmux_name: format!("h_{name}"),
            attached: false,
            activity_ms: at,
            path: dir.into(),
            claude: Some(c),
        })
    }

    fn tmux(name: &str, dir: &str, at: i64) -> Item {
        Item::Session(SessionRow {
            tmux_id: format!("${name}"),
            tmux_name: name.into(),
            attached: false,
            activity_ms: at,
            path: dir.into(),
            claude: None,
        })
    }

    /// acme: api (5), web (9, busy), crashed (3); billing: scratch (1)
    fn app() -> App {
        App::new(
            vec![
                claude("api", "/p/acme", 5, false),
                claude("web", "/p/acme", 9, true),
                tmux("scratch", "/p/billing", 1),
            ],
            vec![Item::Interrupted(slot("crashed", "/p/acme", 3))],
        )
    }

    #[test]
    fn archived_sessions_show_only_when_searching() {
        let mut a = App::new(
            vec![claude("api", "/p/acme", 5, false)],
            vec![Item::Archived(slot("api-old", "/p/acme", 9))],
        );
        assert_eq!(a.total, 1, "the archive is out of the list");
        assert!(a
            .rows()
            .iter()
            .all(|r| a.item(*r).is_none_or(|i| !matches!(i, Item::Archived(_)))));
        type_str(&mut a, "api");
        // Found, in a group of its own after the folders.
        let headers: Vec<bool> = a
            .rows()
            .iter()
            .filter_map(|r| match r {
                Row::Header(p) => Some(a.projects()[*p].archived),
                _ => None,
            })
            .collect();
        assert_eq!(headers, [false, true]);
        let last = *a.rows().last().unwrap();
        assert!(matches!(a.item(last), Some(Item::Archived(r)) if r.label() == "api-old"));
        // Enter on it brings it back.
        while a
            .selected()
            .is_some_and(|i| !matches!(i, Item::Archived(_)))
        {
            a.handle(key(KeyCode::Down));
        }
        assert!(matches!(a.open(), Action::Unarchive(r) if r.label() == "api-old"));
    }

    fn type_str(a: &mut App, s: &str) {
        for c in s.chars() {
            assert_eq!(a.handle(key(KeyCode::Char(c))), Action::None);
        }
    }

    fn titles(a: &App) -> Vec<String> {
        a.rows()
            .iter()
            .map(|r| match r {
                Row::Header(p) => format!("# {}", a.projects()[*p].path),
                Row::New => "+".into(),
                Row::Update => "^".into(),
                row => a.item(*row).unwrap().title(),
            })
            .collect()
    }

    #[test]
    fn groups_by_project() {
        let a = app();
        assert_eq!(
            titles(&a),
            [
                "+",
                "# /p/acme",
                "web",
                "api",
                "crashed",
                "# /p/billing",
                "scratch",
            ]
        );
        assert_eq!(a.selected(), Some(claude("web", "/p/acme", 9, true)));
        assert_eq!(a.count(State::Working), 1);
        assert_eq!(a.count(State::Waiting), 1);
        assert_eq!(a.count(State::Interrupted), 1);
        // Search keeps only projects with matches.
        let mut b = app();
        type_str(&mut b, "scr");
        assert_eq!(titles(&b), ["+", "# /p/billing", "scratch"]);
    }

    #[test]
    fn search_ranks_the_best_match_first() {
        // "doom" must not pick a session whose long path happens to contain d…o…o…m.
        let mut a = App::new(
            vec![
                tmux("driver", "/Users/me/src/cc-moss", 9),
                claude("doomed", "/p/work", 1, false),
            ],
            vec![],
        );
        type_str(&mut a, "doom");
        assert_eq!(a.selected().unwrap().title(), "doomed");
        assert_eq!(titles(&a), ["+", "# /p/work", "doomed"]);
        // The folder's own name is still searchable.
        let mut b = app();
        type_str(&mut b, "billing");
        assert_eq!(b.selected().unwrap().title(), "scratch");
    }

    #[test]
    fn an_initial_query_filters_like_typing() {
        let mut typed = app();
        type_str(&mut typed, "scr");
        let mut given = app();
        given.set_query("scr");
        assert_eq!(given.query, "scr");
        assert_eq!(titles(&given), titles(&typed));
        assert_eq!(given.selected(), typed.selected());
    }

    #[test]
    fn letters_go_to_the_query() {
        let mut a = app();
        type_str(&mut a, "1 2 3 d s x r yN?q");
        assert_eq!(a.query, "1 2 3 d s x r yN?q");
        assert_eq!(a.mode, Mode::Browse);
    }

    #[test]
    fn arrows_skip_headers_and_stop_at_the_ends() {
        let mut a = app();
        let mut seen = vec![];
        for _ in 0..6 {
            a.handle(key(KeyCode::Down));
            seen.push(a.selected().unwrap().title());
        }
        assert_eq!(
            seen,
            ["api", "crashed", "scratch", "scratch", "scratch", "scratch"]
        );
        for _ in 0..10 {
            a.handle(key(KeyCode::Up));
        }
        assert_eq!(a.selected(), Some(Item::New), "no wrap at the top");
    }

    #[test]
    fn enter_opens_what_is_selected() {
        let mut a = app();
        assert!(
            matches!(a.handle(key(KeyCode::Enter)), Action::Attach(s) if s.tmux_name == "h_web")
        );
        a.handle(key(KeyCode::Down));
        a.handle(key(KeyCode::Down));
        assert_eq!(
            a.handle(key(KeyCode::Enter)),
            Action::Restore(slot("crashed", "/p/acme", 3))
        );
        let mut b = app();
        type_str(&mut b, "brand-new");
        assert_eq!(b.selected(), Some(Item::New));
        assert_eq!(
            b.handle(key(KeyCode::Enter)),
            Action::New {
                name: Some("brand-new".into())
            }
        );
        // An exact existing name: no "new", the session itself is selected.
        let mut c = app();
        type_str(&mut c, "api");
        assert!(!c.rows().contains(&Row::New));
        assert_eq!(c.selected().unwrap().title(), "api");
    }

    #[test]
    fn esc_clears_the_search_then_quits() {
        let mut a = app();
        type_str(&mut a, "we");
        assert_eq!(a.handle(key(KeyCode::Esc)), Action::None);
        assert!(a.query.is_empty());
        assert_eq!(a.handle(key(KeyCode::Esc)), Action::Quit);
    }

    #[test]
    fn right_opens_a_menu_with_choices_per_kind() {
        let mut a = app();
        a.handle(key(KeyCode::Right));
        assert!(
            matches!(&a.mode, Mode::Menu { choices, .. } if choices == &[Choice::Open, Choice::Note, Choice::End])
        );
        a.handle(key(KeyCode::Left));
        assert_eq!(a.mode, Mode::Browse);
        a.handle(key(KeyCode::Down));
        a.handle(key(KeyCode::Down)); // crashed
        a.handle(key(KeyCode::Right));
        assert!(
            matches!(&a.mode, Mode::Menu { choices, .. } if choices == &[Choice::Restore, Choice::Note, Choice::Remove])
        );
    }

    #[test]
    fn moss_cannot_be_ended_from_pick() {
        crate::i18n::set_for_test(crate::i18n::Lang::En);
        let mut moss = claude("moss", "/s/moss", 20, false);
        if let Item::Session(s) = &mut moss {
            s.claude.as_mut().unwrap().moss = true;
        }
        let mut a = App::new(vec![moss, claude("web", "/p/acme", 9, true)], vec![]);
        assert_eq!(a.selected().unwrap().title(), "moss");
        a.handle(key(KeyCode::Right));
        assert!(
            matches!(&a.mode, Mode::Menu { choices, .. } if choices == &[Choice::Open, Choice::Note]),
            "no End for Moss: {:?}",
            a.mode
        );
        assert!(
            a.message.as_deref().is_some_and(|m| m.contains("Settings")),
            "{:?}",
            a.message
        );
        // Even a confirmation reached some other way ends nothing.
        a.mode = Mode::Confirm { yes: true };
        assert_eq!(a.handle(key(KeyCode::Enter)), Action::None);
        assert!(a
            .message
            .as_deref()
            .is_some_and(|m| m.contains("cc-moss moss stop")));
    }

    #[test]
    fn ending_a_session_needs_an_explicit_yes() {
        let mut a = app();
        let to_end = |a: &mut App| {
            a.handle(key(KeyCode::Right));
            a.handle(key(KeyCode::Down));
            a.handle(key(KeyCode::Down));
            a.handle(key(KeyCode::Enter))
        };
        assert_eq!(to_end(&mut a), Action::None);
        assert_eq!(a.mode, Mode::Confirm { yes: false });
        assert_eq!(
            a.handle(key(KeyCode::Enter)),
            Action::None,
            "Cancel is the default"
        );
        assert_eq!(a.mode, Mode::Browse);
        to_end(&mut a);
        a.handle(key(KeyCode::Left));
        assert_eq!(
            a.handle(key(KeyCode::Enter)),
            Action::End(claude("web", "/p/acme", 9, true))
        );
    }

    #[test]
    fn notes_are_typed_in_place() {
        let mut a = app();
        a.handle(key(KeyCode::Right));
        a.handle(key(KeyCode::Down)); // Write a note
        a.handle(key(KeyCode::Enter));
        assert_eq!(
            a.mode,
            Mode::Note {
                text: String::new()
            }
        );
        type_str(&mut a, "等供应商 key");
        assert_eq!(
            a.handle(key(KeyCode::Enter)),
            Action::SetNote {
                slot_id: "slot-web".into(),
                text: "等供应商 key".into()
            }
        );
    }

    #[test]
    fn mouse_click_selects_then_opens() {
        let mut a = app();
        let api = a
            .rows()
            .iter()
            .position(|r| a.item(*r).is_some_and(|i| i.title() == "api"))
            .unwrap();
        assert!(!a.click(api));
        assert_eq!(a.selected().unwrap().title(), "api");
        assert!(a.click(api), "a second click on the selection opens it");
        assert!(!a.click(1), "project titles are not selectable");
        assert_eq!(a.selected().unwrap().title(), "api");
    }

    #[test]
    fn refresh_keeps_the_selection() {
        let mut a = app();
        a.handle(key(KeyCode::Down)); // api
        a.set_items(
            vec![
                claude("fresh", "/p/new", 99, true),
                claude("api", "/p/acme", 5, false),
            ],
            vec![],
        );
        assert_eq!(a.selected().unwrap().title(), "api");
    }

    #[test]
    fn new_session_sits_on_top_one_step_up_from_the_first_session() {
        let mut a = app();
        assert_eq!(a.selected().unwrap().title(), "web", "opens on a session");
        a.handle(key(KeyCode::Up));
        assert_eq!(a.selected(), Some(Item::New));
    }

    #[test]
    fn update_sits_on_top_and_enter_starts_it() {
        let mut a = app();
        a.set_update(Some("9.9.9".into()));
        assert_eq!(titles(&a)[..3], ["^", "+", "# /p/acme"]);
        assert_eq!(
            a.selected().unwrap().title(),
            "web",
            "still opens on a session"
        );
        a.handle(key(KeyCode::Up));
        a.handle(key(KeyCode::Up));
        assert!(a.on_update());
        assert_eq!(a.handle(key(KeyCode::Right)), Action::None, "no menu");
        assert_eq!(a.mode, Mode::Browse);
        assert_eq!(a.handle(key(KeyCode::Enter)), Action::Update);
        // A click on it works the same.
        let mut b = app();
        b.set_update(Some("9.9.9".into()));
        assert!(!b.click(0));
        assert!(b.click(0));
        assert_eq!(b.open(), Action::Update);
    }

    #[test]
    fn update_steps_aside_while_searching() {
        let mut a = app();
        a.set_update(Some("9.9.9".into()));
        type_str(&mut a, "scr");
        assert_eq!(titles(&a), ["+", "# /p/billing", "scratch"]);
        a.handle(key(KeyCode::Esc));
        assert_eq!(titles(&a)[0], "^");
    }

    #[test]
    fn update_arriving_later_keeps_the_selection() {
        let mut a = app();
        a.handle(key(KeyCode::Down)); // api
        a.set_update(Some("9.9.9".into()));
        assert_eq!(a.selected().unwrap().title(), "api");
        a.handle(key(KeyCode::Up));
        a.handle(key(KeyCode::Up));
        a.handle(key(KeyCode::Up));
        assert!(a.on_update());
        a.set_items(vec![claude("api", "/p/acme", 5, false)], vec![]);
        assert!(a.on_update(), "a refresh keeps it selected");
    }

    #[test]
    fn update_without_sessions_still_lands_on_new() {
        let mut a = App::new(vec![], vec![]);
        a.set_update(Some("9.9.9".into()));
        assert_eq!(a.selected(), Some(Item::New));
        assert_eq!(titles(&a), ["^", "+"]);
    }

    #[test]
    fn refresh_keeps_new_session_selected() {
        let mut a = app();
        a.handle(key(KeyCode::Up));
        a.set_items(vec![claude("api", "/p/acme", 5, false)], vec![]);
        assert_eq!(a.selected(), Some(Item::New));
    }
}
