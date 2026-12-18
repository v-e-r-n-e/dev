mod desk;
mod layout;
mod reply;
use layout::Layout as Surface;
mod fleet;
mod hosts;
mod markdown;
mod onboarding;
mod tools;
mod usage;
use super::*;
use client::Update;
use crossterm::{
    SynchronizedUpdate,
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode as K, KeyEventKind, KeyModifiers as M, MouseButton, MouseEventKind as Mouse,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
pub use desk::run_drawdown;
pub(crate) use desk::valid_question_id;
pub use onboarding::{Place, onboarding, setup, tour};
use ratatui::{
    prelude::*,
    widgets::{Block, Clear, Paragraph, Wrap},
};
use std::sync::mpsc::Receiver;
type Screen = Terminal<CrosstermBackend<io::Stdout>>;
const BG: Color = Color::Rgb(13, 27, 36);
const FIELD: Color = Color::Rgb(17, 34, 45);
const STRIPE: Color = Color::Rgb(18, 38, 49);
const ACTIVE: Color = Color::Rgb(25, 61, 72);
const PANEL: Color = Color::Rgb(23, 44, 57);
const STATS: Color = Color::Rgb(19, 40, 52);
const TEXT: Color = Color::Rgb(216, 231, 237);
const FAINT: Color = Color::Rgb(75, 105, 118);
const RULE: Color = Color::Rgb(42, 69, 83);
fn activity_time(seconds: u64) -> Option<chrono::DateTime<chrono::Local>> {
    if seconds == 0 {
        return None;
    }
    chrono::DateTime::from_timestamp(seconds.try_into().ok()?, 0)
        .map(|dt| dt.with_timezone(&chrono::Local))
}
fn activity_label(seconds: u64, today: chrono::NaiveDate, wide: bool) -> String {
    use chrono::Datelike;
    let Some(dt) = activity_time(seconds) else {
        return "—".into();
    };
    let fmt = if wide {
        if dt.year() == today.year() {
            "%b %e %H:%M"
        } else {
            "%Y-%m-%d"
        }
    } else if dt.date_naive() == today {
        "%H:%M"
    } else {
        "%b%e"
    };
    dt.format(fmt).to_string()
}
fn basename(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
const FG: Color = Color::Rgb(239, 248, 245);
const SOFT: Color = Color::Rgb(172, 199, 201);
const DIM: Color = Color::Rgb(127, 163, 171);
const MINT: Color = Color::Rgb(99, 228, 195);
const GOLD: Color = Color::Rgb(239, 198, 124);
const CORAL: Color = Color::Rgb(255, 153, 142);
fn rgb(s: &str) -> Color {
    let n = u32::from_str_radix(s, 16).unwrap_or(0x99baba);
    Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}
fn line(f: &mut Frame, x: u16, y: u16, w: u16, s: &str, fg: Color) {
    if x >= f.area().width || y >= f.area().height || w == 0 {
        return;
    }
    let width = w.min(f.area().width - x) as usize;
    let s = clean_line(s);
    if Line::from(s.as_str()).width() > width {
        f.buffer_mut()
            .set_stringn(x, y, &s, width.saturating_sub(1), Style::new().fg(fg));
        f.buffer_mut()
            .set_string(x + width as u16 - 1, y, "…", Style::new().fg(fg));
    } else {
        f.buffer_mut()
            .set_stringn(x, y, s, width, Style::new().fg(fg));
    }
}
fn right(f: &mut Frame, end: u16, y: u16, width: u16, s: &str, color: Color) {
    let n = Line::from(s).width().min(width as usize) as u16;
    line(f, end.saturating_sub(n), y, n, s, color);
}
// Always reserve the entire scale, including when a reading is unavailable.
fn gauge(f: &mut Frame, x: u16, y: u16, width: u16, pct: Option<f64>, tone: Color) {
    line(f, x, y, width, &"┄".repeat(width as usize), RULE);
    if let Some(v) = pct {
        let used = (v.clamp(0., 100.) * width as f64 / 100.).round() as u16;
        line(f, x, y, used, &"━".repeat(used as usize), tone);
    }
}
fn clean_line(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect()
}
fn paint(f: &mut Frame, rect: Rect, bg: Color) {
    f.render_widget(Clear, rect);
    f.render_widget(Block::default().bg(bg), rect)
}
fn enter_screen() -> Result<(Screen, Restore)> {
    terminal::enable_raw_mode()?;
    let restore = Restore;
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    Ok((term, restore))
}

// Buffer only the transition frame. Never keep a terminal update open
// while waiting on the queue, a host or keyboard input.
fn transition(term: &mut Screen, draw: impl FnOnce(&mut Frame)) -> Result<()> {
    io::stdout().sync_update(|_| term.draw(draw).map(|_| ()))??;
    Ok(())
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = terminal::disable_raw_mode();
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    New,
    Session(String),
    Question(String),
    Agent(String, bool),
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Location,
    NextHost,
    Host(bool),
    Hosts,
    Collapse,
    History,
    Drawdown,
    Order,
    Sort(Column),
    Appearance,
    Density,
    Stripes,
    Menu,
    Workflows,
    Details,
    At(usize),
    Agents,
    Inbox,
    Parallel,
    Handoff,
    Compare,
    Tabs,
    Refresh,
    Home,
    Close,
    Cycle,
}
#[derive(Debug)]
enum Cancel {
    Back,
    Home,
}
impl std::fmt::Display for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cancelled")
    }
}
impl std::error::Error for Cancel {}
// Terminals may send DEL, ESC DEL, ^H or an extended key event.
fn erase(text: &mut String, key: &event::KeyEvent) -> bool {
    let mods = key.modifiers;
    let ctrl = mods.contains(M::CONTROL);
    let bs = key.code == K::Backspace || (ctrl && key.code == K::Char('h'));
    if (ctrl && key.code == K::Char('u')) || (bs && mods.intersects(M::SUPER | M::META)) {
        text.clear();
    } else if (ctrl && key.code == K::Char('w')) || (bs && mods.intersects(M::ALT | M::CONTROL)) {
        // Treat path components as words. Keep the separator for the next edit.
        let end = text.trim_end_matches(|c: char| c.is_whitespace() || c == '/');
        let prefix = end.trim_end_matches(|c: char| !c.is_whitespace() && c != '/');
        text.truncate(prefix.len());
    } else if bs {
        text.pop();
    } else {
        return false;
    }
    true
}
fn fuzzy(s: &str, q: &str) -> bool {
    let s = s.to_lowercase();
    q.to_lowercase().split_whitespace().all(|word| {
        let mut it = s.chars();
        word.chars().all(|c| it.any(|v| v == c))
    })
}
fn rate(v: Option<u64>) -> String {
    let Some(n) = v else {
        return "    —    ".into();
    };
    let mut v = n as f64;
    for unit in [" B", "KB", "MB", "GB", "TB"] {
        if v < 999.5 {
            return if v < 9.95 && unit != " B" {
                format!("{v:>4.1} {unit}/s")
            } else {
                format!("{v:>4.0} {unit}/s")
            };
        }
        v /= 1000.;
    }
    " >99 TB/s".into()
}
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Column {
    #[default]
    Original,
    Session,
    Project,
    Host,
    Agent,
    Activity,
    Visited,
    Status,
}
impl Column {
    fn key(self, t: &Tab) -> (u64, String) {
        match self {
            Self::Original => (0, String::new()),
            Self::Session => (0, t.task.to_lowercase()),
            Self::Host => (0, t.host.to_lowercase()),
            Self::Project => (0, basename(&t.cwd).to_lowercase()),
            Self::Agent => (0, t.program.to_lowercase()),
            Self::Activity => (t.activity, String::new()),
            Self::Visited => (t.visited, String::new()),
            Self::Status => (
                match t.state.as_str() {
                    "Needs approval" => 0,
                    "Needs input" => 1,
                    "Sign in" | "Setup" | "Check setup" => 2,
                    "Review" => 3,
                    "Working" => 4,
                    "Warming" => 5,
                    "Ready" => 6,
                    "Idle" => 7,
                    _ => 8,
                },
                t.state.to_lowercase(),
            ),
        }
    }
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct Appearance {
    compact: bool,
    stripes: bool,
    order: Column,
    reverse: bool,
    collapsed: bool,
}
impl Appearance {
    fn path() -> PathBuf {
        native::root().join("appearance.toml")
    }
    fn read() -> Self {
        fs::read_to_string(Self::path())
            .ok()
            .and_then(|data| toml::from_str(&data).ok())
            .unwrap_or(Self {
                order: Column::Visited,
                reverse: true,
                ..Self::default()
            })
    }
}
type PendingFeed = Receiver<Result<(Snapshot, Receiver<Update>)>>;
pub struct Picker {
    pub combined: bool,
    pub after_setup: Option<String>,
    names: [String; 2],
    other: Snapshot,
    pub previous: Option<(bool, String, u16)>,
    pub initial_question: Option<String>,
    pub window_rank: std::collections::HashMap<(bool, String, u16), u32>,
    other_feed: Option<Receiver<Update>>,
    pending: Option<PendingFeed>,
    tools: tools::Tools,
    appearance: Appearance,
    pub change_location: bool,
    open_tool: Option<&'static str>,
    data: Snapshot,
    demo: bool,
    side: bool,
    inbox: bool,
    chosen: String,
    new_local: bool,
    other_choice: String,
    other_preference_pending: bool,
    query: String,
    pos: usize,
    start: usize,
    monitors: [hosts::Monitor; 2],
    activity: Option<hosts::Activity>,
    stats_only: bool,
    local_meter: Option<monitor::Sampler>,
    offline: bool,
    targets: Vec<(Rect, Action)>,
    hovered: Option<Action>,
    born: Instant,
    motion: bool,
    tabs: bool,
    active: String,
    page: usize,
    reconnect: bool,
}
impl Picker {
    pub fn new(mut data: Snapshot, demo: bool, side: bool) -> Self {
        let pref = if demo {
            String::new()
        } else {
            fs::read_to_string(state().join("agent")).unwrap_or_default()
        };
        let chosen = data
            .agents
            .iter()
            .find(|a| a.id == pref.trim() && a.installed)
            .or_else(|| data.agents.iter().find(|a| a.installed))
            .map(|a| a.id.clone())
            .unwrap_or_default();
        let active = if side && !demo {
            client::active_port().unwrap_or_default()
        } else {
            String::new()
        };
        let names = Self::hosts(demo);
        if !demo {
            client::apply_visits(&mut data.tabs, native::active());
        }
        for t in &mut data.tabs {
            if demo {
                t.visited = t.activity.saturating_mul(1_000_000);
            }
            t.local = native::active();
            t.host = names[t.local as usize].clone();
        }
        Self {
            combined: false,
            after_setup: None,
            names,
            other: Snapshot::default(),
            previous: None,
            initial_question: None,
            window_rank: Default::default(),
            other_feed: None,
            pending: None,
            tools: tools::Tools::start(demo, side),
            appearance: if demo {
                Appearance::default()
            } else {
                Appearance::read()
            },
            change_location: false,
            open_tool: None,
            data,
            demo,
            side,
            inbox: false,
            chosen,
            new_local: native::active(),
            other_choice: String::new(),
            other_preference_pending: false,
            query: String::new(),
            pos: 0,
            start: 0,
            monitors: hosts::monitors(demo),
            activity: None,
            stats_only: false,
            local_meter: None,
            offline: false,
            targets: vec![],
            hovered: None,
            born: Instant::now(),
            motion: !side && env::var_os("DEV_REDUCE_MOTION").is_none(),
            tabs: !demo && client::tabs_enabled(),
            active,
            page: 1,
            reconnect: false,
        }
    }
    pub fn start_inbox(&mut self, offline: bool) {
        self.inbox = true;
        self.offline = offline;
        if offline {
            self.monitors[native::active() as usize].lost = true;
        }
    }
    pub fn start_stats(&mut self, local: bool) {
        self.stats_only = true;
        self.activity = Some(hosts::Activity::new(local));
    }
    fn update(&mut self, data: Snapshot) {
        self.receive(native::active(), data)
    }
    fn order_by(&mut self, col: Column) -> Result<()> {
        let selected = self.rows().get(self.pos).cloned();
        let mut next = self.appearance;
        (next.order, next.reverse) = match col {
            Column::Original => (Column::Original, false),
            _ if col != next.order => (col, matches!(col, Column::Activity | Column::Visited)),
            _ if next.reverse == (matches!(col, Column::Activity | Column::Visited)) => {
                (col, !next.reverse)
            }
            _ => (Column::Original, false),
        };
        if !self.demo {
            private(&Appearance::path(), toml::to_string(&next)?.as_bytes())?;
        }
        self.appearance = next;
        if let Some(row) = selected
            && let Some(i) = self.rows().iter().position(|r| *r == row)
        {
            self.pos = i;
        }
        Ok(())
    }
    fn attention(&self) -> usize {
        self.all().filter(|t| t.attention).count()
            + self.tools.reading.questions.as_ref().map_or(0, |q| q.len())
    }
    fn refresh_tools(&mut self) -> bool {
        let Some(new) = self.tools.latest() else {
            return false;
        };
        let changed = self.inbox && new.questions != self.tools.reading.questions;
        let old = if changed {
            self.rows().get(self.pos).cloned()
        } else {
            None
        };
        self.tools.reading = new;
        if let Some(row) = old
            && let Some(pos) = self.rows().iter().position(|r| *r == row)
        {
            self.pos = pos;
        }
        changed
    }
    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        if !self.inbox && self.query.is_empty() {
            rows.push(Row::New)
        }
        enum Item<'a> {
            Session(&'a Tab),
            Question(&'a tools::Question),
        }
        let mut items = self
            .all()
            .filter(|t| !self.inbox || t.attention)
            .map(Item::Session)
            .collect::<Vec<_>>();
        if self.inbox {
            items.extend(self.tools.questions().map(Item::Question));
        }
        let order = self.appearance.order;
        if matches!(order, Column::Activity | Column::Visited) {
            items.sort_by_key(|item| {
                let time = match item {
                    Item::Session(t) if order == Column::Visited => t.visited,
                    Item::Session(t) => t.activity,
                    Item::Question(q) if order == Column::Visited => {
                        q.asked.saturating_mul(1_000_000)
                    }
                    Item::Question(q) => q.asked,
                };
                let rank = match item {
                    Item::Session(t)
                        if order == Column::Visited
                            && time == 0
                            && !self.window_rank.is_empty() =>
                    {
                        self.window_rank
                            .get(&(t.local, t.target.clone(), t.port))
                            .copied()
                    }
                    _ => None,
                };
                (
                    time == 0,
                    if self.appearance.reverse { !time } else { time },
                    rank.map(|n| if self.appearance.reverse { n } else { !n })
                        .unwrap_or(u32::MAX),
                )
            });
        } else if order != Column::Original {
            let key = |item: &Item<'_>| match item {
                Item::Session(t) => order.key(t),
                Item::Question(q) => q.key(order),
            };
            if self.appearance.reverse {
                items.sort_by_cached_key(|item| std::cmp::Reverse(key(item)));
            } else {
                items.sort_by_cached_key(key);
            }
        }
        for item in items {
            match item {
                Item::Session(t)
                    if self.query.split_whitespace().all(|word| {
                        t.host.to_lowercase().contains(&word.to_lowercase())
                            || fuzzy(
                                &format!(
                                    "{} {} {} {} {}",
                                    t.task,
                                    t.program,
                                    t.cwd,
                                    t.number(),
                                    t.state
                                ),
                                word,
                            )
                    }) =>
                {
                    rows.push(Row::Session(t.key()))
                }
                Item::Question(q)
                    if self.query.is_empty()
                        || fuzzy(
                            &format!("{} {} {} question", q.title, q.sender, q.topic),
                            &self.query,
                        ) =>
                {
                    rows.push(Row::Question(q.id.clone()))
                }
                _ => {}
            }
        }
        if !self.inbox && !self.query.is_empty() {
            for local in [self.new_local, !self.new_local] {
                let host = &self.names[local as usize];
                for a in &self.catalog(local).agents {
                    let label = format!("{} {} new", a.name, a.id);
                    if a.installed
                        && self.query.split_whitespace().all(|q| {
                            fuzzy(&label, q)
                                || (self.combined
                                    && host.to_lowercase().contains(&q.to_lowercase()))
                        })
                    {
                        rows.push(Row::Agent(a.id.clone(), local));
                    }
                }
            }
        }
        rows
    }
    fn tab(&self, id: &str) -> &Tab {
        self.all().find(|t| t.key() == id).unwrap()
    }
    fn card(&self, key: &str) -> Option<&Card> {
        self.data
            .agents
            .iter()
            .chain(&self.other.agents)
            .find(|a| a.id == key && a.installed)
            .or_else(|| self.data.agents.iter().find(|a| a.id == key))
    }
    // The agent dropdown is a click target inside the first row. Hover
    // belongs to the enclosing row even when the dropdown receives clicks.
    fn hit(&self, column: u16, row: u16) -> Option<Action> {
        self.targets
            .iter()
            .rev()
            .find(|(r, _)| r.contains((column, row).into()))
            .map(|p| p.1)
    }
    fn hover(&mut self, column: u16, row: u16) {
        self.hovered = self.hit(column, row);
        if let Some((_, Action::At(i))) = self
            .targets
            .iter()
            .find(|(r, a)| matches!(a, Action::At(_)) && r.contains((column, row).into()))
        {
            self.pos = *i;
        }
    }
    fn draw(&mut self, f: &mut Frame, rows: &[Row]) {
        let area = f.area();
        let (cols, lines) = (area.width, area.height);
        paint(f, area, BG);
        self.targets.clear();
        if cols < 20 || lines < 8 {
            line(f, 0, 0, cols, "Expand terminal", DIM);
            return;
        }
        let dense = self.appearance.compact;
        let compact = self.side || cols < 58;
        let frame = Surface::new(area, compact, self.demo);
        let Surface {
            x,
            w,
            top,
            bottom: base,
        } = frame;
        let double = self.combined && !self.appearance.collapsed && !compact && lines >= 12;
        let bottom = base - u16::from(double);
        let roomy = lines >= 18 && !compact;
        let search = top + if roomy && !dense { 3 } else { 2 };
        let first = if roomy && dense {
            search + 4
        } else if roomy {
            search + 5
        } else {
            search + 2
        };
        let stride = if lines < 18 || dense { 1 } else { 2 };
        let page = ((bottom - first).max(1) / stride).max(1) as usize;
        self.page = page;
        self.pos = self.pos.min(rows.len().saturating_sub(1));
        self.start = self
            .start
            .min(self.pos)
            .max((self.pos + 1).saturating_sub(page))
            .min(rows.len().saturating_sub(page));
        let attention = self.attention();
        let queue_unknown = self.tools.queue && self.tools.reading.questions.is_none();
        let count = if self.inbox || !self.query.is_empty() {
            rows.len()
        } else {
            self.all().count()
        };
        let title = if self.inbox {
            "Inbox"
        } else if self.demo && self.combined {
            "Tour"
        } else {
            "Sessions"
        };
        frame.brand(f, if compact { "" } else { title }, count);
        let menu = frame.actions(f, compact, self.hovered == Some(Action::Menu));
        let mx = menu.x;
        self.targets
            .push((Rect::new(mx, 0, menu.width, top + 1), Action::Menu));
        let inbox = if self.inbox {
            if compact {
                "All".to_owned()
            } else {
                "All sessions".to_owned()
            }
        } else {
            format!("Inbox  {attention}{}", if queue_unknown { "+" } else { "" })
        };
        let ix = mx.saturating_sub(if compact { 10 } else { 16 });
        if !compact && ix >= x + 44 {
            let link = if self.inbox && self.tools.queue {
                Some((Action::History, "History".into()))
            } else if self.tools.meter {
                Some((Action::Drawdown, self.tools.reading.label()))
            } else {
                None
            };
            if let Some((action, label)) = link {
                let left = ix - 15;
                line(
                    f,
                    left,
                    top,
                    14,
                    &label,
                    if self.hovered == Some(action) {
                        MINT
                    } else {
                        SOFT
                    },
                );
                self.targets.push((Rect::new(left, 0, 14, top + 1), action));
            }
        }
        if ix >= x + 8 {
            line(
                f,
                ix,
                top,
                mx - ix - 1,
                &inbox,
                if self.hovered == Some(Action::Inbox) {
                    MINT
                } else if attention > 0 && !self.inbox {
                    GOLD
                } else {
                    SOFT
                },
            );
            self.targets
                .push((Rect::new(ix, 0, mx - ix - 1, top + 1), Action::Inbox));
        }
        let hint = if compact {
            "Search…"
        } else if self.inbox {
            if queue_unknown {
                "Search inbox…   ·   Queue unavailable"
            } else {
                "Search inbox…"
            }
        } else {
            "Search sessions and agents…"
        };
        let counter = if rows.len() > page {
            format!("{} / {}", self.pos + 1, rows.len())
        } else {
            String::new()
        };
        let border = u16::from(roomy && !dense);
        frame.search(
            f,
            Rect::new(x, search - border, w, 1 + 2 * border),
            &self.query,
            hint,
            !self.query.is_empty(),
            &counter,
        );
        let today = chrono::Local::now().date_naive();
        let full_date = w >= 104 && !compact;
        let time_width = if full_date { 15 } else { 8 };
        let project = full_date && (!self.inbox || w >= 120);
        let agent_width = if w >= 120 {
            17
        } else if w >= 74 {
            14
        } else {
            12
        };
        let status_width = if w >= 74 { 16 } else { 11 };
        let time_x = w.saturating_sub(status_width + time_width + 2);
        let agent_x = time_x.saturating_sub(agent_width);
        let show_host = w >= 66 && !compact;
        let host_x = if !show_host {
            agent_x
        } else if w >= 116 {
            agent_x - 21
        } else if w >= 89 {
            agent_x - 15
        } else {
            agent_x - 11
        };
        let project_x = if project { host_x - 13 } else { host_x };
        let task_x = if compact { 4 } else { 6 };
        let task_end = if compact && dense && w >= 27 {
            w - 6
        } else if compact {
            w - 1
        } else {
            project_x - 2
        };
        if roomy {
            let y = first - 2;
            for (col, offset, end, title) in [
                (
                    Column::Session,
                    task_x,
                    project_x,
                    if self.inbox { "ITEM" } else { "SESSION" },
                ),
                (
                    Column::Project,
                    project_x,
                    host_x,
                    if self.inbox { "CONTEXT" } else { "PROJECT" },
                ),
                (Column::Host, host_x, agent_x, "HOST"),
                (Column::Agent, agent_x, time_x, "AGENT"),
                (
                    if self.appearance.order == Column::Activity {
                        Column::Activity
                    } else {
                        Column::Visited
                    },
                    time_x,
                    w - status_width,
                    if !full_date {
                        "TIME"
                    } else if self.appearance.order == Column::Activity {
                        "LAST ACTIVE"
                    } else if self.inbox {
                        "VISIT / ASK"
                    } else {
                        "LAST VISITED"
                    },
                ),
                (Column::Status, w - 10, w, "STATUS"),
            ] {
                if end <= offset {
                    continue;
                }
                let active = self.appearance.order == col;
                let tone = if active || self.hovered == Some(Action::Sort(col)) {
                    MINT
                } else {
                    DIM
                };
                let hit_start = if col == Column::Status {
                    w - status_width
                } else {
                    offset
                };
                self.targets.push((
                    Rect::new(x + hit_start, y, end - hit_start, 1),
                    Action::Sort(col),
                ));
                let label = if active {
                    format!(
                        "{title} {}",
                        if self.appearance.reverse {
                            "↓"
                        } else {
                            "↑"
                        }
                    )
                } else {
                    title.to_string()
                };
                let left = if col == Column::Status {
                    w - 2 - Line::from(label.as_str()).width() as u16
                } else {
                    offset
                };
                line(f, x + left, y, end - left, &label, tone);
            }
        }
        if rows.is_empty() {
            line(
                f,
                x + 2,
                first,
                w - 3,
                if self.inbox && queue_unknown {
                    "Question queue unavailable. No matching sessions."
                } else if self.inbox && self.offline {
                    "Session feed offline. No matching questions."
                } else if self.inbox && self.query.is_empty() {
                    "Nothing needs you right now."
                } else {
                    "No matching sessions"
                },
                DIM,
            );
        }
        let mut last = first;
        for (i, row) in rows.iter().enumerate().skip(self.start).take(page) {
            let y = first + (i - self.start) as u16 * stride;
            let focus = self.pos == i;
            let local = match row {
                Row::Agent(_, local) => *local,
                Row::Session(id) => self.tab(id).local,
                Row::New | Row::Question(_) => self.new_local,
            };
            let question = match row {
                Row::Question(id) => self.tools.question(id),
                _ => None,
            };
            let is_launcher = matches!(row, Row::New);
            let host_label = &self.names[local as usize];
            let (name, folder, agent, state, active) = match row {
                Row::Session(id) => {
                    let t = self.tab(id);
                    (
                        if t.unread > 0 {
                            format!("✉ {}  {}", t.unread, t.task)
                        } else {
                            t.task.clone()
                        },
                        basename(&t.cwd),
                        t.program.clone(),
                        t.state.clone(),
                        t.port.to_string() == self.active,
                    )
                }
                Row::Question(_) => {
                    let Some(q) = question else { continue };
                    (
                        q.title.clone(),
                        q.topic.clone(),
                        q.sender.clone(),
                        "Question".into(),
                        false,
                    )
                }
                Row::New | Row::Agent(..) => {
                    let key = if let Row::Agent(k, _) = row {
                        k
                    } else {
                        &self.chosen
                    };
                    let catalog = self.catalog(local);
                    let card = catalog.agents.iter().find(|a| a.id == *key);
                    let label = card
                        .or_else(|| self.card(key))
                        .map_or("Agent", |a| a.name.as_str());
                    let status =
                        if local != native::active() && !self.demo && self.other_feed.is_none() {
                            if self.pending.is_some() {
                                "Connecting…"
                            } else if self.monitors[local as usize].lost {
                                "Reconnect"
                            } else {
                                "Set up…"
                            }
                        } else {
                            card.filter(|a| a.installed)
                                .map_or("Choose agent", |a| a.state.as_str())
                        };
                    let title = if matches!(row, Row::New) && !compact {
                        "New session".to_owned()
                    } else {
                        format!("New {label}")
                    };
                    (
                        title,
                        basename(&catalog.workspace),
                        label.to_owned(),
                        status.to_owned(),
                        false,
                    )
                }
            };
            let new = matches!(row, Row::New | Row::Agent(..));
            let (mark, color) = match state.as_str() {
                "Question" => (
                    "?",
                    if question.is_some_and(|q| q.blocking) {
                        CORAL
                    } else {
                        GOLD
                    },
                ),
                "Working" => ("●", MINT),
                "Ready" => ("○", MINT),
                "Review" => ("◇", GOLD),
                "Needs approval" | "Needs input" | "Setup" | "Sign in" | "Check setup" => {
                    ("!", GOLD)
                }
                "Warming" => ("◌", SOFT),
                _ => ("○", DIM),
            };
            let h = if compact { stride } else { 1 };
            let rec = Rect::new(x, y, w, h);
            // Include the spacer in the hit area. Fast pointer moves can skip
            // the single painted line, especially on the way up the list.
            self.targets
                .push((Rect::new(x, y, w, stride), Action::At(i)));
            if focus {
                paint(f, rec, ACTIVE);
            } else if self.appearance.stripes && i % 2 == 1 {
                paint(f, rec, STRIPE);
            }
            if focus || active {
                for r in y..y + h {
                    line(f, x, r, 1, "▎", MINT);
                }
            }
            line(
                f,
                x + task_x - 3,
                y,
                1,
                if new { "+" } else { mark },
                if new { MINT } else { color },
            );
            let title_color = if focus {
                FG
            } else if state == "Idle" {
                SOFT
            } else {
                TEXT
            };
            let row_end = if compact && !new && w >= 27 {
                task_end - 6
            } else {
                task_end
            };
            let inline_host = new && self.combined && !show_host;
            let host_width = if inline_host {
                ((task_end - task_x) / 2).min(22)
            } else {
                0
            };
            line(
                f,
                x + task_x,
                y,
                row_end - task_x - host_width,
                &name,
                title_color,
            );
            if inline_host || (show_host && new && self.combined) {
                let (left, width) = if inline_host {
                    (task_end - host_width, host_width)
                } else {
                    (host_x, agent_x - host_x - 1)
                };
                let left = x + left;
                if is_launcher {
                    self.targets
                        .push((Rect::new(left, y, width, 1), Action::NextHost));
                    line(f, left, y, 2, "↔", MINT);
                }
                let offset = if is_launcher { 2 } else { 0 };
                line(
                    f,
                    left + offset,
                    y,
                    width - offset,
                    host_label,
                    if focus { MINT } else { SOFT },
                );
            }
            if focus {
                f.buffer_mut().set_style(
                    Rect::new(x + task_x, y, task_end - task_x, 1),
                    Style::new().bold(),
                );
            }
            let time = match row {
                Row::Session(id) if self.appearance.order == Column::Activity => {
                    Some(self.tab(id).activity)
                }
                Row::Session(id) => Some(self.tab(id).visited / 1_000_000),
                _ => question.map(|q| q.asked),
            };
            if let Some(time) = time
                && (!compact || w >= 27)
            {
                let text = activity_label(time, today, full_date);
                let (offset, width) = if compact {
                    (row_end + 1, 5)
                } else {
                    (time_x, time_width - 1)
                };
                line(
                    f,
                    x + offset,
                    y,
                    width,
                    &text,
                    if focus { FG } else { SOFT },
                );
            }
            if compact {
                if dense && w >= 27 {
                    let tag = if new {
                        String::from(" + ")
                    } else {
                        agent.chars().take(3).collect::<String>()
                    };
                    line(f, x + w - 4, y, 3, &tag, if focus { MINT } else { DIM });
                } else if h == 2 {
                    let sub = if new {
                        format!("{}  ·  {}", folder, state)
                    } else {
                        if let Row::Session(id) = row {
                            format!("{}  ·  {agent}  ·  {state}", self.tab(id).host)
                        } else {
                            format!("{agent}  ·  {state}")
                        }
                    };
                    line(
                        f,
                        x + task_x,
                        y + 1,
                        w - task_x - 1,
                        &sub,
                        if color == GOLD { GOLD } else { DIM },
                    );
                }
            } else {
                if show_host && !(new && self.combined) {
                    let host = match row {
                        Row::Session(id) => self.tab(id).host.as_str(),
                        Row::Question(_) => "—",
                        _ => &self.names[native::active() as usize],
                    };
                    line(
                        f,
                        x + host_x,
                        y,
                        agent_x - host_x - 1,
                        host,
                        if focus { FG } else { SOFT },
                    );
                }
                if project {
                    line(
                        f,
                        x + project_x,
                        y,
                        host_x - project_x - 1,
                        &folder,
                        if focus { SOFT } else { DIM },
                    );
                }
                let label = if matches!(row, Row::New) {
                    format!("{agent} ▾")
                } else {
                    agent
                };
                line(
                    f,
                    x + agent_x,
                    y,
                    agent_width - 1,
                    &label,
                    if focus { FG } else { SOFT },
                );
                if matches!(row, Row::New) {
                    self.targets.push((
                        Rect::new(x + agent_x, y, agent_width - 1, 1),
                        Action::Agents,
                    ));
                }
                let status = if status_width < 16 && state == "Needs approval" {
                    "Approval"
                } else {
                    &state
                };
                let len = Line::from(status).width().min(status_width as usize) as u16;
                line(f, x + w - 2 - len, y, len, status, color);
            }
            last = y + h;
        }
        if !compact && last + 3 < bottom {
            let elapsed = if self.motion {
                self.born.elapsed().as_secs_f32()
            } else {
                0.
            };
            for (index, (dx, dy)) in [(8, 2), (32, 4), (54, 1), (75, 3), (91, 6), (64, 7)]
                .iter()
                .enumerate()
            {
                if *dx >= w || bottom < dy + 1 || bottom - dy <= last {
                    continue;
                }
                let glow = (8.0 * (1. + (elapsed * 0.55 + index as f32 * 2.1).sin())) as u8;
                line(
                    f,
                    x + dx,
                    bottom - dy,
                    1,
                    "·",
                    Color::Rgb(30 + glow, 56 + glow, 70 + glow),
                );
            }
        }
        if !compact && last + 1 < bottom && self.query.is_empty() && !self.inbox {
            let tip = if self.demo && self.combined {
                Some("Tour   ·   ← → Change host    Tab Cycle agent    Enter Try    Esc Exit")
            } else if !self.demo && self.all().next().is_none() {
                Some("Select New session to begin. Close the tab and run dev to return.")
            } else {
                None
            };
            if let Some(tip) = tip {
                line(f, x + task_x, last + 1, w - task_x, tip, DIM);
            }
        }
        if compact && self.offline {
            line(f, x + 1, bottom, w - 2, "Offline", CORAL);
        } else if compact {
            line(
                f,
                x + 1,
                bottom,
                w - 2,
                &format!(
                    "{count} {}",
                    if self.inbox || !self.query.is_empty() {
                        "shown"
                    } else {
                        "sessions"
                    }
                ),
                DIM,
            );
        } else {
            self.draw_hosts(f, x, bottom, w, double);
        }
    }

    fn workflows(&self, local: bool, tab: Option<&Tab>) -> Vec<MenuItem> {
        let adapters = self
            .catalog(local)
            .agents
            .iter()
            .filter(|a| a.installed && a.tasks)
            .count();
        let mut items = Vec::new();
        if adapters >= 2 {
            items.push((Action::Parallel, "Run in parallel…", "Ctrl P"));
        }
        if let Some(t) = tab {
            if !t.tree.is_empty() {
                items.push((Action::Compare, "Compare changes", "Ctrl D"));
            }
            if adapters > 0 {
                items.push((Action::Handoff, "Hand off to…", "Ctrl G"));
            }
        }
        items
    }

    fn action(
        &mut self,
        term: &mut Screen,
        action: Action,
        row: Option<&Row>,
    ) -> Result<Option<Value>> {
        let tab = if let Some(Row::Session(id)) = row {
            Some(self.tab(id).clone())
        } else {
            None
        };
        let launch_host = match row {
            Some(Row::Agent(_, local)) => *local,
            _ => self.new_local,
        };
        let owner = tab.as_ref().map_or(launch_host, |t| t.local);
        let select = |picker: &Self, tasks: bool| -> Vec<(String, Color)> {
            picker
                .catalog(if tasks { owner } else { picker.new_local })
                .agents
                .iter()
                .filter(|a| !tasks || a.tasks && a.installed)
                .map(|a| {
                    (
                        format!("{:<18} {:<12} {}/{} warm", a.name, a.state, a.ready, a.warm),
                        if a.state == "Ready" {
                            SOFT
                        } else if matches!(a.state.as_str(), "Sign in" | "Check setup" | "Setup") {
                            GOLD
                        } else {
                            DIM
                        },
                    )
                })
                .collect()
        };
        match action {
            Action::NextHost => self.flip_host(),
            Action::Location if !self.demo && !self.side => {
                self.after_setup = None;
                self.change_location = true;
            }
            Action::Location => {}
            Action::Host(_) | Action::Hosts => {
                let local = match action {
                    Action::Host(local) => local,
                    _ => native::active(),
                };
                if !self.demo && env::var_os("TMUX").is_some() {
                    self.open_tool = Some(if local { "stats-local" } else { "stats-remote" });
                } else {
                    self.activity = Some(hosts::Activity::new(local))
                }
            }
            Action::Collapse => {
                self.appearance.collapsed = !self.appearance.collapsed;
                if !self.demo {
                    private(
                        &Appearance::path(),
                        toml::to_string(&self.appearance)?.as_bytes(),
                    )?;
                }
            }
            Action::Sort(c) => self.order_by(c)?,
            Action::History => {
                if desk::show(term, desk::Report::History, self.demo, true)? == desk::Exit::Sessions
                {
                    self.home();
                }
                self.tools.request_refresh();
            }
            Action::Drawdown => self.open_tool = Some("drawdown"),
            Action::Order => {
                let cols = [
                    Column::Original,
                    Column::Session,
                    Column::Project,
                    Column::Host,
                    Column::Agent,
                    Column::Status,
                    Column::Visited,
                    Column::Activity,
                ];
                let options = options_for(&[
                    "Original order",
                    "Session",
                    "Project",
                    "Host",
                    "Agent",
                    "Status · attention first",
                    "Last visited · newest first",
                    "Last active · newest first",
                ]);
                let current = cols
                    .iter()
                    .position(|c| *c == self.appearance.order)
                    .unwrap_or(0);
                let index = choose(
                    self,
                    term,
                    "Sort by · select again to reverse or reset",
                    &options,
                    current,
                )?;
                self.order_by(cols[index])?;
            }
            Action::Appearance => {
                let options = options_for(&[
                    if self.appearance.compact {
                        "Use spacious rows"
                    } else {
                        "Use compact rows"
                    },
                    if self.appearance.stripes {
                        "Hide zebra stripes"
                    } else {
                        "Show zebra stripes"
                    },
                    if self.tabs {
                        "Hide side tabs"
                    } else {
                        "Show side tabs"
                    },
                    if self.appearance.collapsed {
                        "Expand host stats"
                    } else {
                        "Collapse host stats"
                    },
                ]);
                let choice = choose(self, term, "Appearance", &options, 0)?;
                return self.action(
                    term,
                    [
                        Action::Density,
                        Action::Stripes,
                        Action::Tabs,
                        Action::Collapse,
                    ][choice],
                    row,
                );
            }
            Action::Density | Action::Stripes => {
                let mut next = self.appearance;
                if action == Action::Density {
                    next.compact = !next.compact
                } else {
                    next.stripes = !next.stripes
                }
                if !self.demo {
                    private(&Appearance::path(), toml::to_string(&next)?.as_bytes())?;
                }
                self.appearance = next;
                self.hovered = None;
            }
            Action::Workflows => {
                let items = self.workflows(owner, tab.as_ref());
                let next = menu_action(self, term, "Workflows", &items)?;
                return self.action(term, next, row);
            }
            Action::Menu => {
                let mut items = Vec::new();
                let heading = if let Some(t) = &tab {
                    items.push((Action::At(self.pos), "Open session", "Enter"));
                    items.push((Action::Details, "Session details", ""));
                    format!("{}  ·  {}", t.number(), t.task)
                } else {
                    if row.is_some() {
                        let label = if matches!(row, Some(Row::Question(_))) {
                            "Read question"
                        } else {
                            "Open"
                        };
                        items.push((Action::At(self.pos), label, "Enter"));
                    }
                    if matches!(row, Some(Row::New)) && self.combined {
                        items.push((Action::NextHost, "Change host", "← →"));
                    }
                    "Actions".into()
                };
                if !matches!(row, Some(Row::Question(_)))
                    && !self.workflows(owner, tab.as_ref()).is_empty()
                {
                    items.push((Action::Workflows, "Workflows…", ""));
                }
                if self.inbox && self.tools.queue {
                    items.push((Action::History, "Question history…", ""));
                }
                if !self.demo && !self.side {
                    items.push((Action::Drawdown, "Drawdown…", ""));
                }
                items.extend([
                    (Action::Agents, "Choose agent…", "Ctrl A"),
                    (Action::Home, "Session picker", "Ctrl K"),
                    (
                        Action::Inbox,
                        if self.inbox { "All sessions" } else { "Inbox" },
                        "Ctrl O",
                    ),
                    (Action::Appearance, "Appearance…", ""),
                    (Action::Hosts, "Host activity…", ""),
                    (Action::Order, "Sort by…", "Ctrl S"),
                    (Action::Refresh, "Refresh", "Ctrl R"),
                ]);
                if !self.demo && !self.side {
                    items.push((
                        Action::Location,
                        if native::active() {
                            "Switch to SSH…"
                        } else if cfg!(target_os = "macos") {
                            "Switch to this Mac…"
                        } else {
                            "Switch to local…"
                        },
                        "Ctrl L",
                    ));
                }
                if !matches!(row, Some(Row::Question(_))) && self.all().next().is_some() {
                    items.push((
                        Action::Close,
                        if tab.is_some() {
                            "Close session…"
                        } else {
                            "Close a session…"
                        },
                        "Ctrl X",
                    ));
                }
                let next = menu_action(self, term, &heading, &items)?;
                return self.action(term, next, row);
            }
            Action::Details => {
                if let Some(t) = tab {
                    let mail = if t.unread > 0 {
                        format!("\nAgent mail    {} waiting · dev agents inbox", t.unread)
                    } else {
                        String::new()
                    };
                    info(
                        self,
                        term,
                        &format!("{}  ·  {}   {}", t.host, t.number(), t.task),
                        &format!(
                            "{}   ·   {}   ·   {}\n\n{}\nLast active   {}\nPreview       localhost:{}{mail}",
                            t.program,
                            t.state,
                            if t.attached { "Attached" } else { "Detached" },
                            t.cwd,
                            activity_time(t.activity).map_or_else(
                                || "Unknown".to_owned(),
                                |dt| dt.format("%Y-%m-%d %H:%M:%S %:z").to_string()
                            ),
                            t.port
                        ),
                    )?;
                }
            }

            Action::Refresh => {
                self.tools.request_refresh();
                if !self.demo && self.combined && self.pending.is_none() && native::ready() {
                    self.connect_other();
                }
                if self.offline {
                    self.reconnect = true;
                } else {
                    self.refresh()?;
                }
            }
            Action::Home => self.home(),
            Action::Inbox => {
                if !self.inbox {
                    self.tools.request_refresh();
                }
                self.inbox = !self.inbox;
                self.reset();
            }
            Action::Cycle => {
                let keys = self
                    .catalog(self.new_local)
                    .agents
                    .iter()
                    .filter(|a| a.installed)
                    .map(|a| a.id.clone())
                    .collect::<Vec<_>>();
                if !keys.is_empty() {
                    self.chosen = keys[(keys.iter().position(|k| k == &self.chosen).unwrap_or(0)
                        + 1)
                        % keys.len()]
                    .clone();
                }
                self.inbox = false;
                self.reset();
            }
            Action::Tabs => {
                self.tabs = !self.tabs;
                if !self.demo {
                    client::enable_tabs(self.tabs)?;
                    client::toggle_current(self.tabs)?;
                }
                if !self.side {
                    info(
                        self,
                        term,
                        "Side tabs",
                        if self.tabs {
                            "Enabled in local tmux windows at least 94 columns wide."
                        } else {
                            "Disabled for new connections. Press Ctrl-T inside a sidebar to hide it."
                        },
                    )?;
                }
            }
            Action::Agents => {
                let local = launch_host;
                if local != self.new_local {
                    self.flip_host();
                }
                if local != native::active() && !self.demo && self.other_feed.is_none() {
                    if local && !native::ready() {
                        self.change_location = true;
                        return Ok(None);
                    }
                    self.ensure_connected(local)?;
                }
                let mut options = select(self, false);
                options.push(("+ Add agent".into(), MINT));
                let i = choose(
                    self,
                    term,
                    "Choose an agent",
                    &options,
                    self.catalog(local)
                        .agents
                        .iter()
                        .position(|a| a.id == self.chosen)
                        .unwrap_or(0),
                )?;
                if let Some(a) = self.catalog(local).agents.get(i) {
                    ensure!(a.installed, "Install this command on the host first.");
                    self.chosen = a.id.clone();
                } else {
                    ensure!(!self.demo, "Demo only");
                    let name = input(self, term, "Agent name", "", "")?;
                    let command = input(
                        self,
                        term,
                        "Agent command",
                        "Use a trusted executable and literal arguments. Keep credentials out of the command.",
                        "",
                    )?;
                    let warm = choose(
                        self,
                        term,
                        "Warm terminals",
                        &options_for(&["None", "One", "Two", "Three", "Four"]),
                        1,
                    )?;
                    let positional = choose(
                        self,
                        term,
                        "Task support",
                        &options_for(&["Interactive sessions only", "Accept a task after --"]),
                        0,
                    )? == 1;
                    confirm(
                        self,
                        term,
                        &format!("Add agent on {}", self.names[local as usize]),
                        &format!("{name}\n{command}\n{warm} spares will start automatically."),
                    )?;
                    let response = native::at(local, || {
                        client::rpc(
                            json!({"action":"add","name":name,"command":command,"warm":warm,"positional":positional}),
                        )
                    })?;
                    self.chosen = text(&response, "chosen");
                    let data = native::at(local, || client::rpc(json!({"action":"refresh"})))?;
                    self.receive(local, serde_json::from_value(data)?);
                }
                self.inbox = false;
                self.reset();
            }
            Action::Parallel => {
                if !self.demo && owner && !native::ready() {
                    self.change_location = true;
                    return Ok(None);
                }
                if !self.demo {
                    self.ensure_connected(owner)?;
                }
                let agents = self
                    .catalog(owner)
                    .agents
                    .iter()
                    .filter(|a| a.tasks && a.installed)
                    .collect::<Vec<_>>();
                let mut chosen = Vec::<String>::new();
                let mut pos = 0;
                loop {
                    let mut opts = agents
                        .iter()
                        .map(|a| {
                            (
                                format!(
                                    "{}  {:<20} {}",
                                    if chosen.contains(&a.id) { "●" } else { "○" },
                                    a.name,
                                    a.state
                                ),
                                rgb(&a.color),
                            )
                        })
                        .collect::<Vec<_>>();
                    opts.push(("Continue →".into(), MINT));
                    pos = choose(self, term, "Parallel  /  select 2–6 agents", &opts, pos)?;
                    let Some(a) = agents.get(pos) else {
                        ensure!(
                            (2..=6).contains(&chosen.len()),
                            "Choose 2–6 different agents."
                        );
                        break;
                    };
                    if chosen.contains(&a.id) {
                        chosen.retain(|k| k != &a.id)
                    } else {
                        chosen.push(a.id.clone())
                    }
                }
                let repo = input(
                    self,
                    term,
                    "Git repository",
                    "Start from the same committed HEAD in separate worktrees.",
                    tab.as_ref().map_or("~/", |t| &t.cwd),
                )?;
                let task = input(self, term, "Shared task", &chosen.join("   ·   "), "")?;
                ensure!(!task.is_empty(), "Enter a task.");
                confirm(
                    self,
                    term,
                    &format!("Start parallel sessions on {}", self.names[owner as usize]),
                    &format!(
                        "{}\n{repo}\n\n{task}\n\nEach agent gets its own branch. Uncommitted files stay behind. Providers may charge for usage.",
                        chosen.join(", ")
                    ),
                )?;
                ensure!(!self.demo, "Demo only");
                let reply = native::at(owner, || {
                    client::rpc(
                        json!({"action":"parallel","agents":chosen,"repo":repo,"task":task}),
                    )
                })?;
                let fresh = native::at(owner, || client::rpc(json!({"action":"refresh"})))?;
                self.receive(owner, serde_json::from_value(fresh)?);
                self.inbox = false;
                self.reset();
                info(
                    self,
                    term,
                    "Parallel sessions  /  Ctrl-D to compare",
                    &text(&reply, "text"),
                )?;
            }
            Action::Compare => {
                let tab = tab.context("Highlight a parallel session.")?;
                let message = if self.demo {
                    "Atlas  /  Codex\n  src/cards.rs   |  18 +++++++++++\n  1 file changed\n\nAtlas  /  Pi\n  src/cards.rs   |  12 +++++++\n  1 file changed".into()
                } else {
                    text(
                        &native::at(owner, || {
                            client::rpc(json!({"action":"compare","source":tab.reference()}))
                        })?,
                        "text",
                    )
                };
                info(self, term, "Changes since the shared commit", &message)?;
            }
            Action::Handoff => {
                let tab = tab.context("Highlight a session to hand off.")?;
                let options = select(self, true);
                ensure!(!options.is_empty(), "No task adapters configured.");
                let i = choose(self, term, "Hand off to", &options, 0)?;
                let a = self
                    .catalog(owner)
                    .agents
                    .iter()
                    .filter(|a| a.tasks && a.installed)
                    .nth(i)
                    .unwrap();
                let cwd = input(
                    self,
                    term,
                    "Project directory",
                    "Check this path if the agent changed projects.",
                    if tab.tree.is_empty() {
                        &tab.cwd
                    } else {
                        &tab.tree
                    },
                )?;
                let brief = if self.demo {
                    json!({"text":format!("Continue {}\nFrom {} in {}\nGit: main at abc1234\nChanged files: src/cards.rs",tab.task,tab.program,cwd),"cwd":cwd})
                } else {
                    native::at(owner, || {
                        client::rpc(json!({"action":"brief","source":tab.reference(),"cwd":cwd}))
                    })?
                };
                let note = input(
                    self,
                    term,
                    "Outstanding work or next step",
                    &text(&brief, "text"),
                    "",
                )?;
                ensure!(!note.is_empty(), "Add a next step.");
                let message = format!("{}\nNext: {note}", text(&brief, "text"));
                confirm(
                    self,
                    term,
                    &format!("Share with {}", a.name),
                    &format!(
                        "{message}\n\nThe original stays open. Pause it first if it is still editing."
                    ),
                )?;
                ensure!(!self.demo, "Demo only");
                let mut reply = native::at(owner, || {
                    client::rpc(
                        json!({"action":"handoff","agent":a.id,"source":tab.reference(),"cwd":brief["cwd"],"text":message}),
                    )
                })?;
                reply["local"] = owner.into();
                return Ok(Some(reply));
            }
            Action::Close if matches!(row, Some(Row::Question(_))) => {}
            Action::Close => {
                let tab = if let Some(t) = tab {
                    t
                } else {
                    let list = self
                        .all()
                        .map(|t| {
                            (
                                format!("{}  {}   {}", t.host, t.number(), t.task),
                                rgb(&t.color),
                            )
                        })
                        .collect::<Vec<_>>();
                    ensure!(!list.is_empty(), "No open sessions");
                    self.all()
                        .nth(choose(self, term, "Close a terminal", &list, 0)?)
                        .unwrap()
                        .clone()
                };
                if choose(
                    self,
                    term,
                    &format!("Stop {}  ·  {}  ·  {}?", tab.host, tab.number(), tab.task),
                    &[
                        ("Cancel".into(), FG),
                        ("Stop all processes in this tab".into(), CORAL),
                    ],
                    0,
                )? == 1
                {
                    if self.demo {
                        self.data.tabs.retain(|t| t.key() != tab.key());
                        self.other.tabs.retain(|t| t.key() != tab.key());
                    } else {
                        let data = native::at(tab.local, || client::close(&tab))?;
                        self.receive(tab.local, data);
                    }
                }
            }
            Action::At(_) => match row {
                Some(Row::Question(id)) => {
                    if desk::show(term, desk::Report::Decision(id.clone()), self.demo, true)?
                        == desk::Exit::Sessions
                    {
                        self.home();
                    }
                    self.tools.request_refresh();
                }
                Some(Row::Session(_)) => {
                    if !self.demo {
                        let mut data = tab.unwrap().reference();
                        data["local"] = owner.into();
                        return Ok(Some(data));
                    }
                    self.action(term, Action::Details, row)?;
                }
                Some(Row::Agent(..) | Row::New) => {
                    let (key, local) = match row {
                        Some(Row::Agent(id, local)) => (id.clone(), *local),
                        _ => (self.chosen.clone(), self.new_local),
                    };
                    if !self.demo {
                        return self.launch(term, key, local);
                    }
                    let host = &self.names[local as usize];
                    let agent = self
                        .catalog(local)
                        .agents
                        .iter()
                        .find(|a| a.id == key)
                        .context("Choose a sample agent")?;
                    info(
                        self,
                        term,
                        "Practice launch",
                        &format!(
                            "{} on {host}\n{}\n\nIn a live workspace this opens a persistent terminal. Use Ctrl-K there to switch tasks. Nothing was started.",
                            agent.name,
                            self.catalog(local).workspace
                        ),
                    )?;
                }
                None => {}
            },
        }
        Ok(None)
    }
    fn home(&mut self) {
        self.inbox = false;
        self.hovered = None;
        if self.new_local != native::active() {
            self.flip_host();
        }
        self.reset();
    }
    fn reset(&mut self) {
        self.pos = 0;
        self.start = 0;
        self.query.clear();
    }
    fn refresh(&mut self) -> Result<()> {
        if !self.demo {
            self.update(serde_json::from_value(client::rpc(
                json!({"action":"refresh"}),
            )?)?)
        }
        Ok(())
    }
    pub fn show(&mut self, rx: &mut Option<Receiver<Update>>) -> Result<Option<Value>> {
        let (mut term, _restore) = enter_screen()?;
        let mut windows = client::ToolWindows::default();
        let mut returning = false;
        if let Some(id) = self.initial_question.take() {
            if desk::show(&mut term, desk::Report::Decision(id), self.demo, true)?
                == desk::Exit::Sessions
            {
                self.home();
            }
            self.tools.request_refresh();
            returning = true;
        }
        let mut queued_enter = false;
        let mut down = None;
        loop {
            if self.poll_other() {
                down = None;
            }
            if self.refresh_tools() {
                down = None;
            }
            if !self.demo
                && self.combined
                && !native::active()
                && !native::ready()
                && (!self.side || self.stats_only)
            {
                let m = self
                    .local_meter
                    .get_or_insert_with(|| native::at(true, || monitor::Sampler::start(false)))
                    .get();
                self.monitors[1].push(m);
            }
            if self.reconnect {
                self.reconnect = false;
                match client::direct() {
                    Ok((data, stream)) => {
                        *rx = Some(stream);
                        self.offline = false;
                        self.monitors[usize::from(native::active())] = hosts::Monitor::default();
                        self.update(data);
                    }
                    Err(e) => {
                        let _ = info(self, &mut term, "Offline", &clean(&e.to_string()));
                    }
                }
            }
            if let Some(rx) = rx {
                for update in rx.try_iter() {
                    match update {
                        Update::List(data) => {
                            self.update(*data);
                            down = None
                        }
                        Update::Meter(m) => self.monitors[usize::from(native::active())].push(m),
                        Update::Offline => {
                            self.offline = true;
                            self.monitors[usize::from(native::active())].lost = true;
                        }
                    }
                }
            }
            // Keep polling both feeds while viewing a host.
            if let Some(mut view) = self.activity.take() {
                term.draw(|f| view.draw(f, self))?;
                down = None;
                let event = if event::poll(Duration::from_millis(500))? {
                    visible_event(&term)?
                } else {
                    None
                };
                if event.as_ref().is_some_and(|e| view.sessions.requested(e)) {
                    if !self.stats_only {
                        if matches!(event, Some(Event::Key(_))) {
                            self.home();
                        }
                        continue;
                    }
                    if !client::focus_picker() {
                        drop(_restore);
                        return client::resume_picker(self.demo).map(|_| None);
                    }
                    self.activity = Some(view);
                } else if !view.close_or_handle(event, self.combined) {
                    self.activity = Some(view);
                } else if self.stats_only {
                    return Ok(None);
                }
                continue;
            }
            let rows = self.rows();
            let mut resume = false;
            if let Some((local, target, port)) = &self.previous
                && (*local == native::active() || self.pending.is_none())
            {
                if let Some(tab) = self
                    .catalog(*local)
                    .tabs
                    .iter()
                    .find(|t| t.target == *target && t.port == *port)
                    && let Some(index) = rows.iter().position(|r| *r == Row::Session(tab.key()))
                {
                    self.pos = index;
                    resume = queued_enter;
                }
                self.previous = None;
            }
            if std::mem::take(&mut returning) {
                transition(&mut term, |f| self.draw(f, &rows))?;
            } else {
                term.draw(|f| self.draw(f, &rows))?;
            }
            let timeout = if self.previous.is_some() {
                16
            } else if self.motion {
                145
            } else {
                550
            };
            let event = if resume {
                Event::Key(event::KeyEvent::new(K::Enter, M::NONE))
            } else {
                if !event::poll(Duration::from_millis(timeout))? {
                    continue;
                }
                let Some(e) = visible_event(&term)? else {
                    down = None;
                    continue;
                };
                e
            };
            if self.previous.is_some() {
                // A fast Enter must never create a new session while a second
                // host's initial list is still in flight.
                match event {
                    Event::Key(k) if k.code == K::Enter => {
                        queued_enter = true;
                        continue;
                    }
                    Event::Mouse(m) if m.kind == Mouse::Moved => continue,
                    Event::Resize(..) => continue,
                    _ => self.previous = None,
                }
            }
            if !matches!(event, Event::Mouse(_)) {
                self.hovered = None;
            }
            let action = match event {
                Event::Mouse(m) => {
                    let hit = self.hit(m.column, m.row);
                    match m.kind {
                        Mouse::ScrollUp => {
                            self.pos = self.pos.saturating_sub(1);
                            None
                        }
                        Mouse::ScrollDown => {
                            self.pos += 1;
                            None
                        }
                        Mouse::Down(MouseButton::Right) => {
                            if let Some(Action::At(i)) = hit {
                                self.pos = i;
                            }
                            Some(Action::Menu)
                        }
                        Mouse::Down(MouseButton::Left) => {
                            down = hit;
                            if let Some(Action::At(i)) = hit {
                                self.pos = i
                            }
                            None
                        }
                        Mouse::Up(MouseButton::Left) => {
                            if down.take() == hit {
                                hit
                            } else {
                                None
                            }
                        }
                        Mouse::Moved => {
                            self.hover(m.column, m.row);
                            None
                        }
                        _ => None,
                    }
                }
                Event::Paste(s) => {
                    self.query.extend(clean(&s).chars().take(100));
                    self.pos = 0;
                    None
                }
                Event::Key(k) if k.kind != KeyEventKind::Release => {
                    let ctrl = k.modifiers.contains(M::CONTROL);
                    match k.code {
                        K::Char('c') if ctrl => return Ok(None),
                        K::Esc => {
                            if !self.query.is_empty() {
                                self.reset()
                            } else if self.inbox && env::var_os("DEV_INBOX_WINDOW").is_some() {
                                return Ok(None);
                            } else if self.inbox {
                                self.inbox = false;
                                self.reset()
                            } else {
                                return Ok(None);
                            }
                            None
                        }
                        K::Left | K::Right
                            if self.combined && matches!(rows.get(self.pos), Some(Row::New)) =>
                        {
                            Some(Action::NextHost)
                        }
                        K::Right | K::Char('?') => Some(Action::Menu),
                        K::Tab => Some(Action::Cycle),
                        _ if erase(&mut self.query, &k) => {
                            self.pos = 0;
                            self.start = 0;
                            None
                        }
                        K::Char(c) if ctrl => match c {
                            'l' => Some(Action::Location),
                            's' => Some(Action::Order),
                            'a' => Some(Action::Agents),
                            'o' => Some(Action::Inbox),
                            'p' => Some(Action::Parallel),
                            'g' => Some(Action::Handoff),
                            'd' => Some(Action::Compare),
                            'r' => Some(Action::Refresh),
                            't' => Some(Action::Tabs),
                            'k' | 'n' => Some(Action::Home),
                            'x' => Some(Action::Close),
                            _ => None,
                        },
                        K::Up => {
                            self.pos = if self.pos == 0 {
                                rows.len().saturating_sub(1)
                            } else {
                                self.pos - 1
                            };
                            None
                        }
                        K::Down => {
                            self.pos = (self.pos + 1) % rows.len().max(1);
                            None
                        }
                        K::Home => {
                            self.pos = 0;
                            None
                        }
                        K::End => {
                            self.pos = rows.len().saturating_sub(1);
                            None
                        }
                        K::PageUp => {
                            self.pos = self.pos.saturating_sub(self.page);
                            None
                        }
                        K::PageDown => {
                            self.pos += self.page;
                            None
                        }
                        K::Char(c) if self.query.len() < 200 => {
                            self.query.push(c);
                            self.pos = 0;
                            None
                        }
                        K::Enter => Some(Action::At(self.pos)),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(a) = action {
                if let Action::At(i) = a {
                    self.pos = i
                }
                let row = rows.get(self.pos);
                let was_enabled = self.tabs;
                returning = matches!(a, Action::History)
                    || matches!((a, row), (Action::At(_), Some(Row::Question(_))));
                match self.action(&mut term, a, row) {
                    Ok(_) if self.change_location => return Ok(None),
                    Ok(Some(data)) => return Ok(Some(data)),
                    Ok(None) if self.side && was_enabled && !self.tabs => return Ok(None),
                    Err(e) if matches!(e.downcast_ref::<Cancel>(), Some(Cancel::Home)) => {
                        self.home()
                    }
                    Err(e) if !e.is::<Cancel>() => {
                        let _ = info(self, &mut term, "dev", &clean(&e.to_string()));
                    }
                    Ok(None) => {
                        let Some(which) = self.open_tool.take() else {
                            continue;
                        };
                        if env::var_os("TMUX").is_some() {
                            if let Err(e) = windows.open(which, !self.side) {
                                info(self, &mut term, "dev", &clean(&e.to_string()))?;
                            } else if !self.side {
                                // Reports focus this window on Ctrl-K. Leave the launcher ready.
                                self.home();
                            }
                        } else {
                            // One raw-mode lifetime and one diff buffer in both directions.
                            if desk::show(&mut term, desk::Report::Drawdown, false, true)?
                                == desk::Exit::Sessions
                            {
                                self.home();
                            }
                            returning = true;
                        }
                    }
                    Err(_) => {}
                }
            }
        }
    }
}

// Never dispatch a click or confirmation for an obscured window.
fn visible_event(term: &Screen) -> Result<Option<Event>> {
    let e = event::read()?;
    let size = term.size()?;
    let cancel = matches!(&e,Event::Key(k) if k.code==K::Esc || (k.code==K::Char('c')&&k.modifiers.contains(M::CONTROL)));
    Ok(
        if !cancel && (size.width < 20 || size.height < 8 || matches!(e, Event::Resize(..))) {
            None
        } else {
            Some(e)
        },
    )
}
type MenuItem = (Action, &'static str, &'static str);
fn menu_action(p: &Picker, t: &mut Screen, title: &str, items: &[MenuItem]) -> Result<Action> {
    ensure!(!items.is_empty(), "No actions available here.");
    let options = items
        .iter()
        .map(|(_, label, key)| (format!("{label:<34}{key:>9}"), TEXT))
        .collect::<Vec<_>>();
    let index = choose(p, t, title, &options, 0)?;
    Ok(items[index].0)
}

type OptionRow = (String, Color);
fn options_for(labels: &[&str]) -> Vec<OptionRow> {
    labels.iter().map(|s| (s.to_string(), FG)).collect()
}
fn choose(
    p: &Picker,
    t: &mut Screen,
    title: &str,
    options: &[OptionRow],
    pos: usize,
) -> Result<usize> {
    Ok(sheet(p, t, title, "", options, None, pos)?.0)
}
fn info(p: &Picker, t: &mut Screen, title: &str, body: &str) -> Result<()> {
    sheet(p, t, title, body, &[], None, 0)?;
    Ok(())
}
fn input(p: &Picker, t: &mut Screen, title: &str, body: &str, value: &str) -> Result<String> {
    Ok(sheet(p, t, title, body, &[], Some(value), 0)?.1)
}
fn confirm(p: &Picker, t: &mut Screen, title: &str, body: &str) -> Result<()> {
    info(p, t, title, body)?;
    if choose(
        p,
        t,
        title,
        &options_for(&["Cancel", "Confirm and send"]),
        0,
    )? == 1
    {
        Ok(())
    } else {
        Err(Cancel::Back.into())
    }
}
fn sheet(
    p: &Picker,
    t: &mut Screen,
    title: &str,
    body: &str,
    options: &[OptionRow],
    edit: Option<&str>,
    mut pos: usize,
) -> Result<(usize, String)> {
    let rows = p.rows();
    let body = body.lines().map(clean_line).collect::<Vec<_>>().join("\n");
    let confirmation = options.first().is_some_and(|(label, _)| label == "Cancel");
    let mut val = edit.unwrap_or("").to_owned();
    let mut scroll = 0u16;
    let mut down = None;
    loop {
        let mut hits = vec![];
        let mut height = 1;
        let mut max = 0;
        t.draw(|f| {
            let r = f.area();
            if r.width < 20 || r.height < 8 {
                paint(f, r, BG);
                line(f, 0, 0, r.width, "Expand terminal", DIM);
                return;
            }
            let w = r
                .width
                .saturating_sub(4)
                .min(if options.is_empty() { 82 } else { 58 });
            let inner = w - 4;
            let message = if edit.is_some() {
                format!(
                    "{body}{}› {val}▏",
                    if body.is_empty() { "" } else { "\n\n" }
                )
            } else {
                body.clone()
            };
            let paragraph = Paragraph::new(message).wrap(Wrap { trim: false }).fg(FG);
            let count = if options.is_empty() {
                paragraph.line_count(inner) as u16
            } else {
                options.len() as u16
            };
            height = count.min(r.height - 6).max(1);
            max = count.saturating_sub(height);
            if edit.is_some() {
                scroll = max
            } else if !options.is_empty() {
                scroll = scroll
                    .min(pos as u16)
                    .max((pos as u16 + 1).saturating_sub(height));
            }
            scroll = scroll.min(max);
            let anchored = title == "Choose an agent" && r.width >= 82 && r.height >= 26 && !p.side;
            let x = if anchored {
                (r.width + (r.width - 8).min(106)) / 2 - w
            } else {
                (r.width - w) / 2
            };
            let y = if anchored {
                (if p.appearance.compact { 8 } else { 10 }).min(r.height - height - 4)
            } else {
                (r.height - height - 4) / 2
            };
            paint(f, r, BG);
            if !p.side && r.width >= 76 && !p.data.agents.is_empty() {
                let mut behind = Picker::new(p.data.clone(), true, false);
                behind.data = p.data.clone();
                behind.other = p.other.clone();
                behind.names = p.names.clone();
                behind.combined = p.combined;
                behind.appearance = p.appearance;
                behind.demo = p.demo;
                behind.motion = false;
                behind.inbox = p.inbox;
                behind.tools.queue = p.tools.queue;
                behind
                    .tools
                    .reading
                    .questions
                    .clone_from(&p.tools.reading.questions);
                behind.start = p.start;
                behind.chosen = p.chosen.clone();
                behind.new_local = p.new_local;
                behind.pos = p.pos;
                behind.query = p.query.clone();
                behind.monitors = p.monitors.clone();
                behind.draw(f, &rows);
                for c in f.buffer_mut().content.iter_mut() {
                    c.fg = Color::Rgb(53, 87, 96);
                    c.bg = BG;
                }
            }
            paint(f, Rect::new(x, y, w, height + 4), PANEL);
            paint(f, Rect::new(x, y, w, 1), ACTIVE);
            line(f, x + 2, y, inner, title, MINT);
            if options.is_empty() {
                f.render_widget(
                    paragraph.scroll((scroll, 0)),
                    Rect::new(x + 2, y + 2, inner, height),
                );
            } else {
                for (i, (label, tint)) in options
                    .iter()
                    .enumerate()
                    .skip(scroll as usize)
                    .take(height as usize)
                {
                    let row = y + 2 + i as u16 - scroll;
                    let rec = Rect::new(x, row, w, 1);
                    hits.push((rec, i));
                    if pos == i {
                        paint(f, rec, ACTIVE);
                        line(f, x + 1, row, 1, "▎", *tint);
                    }
                    if title == "Choose an agent"
                        && let Some(agent) = p.catalog(p.new_local).agents.get(i)
                    {
                        let badge = if agent.id == p.chosen { "●" } else { "○" };
                        line(f, x + 3, row, 1, badge, rgb(&agent.color));
                        line(
                            f,
                            x + 5,
                            row,
                            inner - 3,
                            label,
                            if pos == i { FG } else { *tint },
                        );
                    } else {
                        line(
                            f,
                            x + 3,
                            row,
                            inner - 1,
                            label,
                            if pos == i && *tint != CORAL {
                                FG
                            } else {
                                *tint
                            },
                        );
                    }
                }
            }
            let footer = if edit.is_some() {
                "Enter Save   Ctrl-W Word   Ctrl-U Clear   Esc Back"
            } else if options.is_empty() {
                "↑↓ Scroll   Enter Continue   Esc Back"
            } else {
                "↑↓ Move   Enter Select   Esc Back"
            };
            line(f, x + 2, y + height + 3, inner, footer, DIM);
        })?;
        let mut delta = 0i32;
        let Some(event) = visible_event(t)? else {
            down = None;
            continue;
        };
        match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => match k.code {
                K::Esc => return Err(Cancel::Back.into()),
                K::Char('k' | 'n') if k.modifiers.contains(M::CONTROL) => {
                    return Err(Cancel::Home.into());
                }
                K::Enter => return Ok((pos, val.trim().to_string())),
                K::Char('c') if k.modifiers.contains(M::CONTROL) => return Err(Cancel::Back.into()),
                _ if edit.is_some() && erase(&mut val, &k) => {}
                K::Char(c)
                    if edit.is_some()
                        && !k.modifiers.contains(M::CONTROL)
                        && !c.is_control()
                        && val.len() < 3200 =>
                {
                    val.push(c)
                }
                K::Up => delta = -1,
                K::Down => delta = 1,
                K::PageUp => delta = -(height as i32),
                K::PageDown => delta = height.into(),
                _ => {}
            },
            Event::Paste(s) if edit.is_some() => {
                val.extend(clean(&s).chars().take(3200usize.saturating_sub(val.len())))
            }
            Event::Mouse(m) => {
                let hit = hits
                    .iter()
                    .find(|(r, _)| r.contains((m.column, m.row).into()))
                    .map(|p| p.1);
                match m.kind {
                    Mouse::Down(MouseButton::Left) => down = hit,
                    Mouse::Up(MouseButton::Left) => {
                        if let Some(i) = hit
                            && down.take() == hit
                        {
                            return Ok((i, val));
                        }
                    }
                    Mouse::Moved if !confirmation => {
                        if let Some(i) = hit {
                            pos = i
                        }
                    }
                    Mouse::ScrollDown if !confirmation => delta = 1,
                    Mouse::ScrollUp if !confirmation => delta = -1,
                    _ => {}
                }
            }
            _ => {}
        }
        scroll = (scroll as i32 + delta).clamp(0, max.into()) as u16;
        pos = (pos as i32 + delta).clamp(0, options.len().saturating_sub(1) as i32) as usize;
    }
}
pub fn fixture() -> Snapshot {
    let agents = [
        ("codex", "Codex", "74D4BE", 2),
        ("claude", "Claude Code", "EDAA81", 2),
        ("agy", "Antigravity", "94BFFF", 1),
        ("opencode", "OpenCode", "CEA7FF", 1),
        ("pi", "Pi", "F2C66E", 1),
        ("shell", "Shell", "9CC2CD", 1),
    ]
    .into_iter()
    .map(|(id, name, color, n)| Card {
        id: id.into(),
        name: name.into(),
        color: color.into(),
        ready: n,
        warm: n,
        state: "Ready".into(),
        installed: true,
        tasks: id != "shell",
    })
    .collect::<Vec<_>>();
    let now = chrono::Local::now().timestamp() as u64;
    let tabs = [
        (1, "Polish the lunar map", "~/projects/orbit", "Working"),
        (
            0,
            "Review search index migration",
            "~/projects/almanac",
            "Needs approval",
        ),
        (
            4,
            "Trace a flaky rendering test",
            "~/projects/orbit",
            "Review",
        ),
        (3, "Add offline reading mode", "~/projects/folio", "Idle"),
        (5, "Shell in atlas", "~/projects/atlas", "Idle"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (a, name, path, status))| {
        let c = &agents[a];
        Tab {
            target: format!("${}:@{}", 12 + i, 24 + i),
            name: format!("demo-{i}:0"),
            activity: now.saturating_sub([60, 720, 4800, 90200, 180000][i]),
            pane: format!("%{i}"),
            task: name.into(),
            agent: c.id.clone(),
            program: c.name.clone(),
            color: c.color.clone(),
            cwd: path.into(),
            state: status.into(),
            attention: i == 1 || i == 2,
            attached: i == 0,
            ..Tab::default()
        }
    })
    .collect();
    Snapshot {
        agents,
        tabs,
        workspace: "~/projects".into(),
        ..Snapshot::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_shortcuts_accept_legacy_and_extended_keys() {
        for (key, mods, want) in [
            (K::Backspace, M::NONE, "~/one/tw"),
            (K::Backspace, M::ALT, "~/one/"),
            (K::Backspace, M::CONTROL, "~/one/"),
            (K::Char('h'), M::CONTROL, "~/one/"),
            (K::Char('w'), M::CONTROL, "~/one/"),
            (K::Char('u'), M::CONTROL, ""),
            (K::Backspace, M::SUPER, ""),
            (K::Backspace, M::META, ""),
        ] {
            let mut text = "~/one/two".to_owned();
            assert!(erase(&mut text, &event::KeyEvent::new(key, mods)));
            assert_eq!(text, want);
        }
    }
    #[test]
    fn switching_destination_keeps_first_row_and_agent_choices() {
        let mut p = Picker::new(fixture(), true, false);
        p.combined = true;
        p.receive(true, fixture());
        p.chosen = "pi".into();
        p.flip_host();
        assert!(p.new_local);
        p.chosen = "shell".into();
        p.flip_host();
        assert!(!p.new_local);
        assert_eq!(p.chosen, "pi");
        p.flip_host();
        assert_eq!(p.chosen, "shell");
        assert_eq!(p.rows()[0], Row::New);
        p.query = "laptop pi".into();
        assert!(p.rows().contains(&Row::Agent("pi".into(), true)));
        assert!(!p.rows().contains(&Row::Agent("pi".into(), false)));
    }
    #[test]
    fn renders_small_and_large_screens() {
        let mut p = Picker::new(fixture(), true, false);
        for (w, h) in [
            (12, 6),
            (20, 8),
            (29, 12),
            (44, 13),
            (55, 18),
            (67, 23),
            (84, 25),
            (110, 31),
            (200, 55),
        ] {
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            for (search, side, inbox) in [
                ("", false, false),
                ("orb", false, false),
                ("", true, false),
                ("", false, true),
            ] {
                p.query = search.into();
                p.side = side;
                p.inbox = inbox;
                let rows = p.rows();
                term.draw(|f| p.draw(f, &rows)).unwrap();
                assert!(
                    p.targets
                        .iter()
                        .all(|(r, _)| r.right() <= w && r.bottom() <= h)
                );
            }
        }
    }
    #[test]
    fn peer_mail_is_visible_but_does_not_request_owner_attention() {
        let mut data = fixture();
        data.tabs[0].unread = 12;
        let mut p = Picker::new(data, true, false);
        assert_eq!(p.attention(), 3);
        for width in [45, 86, 120] {
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(width, 26)).unwrap();
            let rows = p.rows();
            term.draw(|f| p.draw(f, &rows)).unwrap();
            let screen: String = term
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(screen.contains("✉ 12  Polish"), "{screen}");
        }
    }
    #[test]
    fn search_and_inbox() {
        let mut p = Picker::new(fixture(), true, false);
        p.query = "orb".into();
        assert_eq!(p.rows().len(), 2);
        p.query = "claude".into();
        assert!(p.rows().contains(&Row::Agent("claude".into(), false)));
        p.reset();
        p.inbox = true;
        assert_eq!(p.rows().len(), 3);
        assert_eq!(p.attention(), 3);
        p.query = "Canvas".into();
        assert_eq!(p.rows(), [Row::Question("demo".into())]);
        p.query = "Approval".into();
        assert!(matches!(p.rows().as_slice(), [Row::Session(_)]));
    }
    #[test]
    fn fixed_metrics() {
        let sizes = [0, 12, 9900, 100000, 10000000000000000];
        for n in sizes {
            assert_eq!(rate(Some(n)).len(), 9);
        }
    }
    #[test]
    fn selection_survives_refresh() {
        let mut p = Picker::new(fixture(), true, false);
        p.pos = 3;
        let selected = p.rows()[3].clone();
        let mut next = fixture();
        next.tabs.remove(0);
        next.tabs.reverse();
        p.update(next);
        assert_eq!(p.rows()[p.pos], selected);
    }

    #[test]
    fn old_feed_cannot_undo_a_close() {
        let mut p = Picker::new(fixture(), true, false);
        let mut v = fixture();
        v.tabs.pop();
        v.stamp = 5;
        p.update(v);
        p.update(fixture());
        assert_eq!(p.data.tabs.len(), 4);
    }
    #[test]
    fn overlapping_ids_are_isolated_by_host() {
        let mut p = Picker::new(fixture(), true, false);
        let mut other = fixture();
        other.tabs.truncate(1);
        other.tabs[0].task = "Local only".into();
        p.receive(true, other);
        let keys = p.rows();
        assert_eq!(keys.len(), 7);
        assert_ne!(keys[1], keys[6]);
        p.query = "laptop".into();
        assert_eq!(p.rows().len(), 1);
        assert_eq!(p.tab(&p.other.tabs[0].key()).task, "Local only");
        p.receive(
            true,
            Snapshot {
                stamp: u64::MAX,
                ..Snapshot::default()
            },
        );
        assert_eq!(p.data.tabs.len(), 5);
        assert!(p.other.tabs.is_empty());
    }
    #[test]
    fn sortable_headers_preserve_the_selected_session() {
        let mut p = Picker::new(fixture(), true, false);
        p.pos = 2;
        let current = p.rows()[2].clone();
        let orig = p.rows();
        for col in [
            Column::Session,
            Column::Agent,
            Column::Project,
            Column::Host,
            Column::Status,
        ] {
            p.order_by(col).unwrap();
            assert!(p.appearance.order == col && !p.appearance.reverse);
            let rows = p.rows();
            assert_eq!(rows[0], Row::New);
            assert_eq!(rows[p.pos], current);
            let keys = rows
                .iter()
                .filter_map(|r| {
                    if let Row::Session(id) = r {
                        Some(col.key(p.tab(id)))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            assert!(keys.is_sorted());
            p.order_by(col).unwrap();
            assert!(p.appearance.order == col && p.appearance.reverse);
            p.update(fixture());
            assert_eq!(p.rows()[p.pos], current);
            let descending = p.rows().into_iter().filter_map(|row| match row {
                Row::Session(id) => Some(col.key(p.tab(&id))),
                _ => None,
            });
            assert!(descending.eq(keys.into_iter().rev()));

            p.order_by(col).unwrap();
            assert!(p.appearance.order == Column::Original && !p.appearance.reverse);
            assert_eq!(p.rows(), orig);
            assert_eq!(p.rows()[p.pos], current);
        }
    }
    #[test]
    fn visit_order_ignores_activity_and_keeps_missing_times_last() {
        let mut p = Picker::new(fixture(), true, false);
        for t in &mut p.data.tabs {
            t.visited = 0;
        }
        p.data.tabs[1].visited = 12000001;
        p.data.tabs[0].visited = 12000000;
        let last = Row::Session(p.data.tabs[1].key());
        p.order_by(Column::Visited).unwrap();
        assert_eq!(p.rows()[1], last);
        p.data.tabs[0].activity = u64::MAX;
        assert_eq!(p.rows()[1], last);
        p.order_by(Column::Visited).unwrap();
        assert_eq!(p.rows()[2], last);
        p.order_by(Column::Visited).unwrap();
        assert!(p.appearance.order == Column::Original);
    }
    #[test]
    fn activity_order_crosses_hosts_and_preserves_selection() {
        let mut p = Picker::new(fixture(), true, false);
        let mut other = fixture();
        other.tabs.truncate(1);
        other.tabs[0].activity = p.data.tabs[0].activity + 30;
        p.data.tabs[1].activity = 0;
        let missing = Row::Session(p.data.tabs[1].key());
        p.receive(true, other);
        let orig = p.rows();
        p.pos = 2;
        p.order_by(Column::Activity).unwrap();
        assert_eq!(p.rows()[0], Row::New);
        assert_eq!(p.rows()[1], Row::Session(p.other.tabs[0].key()));
        assert_eq!(p.rows().last(), Some(&missing));
        assert_eq!(p.rows()[p.pos], orig[2]);
        let mut next = p.data.clone();
        next.tabs[1].activity = p.other.tabs[0].activity + 1;
        p.update(next);
        assert_eq!(p.pos, 1);
        p.order_by(Column::Activity).unwrap();
        assert_eq!(p.rows().last(), Some(&missing));
        p.order_by(Column::Activity).unwrap();
        assert_eq!(p.rows(), orig);
    }
    #[test]
    fn changing_sort_column_starts_ascending() {
        let mut p = Picker::new(fixture(), true, false);
        let orig = p.rows();
        p.order_by(Column::Session).unwrap();
        p.order_by(Column::Session).unwrap();
        p.order_by(Column::Status).unwrap();
        assert!(p.appearance.order == Column::Status && !p.appearance.reverse);
        p.order_by(Column::Original).unwrap();
        assert_eq!(p.rows(), orig);
    }
    #[test]
    fn compact_rows_are_contiguous_and_striped() {
        let mut p = Picker::new(fixture(), true, false);
        p.appearance = Appearance {
            compact: true,
            stripes: true,
            ..Appearance::default()
        };
        for (w, h) in [(110, 31), (80, 24), (29, 14), (20, 8)] {
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            let rows = p.rows();
            term.draw(|f| p.draw(f, &rows)).unwrap();
            let rect = |i| p.targets.iter().find(|r| r.1 == Action::At(i)).unwrap().0;
            let first = rect(0);
            if w >= 58 && h >= 18 {
                let buf = term.backend().buffer();
                assert_eq!(buf[(first.x + 6, first.y - 2)].symbol(), "S");
                assert!((first.x..first.right()).all(|x| buf[(x, first.y - 1)].symbol() == " "));
            }
            assert_eq!(first.height, 1);
            assert_eq!(first.bottom(), rect(1).y);
            for (i, color) in [(0, ACTIVE), (1, STRIPE), (2, BG)] {
                let r = rect(i);
                assert_eq!(term.backend().buffer()[(r.x + 1, r.y)].bg, color);
            }
            p.pos = 1;
            p.hover(first.x, first.y);
            assert_eq!(p.pos, 0);
        }
    }
    #[test]
    fn top_row_hover_includes_dropdown_and_gaps() {
        for (w, h) in [(110, 31), (80, 24), (53, 22), (29, 12)] {
            let mut p = Picker::new(fixture(), true, false);
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
            let rows = p.rows();
            term.draw(|f| p.draw(f, &rows)).unwrap();
            let rect = |action| p.targets.iter().find(|r| r.1 == action).unwrap().0;
            let top = rect(Action::At(0));
            let second = rect(Action::At(1));
            assert_eq!(top.bottom(), second.y);
            for x in top.x..top.right() {
                for y in top.y..top.bottom() {
                    p.pos = 1;
                    p.hover(x, y);
                    assert_eq!(p.pos, 0);
                    assert!(matches!(p.hit(x, y), Some(Action::At(0) | Action::Agents)));
                }
            }
            for (r, a) in p.targets.clone() {
                if matches!(a, Action::Menu | Action::Inbox | Action::Agents) {
                    p.hover(r.x, r.y);
                    assert!(p.hovered == Some(a));
                }
            }
        }
    }
    #[test]
    fn workflows_match_the_selected_host_and_session() {
        let mut p = Picker::new(fixture(), true, false);
        let mut tab = p.data.tabs[0].clone();
        let owner = native::active();
        let actions = |p: &Picker, owner, t: Option<&Tab>| {
            p.workflows(owner, t)
                .into_iter()
                .map(|i| i.0)
                .collect::<Vec<_>>()
        };
        assert!(actions(&p, owner, None) == [Action::Parallel]);
        assert!(actions(&p, owner, Some(&tab)) == [Action::Parallel, Action::Handoff]);
        tab.tree = "demo".into();
        assert!(
            actions(&p, owner, Some(&tab)) == [Action::Parallel, Action::Compare, Action::Handoff]
        );
        p.data.agents.clear();
        assert!(actions(&p, owner, None).is_empty());
        assert!(actions(&p, owner, Some(&tab)) == [Action::Compare]);
    }
    #[test]
    fn home_is_quiet_and_rows_are_stable() {
        for w in [49, 53, 58, 80, 110] {
            let mut p = Picker::new(fixture(), true, false);
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, 31)).unwrap();
            for search in ["", "orb"] {
                p.query = search.into();
                let rows = p.rows();
                term.draw(|f| p.draw(f, &rows)).unwrap();
                let rendered = term
                    .backend()
                    .buffer()
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>();
                assert!(
                    !rendered.contains("Ctrl")
                        && !rendered.contains("Enter")
                        && !rendered.contains("^A")
                );
                let ys = p
                    .targets
                    .iter()
                    .filter_map(|(r, a)| matches!(a, Action::At(_)).then_some(r.y))
                    .collect::<Vec<_>>();
                assert!(ys.windows(2).all(|v| v[1] - v[0] == 2));
            }
        }
    }
}
