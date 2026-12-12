use super::*;
use client::Update;
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode as K, KeyEventKind, KeyModifiers as M, MouseButton, MouseEventKind as Mouse,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    prelude::*,
    widgets::{Block, Clear, Paragraph, Wrap},
};
use std::sync::mpsc::Receiver;
type Screen = Terminal<CrosstermBackend<io::Stdout>>;
const BG: Color = Color::Rgb(13, 27, 36);
const FIELD: Color = Color::Rgb(17, 34, 45);
const ACTIVE: Color = Color::Rgb(25, 61, 72);
const PANEL: Color = Color::Rgb(23, 44, 57);
const STATS: Color = Color::Rgb(19, 40, 52);
const TEXT: Color = Color::Rgb(216, 231, 237);
const FAINT: Color = Color::Rgb(75, 105, 118);
const RULE: Color = Color::Rgb(42, 69, 83);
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
fn clean_line(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect()
}
fn paint(f: &mut Frame, rect: Rect, bg: Color) {
    f.render_widget(Clear, rect);
    f.render_widget(Block::default().bg(bg), rect)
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
    Agent(String),
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Menu,
    Details,
    At(usize),
    Agents,
    Inbox,
    Parallel,
    Handoff,
    Compare,
    Tabs,
    Refresh,
    Quick,
    Close,
    Cycle,
}
#[derive(Debug)]
struct Cancel;
impl std::fmt::Display for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cancelled")
    }
}
impl std::error::Error for Cancel {}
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
fn stats(m: [Option<u64>; 4], width: u16) -> String {
    let Some(ms) = m[0] else {
        return "Connecting…".into();
    };
    let mut s = format!(
        "● SSH {:>6}",
        if ms > 9999 {
            ">9.9s".into()
        } else {
            format!("{ms}ms")
        }
    );
    if width >= 23 {
        s += &format!("   CPU {:>3}%", m[1].unwrap_or(0).min(100));
    }
    if width >= 51 {
        s += &format!("   ↓ {}   ↑ {}", rate(m[2]), rate(m[3]));
    }
    s
}
pub struct Picker {
    data: Snapshot,
    demo: bool,
    side: bool,
    quick: bool,
    popup: bool,
    inbox: bool,
    chosen: String,
    query: String,
    pos: usize,
    start: usize,
    metrics: [Option<u64>; 4],
    offline: bool,
    targets: Vec<(Rect, Action)>,
    born: Instant,
    motion: bool,
    tabs: bool,
    active: String,
    page: usize,
    reconnect: bool,
}
impl Picker {
    pub fn new(data: Snapshot, demo: bool, side: bool, quick: bool) -> Self {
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
        Self {
            data,
            demo,
            side,
            quick,
            popup: quick,
            inbox: false,
            chosen,
            query: String::new(),
            pos: 0,
            start: 0,
            metrics: if demo {
                [Some(8), Some(16), Some(3250000), Some(48000)]
            } else {
                [None; 4]
            },
            offline: false,
            targets: vec![],
            born: Instant::now(),
            motion: !side && env::var_os("DEV_REDUCE_MOTION").is_none(),
            tabs: !demo && client::tabs_enabled(),
            active,
            page: 1,
            reconnect: false,
        }
    }
    fn update(&mut self, mut data: Snapshot) {
        if data.stamp < self.data.stamp {
            return;
        }
        let current = self.rows().get(self.pos).cloned();
        data.tabs.sort_by_key(|t| {
            self.data
                .tabs
                .iter()
                .position(|v| v.target == t.target)
                .unwrap_or(usize::MAX)
        });
        self.data = data;
        if let Some(old) = current
            && let Some(i) = self.rows().iter().position(|r| r == &old)
        {
            self.pos = i;
        }
    }
    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        if !self.quick && !self.inbox && self.query.is_empty() {
            rows.push(Row::New)
        }
        for t in &self.data.tabs {
            if (!self.inbox || t.attention)
                && fuzzy(
                    &format!(
                        "{} {} {} {} {}",
                        t.task,
                        t.program,
                        t.cwd,
                        t.number(),
                        t.state
                    ),
                    &self.query,
                )
            {
                rows.push(Row::Session(t.target.clone()));
            }
        }
        if !self.inbox && (self.quick || !self.query.is_empty()) {
            for a in &self.data.agents {
                if a.installed && fuzzy(&format!("{} {} new", a.name, a.id), &self.query) {
                    rows.push(Row::Agent(a.id.clone()))
                }
            }
        }
        rows
    }
    fn tab(&self, id: &str) -> &Tab {
        self.data.tabs.iter().find(|t| t.target == id).unwrap()
    }
    fn card(&self, key: &str) -> Option<&Card> {
        self.data.agents.iter().find(|a| a.id == key)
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
        let compact = self.side || cols < 58;
        let w = if compact {
            cols
        } else {
            cols.saturating_sub(4).min(106)
        };
        let x = (cols - w) / 2;
        let top = u16::from(lines >= 16);
        let bottom = lines - 1 - top;
        let roomy = lines >= 18 && !compact;
        let search = top + if roomy { 3 } else { 2 };
        let first = if roomy { search + 5 } else { search + 2 };
        let stride = if lines < 18 { 1 } else { 2 };
        let page = ((bottom - first).max(1) / stride).max(1) as usize;
        self.page = page;
        self.pos = self.pos.min(rows.len().saturating_sub(1));
        self.start = self
            .start
            .min(self.pos)
            .max((self.pos + 1).saturating_sub(page))
            .min(rows.len().saturating_sub(page));
        let attention = self.data.tabs.iter().filter(|t| t.attention).count();
        let count = if self.inbox || self.quick || !self.query.is_empty() {
            rows.len()
        } else {
            self.data.tabs.len()
        };
        let title = if self.quick {
            "Switch"
        } else if self.inbox {
            "Inbox"
        } else {
            "Sessions"
        };
        line(f, x + 1, top, 1, "◈", MINT);
        line(f, x + 4, top, 8, "dev", FG);
        if !compact {
            line(f, x + 10, top, 2, "/", FAINT);
            line(f, x + 13, top, 10, title, SOFT);
            if w >= 66 {
                line(f, x + 24, top, 8, &format!("{count:>2}"), DIM);
            }
        }
        let mx = x + w - if compact { 5 } else { 13 };
        let menu = if compact {
            " ••• "
        } else {
            " ••• Actions "
        };
        let menu_area = Rect::new(mx, top, if compact { 5 } else { 13 }, 1);
        paint(f, menu_area, PANEL);
        line(f, mx, top, menu_area.width, menu, SOFT);
        self.targets.push((menu_area, Action::Menu));
        let inbox = if self.inbox {
            if compact {
                "All".to_owned()
            } else {
                "All sessions".to_owned()
            }
        } else {
            format!("Inbox  {attention}")
        };
        let ix = mx.saturating_sub(if compact { 10 } else { 16 });
        if ix >= x + 8 {
            line(
                f,
                ix,
                top,
                mx - ix - 1,
                &inbox,
                if attention > 0 && !self.inbox {
                    GOLD
                } else {
                    SOFT
                },
            );
            self.targets
                .push((Rect::new(ix, top, mx - ix - 1, 1), Action::Inbox));
        }
        if roomy {
            let bar = Rect::new(x, search - 1, w, 3);
            paint(f, bar, FIELD);
            f.render_widget(
                Block::bordered()
                    .border_type(ratatui::widgets::BorderType::Rounded)
                    .border_style(Style::new().fg(if self.query.is_empty() { RULE } else { MINT })),
                bar,
            );
        }
        let offset = if roomy { 3 } else { 1 };
        line(f, x + offset, search, 1, "›", MINT);
        let placeholder = if compact {
            "Search…"
        } else if self.inbox {
            "Search inbox…"
        } else {
            "Search sessions and agents…"
        };
        let label = if self.query.is_empty() {
            placeholder.to_owned()
        } else {
            format!("{}▏", self.query)
        };
        let counter = if rows.len() > page {
            format!("{} / {}", self.pos + 1, rows.len())
        } else {
            String::new()
        };
        let counter_width = if counter.is_empty() { 0 } else { 11 };
        line(
            f,
            x + offset + 3,
            search,
            w.saturating_sub(offset + 5 + counter_width),
            &label,
            if self.query.is_empty() { DIM } else { FG },
        );
        if !counter.is_empty() {
            line(f, x + w - 11, search, 10, &counter, DIM);
        }
        let project = w >= 91 && !compact;
        let agent_width = if w >= 76 { 18 } else { 15 };
        let status_width = if w >= 66 { 16 } else { 11 };
        let agent_x = w.saturating_sub(status_width + agent_width + 3);
        let project_x = if project { agent_x - 18 } else { agent_x };
        let task_x = if compact { 4 } else { 6 };
        let task_end = if compact { w - 1 } else { project_x - 2 };
        if roomy {
            let y = first - 2;
            line(f, x + task_x, y, 12, "SESSION", DIM);
            if project {
                line(f, x + project_x, y, 12, "PROJECT", DIM);
            }
            line(f, x + agent_x, y, 10, "AGENT", DIM);
            line(f, x + w - 8, y, 6, "STATUS", DIM);
        }
        if rows.is_empty() {
            line(
                f,
                x + 2,
                first,
                w - 3,
                if self.inbox && self.query.is_empty() {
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
            let (name, folder, agent, state, active) = match row {
                Row::Session(id) => {
                    let t = self.tab(id);
                    (
                        t.task.clone(),
                        basename(&t.cwd),
                        t.program.clone(),
                        t.state.clone(),
                        t.port.to_string() == self.active,
                    )
                }
                Row::New | Row::Agent(_) => {
                    let key = if let Row::Agent(k) = row {
                        k
                    } else {
                        &self.chosen
                    };
                    let Some(a) = self.card(key) else { continue };
                    let title = if matches!(row, Row::New) && !compact {
                        "New session".to_owned()
                    } else {
                        format!("New {}", a.name)
                    };
                    (
                        title,
                        basename(&self.data.workspace),
                        a.name.clone(),
                        a.state.clone(),
                        false,
                    )
                }
            };
            let new = !matches!(row, Row::Session(_));
            let (mark, color) = match state.as_str() {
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
            self.targets.push((rec, Action::At(i)));
            if focus {
                paint(f, rec, ACTIVE);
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
            line(f, x + task_x, y, task_end - task_x, &name, title_color);
            if focus {
                f.buffer_mut().set_style(
                    Rect::new(x + task_x, y, task_end - task_x, 1),
                    Style::new().bold(),
                );
            }
            if compact {
                if h == 2 {
                    let sub = if new {
                        format!("{}  ·  {}", folder, state)
                    } else {
                        format!("{agent}  ·  {state}")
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
                if project {
                    line(
                        f,
                        x + project_x,
                        y,
                        16,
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
                    if self.inbox || self.quick || !self.query.is_empty() {
                        "shown"
                    } else {
                        "sessions"
                    }
                ),
                DIM,
            );
        } else {
            paint(f, Rect::new(x, bottom, w, 1), STATS);
            let metric = stats(self.metrics, w);
            if self.offline {
                line(f, x + 2, bottom, 16, "Offline", CORAL);
            } else if self.metrics[0].is_none() {
                line(f, x + 2, bottom, 16, "Connecting…", DIM);
            } else {
                let fields = metric.split("   CPU ").collect::<Vec<_>>();
                line(f, x + 2, bottom, 13, fields[0], MINT);
                line(
                    f,
                    x + if w >= 72 { 24 } else { 18 },
                    bottom,
                    12,
                    &format!("CPU {:>3}%", self.metrics[1].unwrap_or(0).min(100)),
                    SOFT,
                );
                if w >= 62 {
                    line(
                        f,
                        x + w - 29,
                        bottom,
                        12,
                        &format!("↓ {}", rate(self.metrics[2])),
                        SOFT,
                    );
                    line(
                        f,
                        x + w - 13,
                        bottom,
                        12,
                        &format!("↑ {}", rate(self.metrics[3])),
                        SOFT,
                    );
                } else {
                    line(
                        f,
                        x + w - 13,
                        bottom,
                        12,
                        &format!("↓ {}", rate(self.metrics[2])),
                        SOFT,
                    );
                }
            }
        }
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
        let select = |tasks: bool| -> Vec<(String, Color)> {
            self.data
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
            Action::Menu => {
                let mut items = Vec::new();
                let heading = if let Some(t) = &tab {
                    items.push((Action::At(self.pos), "Open session", "Enter"));
                    items.push((Action::Details, "Session details", ""));
                    items.push((Action::Handoff, "Hand off to…", "Ctrl G"));
                    if !t.tree.is_empty() {
                        items.push((Action::Compare, "Compare changes", "Ctrl D"));
                    }
                    format!("{}  ·  {}", t.number(), t.task)
                } else {
                    if row.is_some() {
                        items.push((Action::At(self.pos), "Open", "Enter"));
                    }
                    "Actions".into()
                };
                items.extend([
                    (Action::Agents, "Choose agent…", "Ctrl A"),
                    (Action::Quick, "Switch session", "Ctrl K"),
                    (
                        Action::Inbox,
                        if self.inbox { "All sessions" } else { "Inbox" },
                        "Ctrl O",
                    ),
                    (Action::Parallel, "Run in parallel…", "Ctrl P"),
                    (
                        Action::Tabs,
                        if self.tabs {
                            "Hide side tabs"
                        } else {
                            "Show side tabs"
                        },
                        "Ctrl T",
                    ),
                    (Action::Refresh, "Refresh", "Ctrl R"),
                ]);
                if !self.data.tabs.is_empty() {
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
                let options = items
                    .iter()
                    .map(|(_, label, key)| (format!("{label:<34}{key:>9}"), TEXT))
                    .collect::<Vec<_>>();
                let index = choose(self, term, &heading, &options, 0)?;
                return self.action(term, items[index].0, row);
            }
            Action::Details => {
                if let Some(t) = tab {
                    info(
                        self,
                        term,
                        &format!("{}   {}", t.number(), t.task),
                        &format!(
                            "{}   ·   {}   ·   {}\n\n{}\nPreview     localhost:{}",
                            t.program,
                            t.state,
                            if t.attached { "Attached" } else { "Detached" },
                            t.cwd,
                            t.port
                        ),
                    )?;
                }
            }

            Action::Refresh if self.offline => self.reconnect = true,
            Action::Refresh => self.refresh()?,
            Action::Quick => {
                self.quick = !self.quick;
                self.inbox = false;
                self.reset();
            }
            Action::Inbox => {
                self.inbox = !self.inbox;
                self.quick = false;
                self.reset();
            }
            Action::Cycle => {
                let keys = self
                    .data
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
                self.quick = false;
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
                let mut options = select(false);
                options.push(("+ Add agent".into(), MINT));
                let i = choose(
                    self,
                    term,
                    "Choose an agent",
                    &options,
                    self.data
                        .agents
                        .iter()
                        .position(|a| a.id == self.chosen)
                        .unwrap_or(0),
                )?;
                if let Some(a) = self.data.agents.get(i) {
                    ensure!(a.installed, "Install this command on the host first.");
                    self.chosen = a.id.clone();
                } else {
                    ensure!(!self.demo, "Demo only");
                    let name = input(self, term, "Agent name", "", "")?;
                    let command = input(
                        self,
                        term,
                        "Command on host",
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
                        "Add agent",
                        &format!("{name}\n{command}\n{warm} spares will start automatically."),
                    )?;
                    let response = client::rpc(
                        json!({"action":"add","name":name,"command":command,"warm":warm,"positional":positional}),
                    )?;
                    self.chosen = text(&response, "chosen");
                    self.refresh()?;
                }
                self.inbox = false;
                self.quick = false;
                self.reset();
            }
            Action::Parallel => {
                let agents = self
                    .data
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
                    "Git repository on host",
                    "Start from the same committed HEAD in separate worktrees.",
                    tab.as_ref().map_or("~/", |t| &t.cwd),
                )?;
                let task = input(self, term, "Shared task", &chosen.join("   ·   "), "")?;
                ensure!(!task.is_empty(), "Enter a task.");
                confirm(
                    self,
                    term,
                    "Start parallel sessions",
                    &format!(
                        "{}\n{repo}\n\n{task}\n\nEach agent gets its own branch. Uncommitted files stay behind. Providers may charge for usage.",
                        chosen.join(", ")
                    ),
                )?;
                ensure!(!self.demo, "Demo only");
                let reply = client::rpc(
                    json!({"action":"parallel","agents":chosen,"repo":repo,"task":task}),
                )?;
                self.refresh()?;
                self.inbox = false;
                self.quick = false;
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
                        &client::rpc(json!({"action":"compare","source":tab.reference()}))?,
                        "text",
                    )
                };
                info(self, term, "Changes since the shared commit", &message)?;
            }
            Action::Handoff => {
                let tab = tab.context("Highlight a session to hand off.")?;
                let options = select(true);
                ensure!(!options.is_empty(), "No task adapters configured.");
                let i = choose(self, term, "Hand off to", &options, 0)?;
                let a = self
                    .data
                    .agents
                    .iter()
                    .filter(|a| a.tasks && a.installed)
                    .nth(i)
                    .unwrap();
                let cwd = input(
                    self,
                    term,
                    "Project directory on host",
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
                    client::rpc(json!({"action":"brief","source":tab.reference(),"cwd":cwd}))?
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
                return Ok(Some(client::rpc(
                    json!({"action":"handoff","agent":a.id,"source":tab.reference(),"cwd":brief["cwd"],"text":message}),
                )?));
            }
            Action::Close => {
                let tab = if let Some(t) = tab {
                    t
                } else {
                    let list = self
                        .data
                        .tabs
                        .iter()
                        .map(|t| (format!("{}   {}", t.number(), t.task), rgb(&t.color)))
                        .collect::<Vec<_>>();
                    ensure!(!list.is_empty(), "No open sessions");
                    self.data.tabs[choose(self, term, "Close a terminal", &list, 0)?].clone()
                };
                if choose(
                    self,
                    term,
                    &format!("Stop {}  ·  {}?", tab.number(), tab.task),
                    &[
                        ("Cancel".into(), FG),
                        ("Stop all processes in this tab".into(), CORAL),
                    ],
                    0,
                )? == 1
                {
                    if self.demo {
                        self.data.tabs.retain(|t| t.target != tab.target)
                    } else {
                        self.update(client::close(&tab)?);
                    }
                }
            }
            Action::At(_) => match row {
                Some(Row::Session(_)) => {
                    if !self.demo {
                        return Ok(Some(tab.unwrap().reference()));
                    }
                }
                Some(Row::Agent(_) | Row::New) => {
                    if let Some(Row::Agent(id)) = row {
                        self.chosen = id.clone()
                    }
                    if !self.demo {
                        let data = client::rpc(json!({"action":"open","agent":self.chosen}))?;
                        let _ = private(&state().join("agent"), self.chosen.as_bytes());
                        return Ok(Some(data));
                    }
                }
                None => {}
            },
        }
        Ok(None)
    }
    pub fn switching(&self) -> bool {
        self.quick || self.popup || self.side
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
        terminal::enable_raw_mode()?;
        let _restore = Restore;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        let mut down = None;
        loop {
            if self.reconnect {
                self.reconnect = false;
                match client::direct() {
                    Ok((data, stream)) => {
                        *rx = Some(stream);
                        self.offline = false;
                        self.metrics = [None; 4];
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
                        Update::Meter(m) => self.metrics = m,
                        Update::Offline => self.offline = true,
                    }
                }
            }
            let rows = self.rows();
            term.draw(|f| self.draw(f, &rows))?;
            let timeout = if self.motion { 145 } else { 550 };
            if !event::poll(Duration::from_millis(timeout))? {
                continue;
            }
            let Some(event) = visible_event(&term)? else {
                down = None;
                continue;
            };
            let action = match event {
                Event::Mouse(m) => {
                    let hit = self
                        .targets
                        .iter()
                        .rev()
                        .find(|(r, _)| r.contains((m.column, m.row).into()))
                        .map(|p| p.1);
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
                            if let Some(Action::At(i)) = hit {
                                self.pos = i
                            }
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
                            } else if self.inbox || self.quick && !self.popup {
                                self.inbox = false;
                                self.quick = self.popup;
                                self.reset()
                            } else {
                                return Ok(None);
                            }
                            None
                        }
                        K::Right | K::Char('?') => Some(Action::Menu),
                        K::Tab => Some(Action::Cycle),
                        K::Char(c) if ctrl => match c {
                            'a' => Some(Action::Agents),
                            'o' => Some(Action::Inbox),
                            'p' => Some(Action::Parallel),
                            'g' => Some(Action::Handoff),
                            'd' => Some(Action::Compare),
                            'r' => Some(Action::Refresh),
                            't' => Some(Action::Tabs),
                            'k' => Some(Action::Quick),
                            'x' => Some(Action::Close),
                            'u' => {
                                self.reset();
                                None
                            }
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
                        K::Backspace => {
                            self.query.pop();
                            self.pos = 0;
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
                match self.action(&mut term, a, row) {
                    Ok(Some(data)) => return Ok(Some(data)),
                    Ok(None) if self.side && was_enabled && !self.tabs => return Ok(None),
                    Err(e) if !e.is::<Cancel>() => {
                        let _ = info(self, &mut term, "dev", &clean(&e.to_string()));
                    }
                    _ => {}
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
        Err(Cancel.into())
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
                10.min(r.height - height - 4)
            } else {
                (r.height - height - 4) / 2
            };
            paint(f, r, BG);
            if !p.side && r.width >= 76 {
                let mut behind = Picker::new(p.data.clone(), true, false, false);
                behind.motion = false;
                behind.inbox = p.inbox;
                behind.start = p.start;
                behind.chosen = p.chosen.clone();
                behind.pos = p.pos;
                behind.quick = p.quick;
                behind.query = p.query.clone();
                behind.metrics = p.metrics;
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
                        && let Some(agent) = p.data.agents.get(i)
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
                "Enter Continue   Ctrl-U Clear   Esc Back"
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
                K::Esc => return Err(Cancel.into()),
                K::Enter => return Ok((pos, val.trim().to_string())),
                K::Char('c') if k.modifiers.contains(M::CONTROL) => return Err(Cancel.into()),
                K::Char('u') if k.modifiers.contains(M::CONTROL) => val.clear(),
                K::Char(c) if edit.is_some() && !c.is_control() && val.len() < 3200 => val.push(c),
                K::Backspace => {
                    val.pop();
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
    fn renders_small_and_large_screens() {
        let mut p = Picker::new(fixture(), true, false, false);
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
            for (quick, side, inbox) in [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true),
            ] {
                p.quick = quick;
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
    fn search_and_inbox() {
        let mut p = Picker::new(fixture(), true, false, false);
        p.query = "orb".into();
        assert_eq!(p.rows().len(), 2);
        p.query = "claude".into();
        assert!(p.rows().contains(&Row::Agent("claude".into())));
        p.reset();
        p.inbox = true;
        assert_eq!(p.rows().len(), 2);
    }
    #[test]
    fn fixed_metrics() {
        let sizes = [0, 12, 9900, 100000, 10000000000000000];
        for n in sizes {
            assert_eq!(rate(Some(n)).len(), 9);
        }
        assert_eq!(
            stats([Some(8), Some(77), None, None], 52).chars().count(),
            stats([Some(10000), Some(100), Some(99999), Some(6000)], 52)
                .chars()
                .count()
        );
    }
    #[test]
    fn selection_survives_refresh() {
        let mut p = Picker::new(fixture(), true, false, false);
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
        let mut p = Picker::new(fixture(), true, false, false);
        let mut v = fixture();
        v.tabs.pop();
        v.stamp = 5;
        p.update(v);
        p.update(fixture());
        assert_eq!(p.data.tabs.len(), 4);
    }
    #[test]
    fn home_is_quiet_and_rows_are_stable() {
        for w in [49, 53, 58, 80, 110] {
            let mut p = Picker::new(fixture(), true, false, false);
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, 31)).unwrap();
            for quick in [false, true] {
                p.quick = quick;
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
