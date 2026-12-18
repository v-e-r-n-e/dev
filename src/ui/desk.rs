//! Client-only, full-screen reports. No account or inbox data travels on the session feed.
use super::*;
#[path = "overview.rs"]
pub(super) mod overview;
use std::sync::mpsc;
pub(super) struct Entry {
    pub id: String,
    pub title: String,
    pub note: String,
    pub body: Vec<Line<'static>>,
    pub tone: Color,
    table: Option<Box<overview::Row>>,
    question: Option<Value>,
}
impl Entry {
    pub fn new(id: &str, title: &str, note: &str) -> Self {
        Self {
            id: id.into(),
            title: clean(title),
            note: clean(note),
            body: vec![],
            tone: MINT,
            table: None,
            question: None,
        }
    }
    pub fn row(&mut self, s: &str, color: Color) {
        self.body.push(Line::styled(clean_line(s), color))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Open,
    Answered,
    Withdrawn,
    Overview,
    Budget,
    Tokens,
    Limits,
    Accounts,
    Projects,
    Sessions,
    History,
    Records,
    Alerts,
    Sources,
    Setup,
}
impl Section {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Answered => "Answered",
            Self::Withdrawn => "Withdrawn",
            Self::Overview => "Overview",
            Self::Budget => "Budget",
            Self::Tokens => "Tokens",
            Self::Limits => "Limits",
            Self::Accounts => "Accounts",
            Self::Projects => "Projects",
            Self::Sessions => "Sessions",
            Self::History => "History",
            Self::Records => "Records",
            Self::Alerts => "Alerts",
            Self::Sources => "Sources",
            Self::Setup => "Setup",
        }
    }
    fn has_period(self) -> bool {
        matches!(self, Self::Projects | Self::Sessions)
    }
    fn primary(self) -> bool {
        !matches!(self, Self::History | Self::Records | Self::Sources)
    }
}
pub(super) struct Page(pub Section, pub Vec<Entry>);
fn questions(items: &[Value]) -> Vec<Page> {
    let (mut open, mut answered, mut withdrawn) = (vec![], vec![], vec![]);
    for q in items {
        let (items, blocking) = match q["status"].as_str() {
            Some("answered") => (&mut answered, false),
            Some("withdrawn") => (&mut withdrawn, false),
            Some("open") => (&mut open, q["blocking"] == true),
            _ => continue,
        };
        if !valid_question_id(&text(q, "id")) {
            continue;
        }
        let label = ["from", "topic", "asked"]
            .iter()
            .map(|k| {
                let value = clean(&text(q, k));
                if *k == "asked"
                    && let Ok(when) = chrono::DateTime::parse_from_rfc3339(&value)
                {
                    return when
                        .with_timezone(&chrono::Local)
                        .format("%b %e %H:%M")
                        .to_string();
                }
                value
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        let title = markdown::summary(&text(q, "question"));
        let mut e = Entry::new(&text(q, "id"), &title, &label);
        if q["status"] == "open" {
            e.question = Some(q.clone());
        }
        if q["status"] == "answered" {
            e.row("Answered", MINT);
        }
        if q["status"] == "withdrawn" {
            e.row("Withdrawn", GOLD);
        }
        if blocking {
            e.tone = CORAL;
            e.row("Waiting on you", CORAL);
        }
        e.body.extend(markdown::rich(&text(q, "question")));
        for (key, name) in [
            ("chosen", "Selected"),
            ("answer", "Answer"),
            ("reason", "Reason"),
            ("context", "Context"),
            ("options", "Choices"),
            ("recommend", "Recommended"),
        ] {
            if key == "options" && e.question.is_some() {
                continue;
            }
            if key == "options" {
                if let Some(opts) = q[key].as_array().filter(|a| !a.is_empty()) {
                    e.row(name, MINT);
                    for (i, o) in opts.iter().enumerate() {
                        let v = o.as_str().unwrap_or_default();
                        e.body.extend(markdown::rich(&format!("{}. {v}", i + 1)));
                    }
                }
            } else if let Some(v) = q[key].as_str().filter(|s| !s.trim().is_empty()) {
                e.row(name, MINT);
                e.body.extend(markdown::rich(v));
            }
        }
        items.push(e);
    }
    open.sort_by_key(|e| e.tone != CORAL);
    vec![
        Page(Section::Open, open),
        Page(Section::Answered, answered),
        Page(Section::Withdrawn, withdrawn),
    ]
}
pub(super) fn sample_question() -> Value {
    json!({"id":"demo","status":"open","asked":(chrono::Utc::now()-chrono::Duration::minutes(4)).to_rfc3339(),"topic":"export","question":"The artwork is ready. **Which format** should we export?","from":"Canvas","context":"## Delivery\n- Preserve transparency\n- Keep the file under `1 MB`","options":["PNG","SVG"],"recommend":"SVG","blocking":true})
}
pub(super) fn queue(args: &[&str]) -> Result<Value> {
    let out = Command::new(tools::adapter())
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    ensure!(out.status.success(), "Queue unavailable");
    Ok(serde_json::from_slice(&out.stdout)?)
}

pub(super) enum Report {
    Drawdown,
    Decision(String),
    History,
}
impl Report {
    fn fetch(&self, demo: bool) -> Result<Vec<Page>> {
        if let Self::Decision(id) = self {
            ensure!(valid_question_id(id), "Invalid question ID");
            let item = if demo {
                sample_question()
            } else {
                reply::detail(id)?
            };
            ensure!(item["id"] == *id, "Question changed");
            let mut pages = questions(&[item]);
            pages.retain(|p| !p.1.is_empty());
            ensure!(!pages.is_empty(), "Question unavailable");
            return Ok(pages);
        }
        let data = if demo {
            Value::Array(vec![sample_question()])
        } else {
            queue(&["list", "--all", "--json"])?
        };
        let mut pages = questions(data.as_array().context("Invalid queue")?);
        if matches!(self, Self::History) {
            pages.retain(|p| p.0 != Section::Open);
        }
        Ok(pages)
    }
}
pub(crate) fn valid_question_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
#[derive(Default)]
pub(super) struct Notice {
    pub text: String,
    pub warning: bool,
}
impl Notice {
    fn info(text: &str) -> Self {
        Self {
            text: text.into(),
            warning: false,
        }
    }
    pub(super) fn warn(text: &str) -> Self {
        Self {
            text: text.into(),
            warning: true,
        }
    }
}
#[derive(Default)]
struct View {
    decision: bool,
    summary: Option<overview::Overview>,
    cards: Vec<(Rect, usize)>,
    return_to: Option<(Option<String>, String)>,
    pages: Vec<Page>,
    tab: usize,
    sel: usize,
    scroll: u16,
    filter: String,
    search: bool,
    tabs: Vec<(Rect, usize)>,
    appearance: Appearance,
    sessions: layout::SessionsLink,
    search_box: Rect,
    more: Rect,
    menu: Rect,
    list_only: bool,
    rows: Vec<(Rect, usize)>,
    split: u16,
    limit: u16,
    status: Notice,
    reply: reply::Composer,
    detail: bool,
}
impl View {
    fn list(&self) -> Vec<&Entry> {
        let needle = self.filter.to_lowercase();
        self.pages
            .get(self.tab)
            .into_iter()
            .flat_map(|p| p.1.iter())
            .filter(|v| {
                needle.is_empty()
                    || v.title.to_lowercase().contains(&needle)
                    || v.note.to_lowercase().contains(&needle)
                    || v.body
                        .iter()
                        .any(|l| l.to_string().to_lowercase().contains(&needle))
            })
            .collect()
    }
    fn id(&self) -> Option<String> {
        self.list().get(self.sel).map(|e| e.id.clone())
    }
    fn section(&self) -> Option<Section> {
        self.pages.get(self.tab).map(|p| p.0)
    }
    fn update(&mut self, pages: Vec<Page>) {
        let section = self.section();
        let id = self.id();
        self.pages = pages;
        if self.decision {
            self.reply.sync(
                self.pages
                    .first()
                    .and_then(|p| p.1.first())
                    .and_then(|e| e.question.clone()),
            );
        }
        self.tab = self
            .pages
            .iter()
            .position(|p| Some(p.0) == section)
            .unwrap_or(0);
        if self.section() != section {
            self.return_to = None;
            self.detail = false;
            self.filter.clear();
        }
        let list = self.list();
        if let Some(i) = list.iter().position(|v| Some(&v.id) == id.as_ref()) {
            self.sel = i
        } else {
            self.sel = self.sel.min(list.len().saturating_sub(1));
            self.scroll = 0;
            self.detail = false
        }
    }
    fn select(&mut self, i: usize) {
        self.sel = i.min(self.list().len().saturating_sub(1));
        self.scroll = 0
    }
    fn page(&mut self, i: usize) {
        self.tab = i % self.pages.len().max(1);
        self.select(0);
        self.detail = false;
    }
    fn back(&mut self) -> bool {
        if self.search || !self.filter.is_empty() {
            self.search = false;
            self.filter.clear();
            self.select(0);
        } else if let Some((id, filter)) = self.return_to.take() {
            self.filter = filter;
            self.page(0);
            let pos = self
                .list()
                .iter()
                .position(|e| Some(&e.id) == id.as_ref())
                .unwrap_or(0);
            self.select(pos);
        } else if self.detail {
            self.detail = false;
        } else {
            return true;
        }
        false
    }
    fn draw(&mut self, f: &mut Frame, q: bool, demo: bool) {
        let area = f.area();
        paint(f, area, BG);
        self.tabs.clear();
        self.cards.clear();
        self.rows.clear();
        self.search_box = Rect::default();
        self.menu = Rect::default();

        self.more = Rect::default();
        if area.width < 26 || area.height < 9 {
            self.sessions = layout::SessionsLink::default();
            line(f, 0, 0, area.width, "Expand terminal", DIM);
            return;
        }
        let frame = Surface::new(area, area.width < 58, false);
        let Surface { x, w, top, bottom } = frame;
        let title = if self.decision {
            "Question"
        } else if q {
            "History"
        } else {
            "Drawdown"
        };
        let count = self.list().len();
        if q {
            self.sessions.draw_inbox(f, frame, title);
        } else {
            self.sessions.draw(f, frame, title);
        }
        self.menu = frame.actions(f, w < 54, false);
        let compact = self.appearance.compact || area.height < 23 || w < 54;
        let bar_y = top + if area.height >= 18 { 2 } else { 1 };
        let bar_height = if compact { 1 } else { 3 };
        if !self.decision {
            self.search_box = Rect::new(x, bar_y, w, bar_height);
            let hint = if q {
                "Search questions and answers…"
            } else {
                "Search this report…"
            };
            frame.search(f, self.search_box, &self.filter, hint, self.search, "");
        }
        let nav_y = if self.decision {
            bar_y
        } else {
            bar_y + bar_height + u16::from(area.height >= 18)
        };
        let body = if self.decision {
            bar_y
        } else {
            nav_y + 1 + u16::from(area.height >= 18)
        };
        let mut left = x;
        let mut hidden = false;
        let end = x + w;
        let current = self.section();
        let nav = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, p)| p.0.primary())
            .collect::<Vec<_>>();
        let label = |p: &Page| {
            if q {
                format!("{}  {}", p.0.title(), p.1.len())
            } else {
                p.0.title().to_owned()
            }
        };
        let needed: u16 = nav.iter().map(|(_, p)| label(p).len() as u16 + 3).sum();
        let fit = needed + if nav.len() < self.pages.len() { 9 } else { 0 } <= w;
        for (i, p) in self.pages.iter().enumerate() {
            if self.decision {
                break;
            }
            let pin = !q && w >= 39 && matches!(p.0, Section::Overview | Section::Tokens);
            if (!fit && i != self.tab && !pin) || (!p.0.primary() && i != self.tab) {
                hidden = true;
                continue;
            }
            let name = label(p);
            let width = name.len() as u16 + 3;
            if left + width > end - if q && fit { 0 } else { 8 } {
                hidden = true;
                continue;
            }
            let rect = Rect::new(left, nav_y, width, 1);
            frame.tab(f, rect, &name, i == self.tab);
            self.tabs.push((rect, i));
            left += width;
        }
        if hidden {
            self.more = Rect::new(left, nav_y, 8, 1);
            frame.tab(f, self.more, "More ▾", false);
        }
        if w >= 58 {
            let status = if demo {
                "Sample data"
            } else {
                &self.status.text
            };
            right(
                f,
                self.menu.x - 3,
                top,
                w - 46,
                status,
                if self.status.warning { GOLD } else { DIM },
            );
        }
        if self.board() {
            if w < 38 || bottom.saturating_sub(body) < 6 {
                line(f, x + 2, body, w - 4, "Expand terminal", DIM);
                return;
            }
            self.draw_overview(f, frame, body);
            return;
        }
        let bottom = self.reply.draw(f, frame, body, demo, self.status.warning);
        let narrow = w < 70;
        let width = if self.decision {
            0
        } else if narrow {
            if self.detail { 0 } else { w }
        } else {
            (w * 2 / 5).min(52)
        };
        self.split = x + width;
        self.list_only = width == w;
        let stride = if self.appearance.compact && w >= 98 {
            1
        } else {
            2
        };
        let capacity = ((bottom - body) / stride).max(1) as usize;
        let skip = self.sel.saturating_sub(capacity - 1);
        let mut hits = vec![];
        let items = self.list();
        if width > 0 {
            for (j, e) in items.iter().skip(skip).take(capacity).enumerate() {
                let y = body + j as u16 * stride;
                let selected = skip + j == self.sel;
                let rect = Rect::new(x, y, width, stride);
                if selected {
                    paint(f, rect, ACTIVE);
                    line(f, x, y, 1, "▎", MINT);
                } else if self.appearance.stripes && (j + skip) % 2 == 1 {
                    paint(f, rect, STRIPE)
                }
                line(
                    f,
                    x + 2,
                    y,
                    1,
                    if e.tone == CORAL { "!" } else { "○" },
                    e.tone,
                );
                let reserved = if current == Some(Section::Tokens) && stride == 1 {
                    let count = e.note.trim_end_matches(" tokens");
                    let len = (Line::from(count).width() as u16).min(width - 12);
                    right(
                        f,
                        x + width - 2,
                        y,
                        len,
                        count,
                        if selected { MINT } else { SOFT },
                    );
                    len + 2
                } else {
                    0
                };
                line(
                    f,
                    x + 5,
                    y,
                    width - 6 - reserved,
                    &e.title,
                    if selected { FG } else { TEXT },
                );
                if stride == 2 {
                    line(
                        f,
                        x + 5,
                        y + 1,
                        width - 6,
                        &e.note,
                        if selected { SOFT } else { DIM },
                    );
                }
                hits.push((rect, skip + j));
            }
        }
        let mut limit = 0;
        if items.is_empty() {
            let msg = if !self.filter.is_empty() {
                "No matches"
            } else if self.pages.is_empty() {
                &self.status.text
            } else if q {
                "No questions here"
            } else {
                "No readings yet"
            };
            line(f, x + 2, body, w - 4, msg, DIM);
        } else if width < w {
            let entry = items[self.sel.min(items.len() - 1)];
            let panel = Rect::new(
                self.split + u16::from(width != 0),
                body,
                w - width - u16::from(width != 0),
                bottom - body,
            );
            paint(f, panel, FIELD);
            let l = panel.x + 2;
            let inner = panel.width - 4;
            let mut content = Vec::new();
            if !q || self.detail {
                content.push(Line::styled(
                    entry.title.clone(),
                    Style::new().fg(FG).bold(),
                ));
            }
            if !entry.note.is_empty() {
                content.push(Line::styled(entry.note.clone(), SOFT));
            }
            content.push(Line::default());
            content.extend(entry.body.iter().cloned());
            if let Some(question) = &entry.question {
                let options = usage::array(&question["options"]);
                if options.len() > self.reply.visible_choices()
                    || options.iter().any(|o| {
                        o.as_str()
                            .is_some_and(|v| Line::from(v).width() + 7 > w as usize)
                    })
                {
                    for (i, opt) in options.iter().enumerate() {
                        if let Some(choice) = opt.as_str() {
                            content.extend(markdown::rich(&format!("{}. {choice}", i + 1)));
                        }
                    }
                }
            }
            let paragraph = Paragraph::new(content).wrap(Wrap { trim: false });
            let margin = u16::from(panel.height > 5);
            let viewport = Rect::new(l, body + margin, inner, panel.height - margin);
            limit = paragraph
                .line_count(inner)
                .saturating_sub(viewport.height as usize)
                .min(u16::MAX as usize) as u16;
            f.render_widget(paragraph.scroll((self.scroll.min(limit), 0)), viewport);
        }
        self.rows = hits;
        self.limit = limit;
        self.scroll = self.scroll.min(limit);
        if self.reply.active() {
            return;
        }
        let title = if self.status.warning || w < 58 && !demo {
            self.status.text.as_str()
        } else {
            current.map_or("", Section::title)
        };
        frame.footer(
            f,
            title,
            &format!("{} / {count}", (self.sel + 1).min(count)),
            if self.status.warning { GOLD } else { SOFT },
        );
    }
    fn all_sections(&mut self, blank: &Picker, t: &mut Screen) -> Result<()> {
        let opts = self
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                (
                    format!(
                        "{}   {}",
                        if p.0 == Section::Tokens {
                            "T".into()
                        } else {
                            ((i + 1) % 10).to_string()
                        },
                        p.0.title()
                    ),
                    SOFT,
                )
            })
            .collect::<Vec<_>>();
        if !opts.is_empty()
            && let Ok(idx) = choose(blank, t, "All sections", &opts, self.tab)
        {
            self.page(idx);
        }
        Ok(())
    }
}
pub fn run_drawdown(args: &[String]) -> Result<()> {
    let demo = args.iter().any(|v| v == "--demo");
    if usage::command(args, demo)? {
        return Ok(());
    }
    let (mut term, restore) = enter_screen()?;
    if show(&mut term, Report::Drawdown, demo, false)? == Exit::Sessions {
        drop(term);
        drop(restore);
        return client::resume_picker(demo);
    }
    Ok(())
}

#[derive(PartialEq)]
pub(super) enum Exit {
    Close,
    Sessions,
}

pub(super) fn show(term: &mut Screen, report: Report, demo: bool, embedded: bool) -> Result<Exit> {
    let q = !matches!(report, Report::Drawdown);
    let _viewing = match &report {
        Report::Decision(id) if !demo => client::Viewing::begin(id),
        _ => None,
    };
    let blank = Picker::new(Snapshot::default(), true, false);
    let mut v = View {
        decision: matches!(report, Report::Decision(_)),
        appearance: if demo {
            Appearance::default()
        } else {
            Appearance::read()
        },
        status: Notice::info("Loading…"),
        ..Default::default()
    };
    let (tx, rx) = mpsc::sync_channel(1);
    enum Request {
        Refresh(u32),
        Submit(Box<reply::Submission>),
    }
    let (refresh, wake) = mpsc::channel();
    let mut window = 0usize;
    const DAYS: [u32; 5] = [0, 1, 7, 30, 90];
    std::thread::spawn(move || {
        let mut days = 0;
        let mut saved = None;
        let mut sample = sample_question();
        loop {
            let res = if demo && matches!(report, Report::Decision(_)) {
                let mut pages = questions(std::slice::from_ref(&sample));
                pages.retain(|p| !p.1.is_empty());
                Ok((pages, Notice::info("Sample data"), None))
            } else if q {
                report
                    .fetch(demo)
                    .map(|p| (p, Notice::info("Private queue"), None))
            } else {
                usage::load(demo, days)
            };
            if tx.send((res, saved.take())).is_err() {
                break;
            }
            let delay = match report {
                Report::Decision(_) => 2,
                Report::History => 5,
                Report::Drawdown => 20,
            };
            match wake.recv_timeout(Duration::from_secs(delay)) {
                Ok(Request::Refresh(d)) => days = d,
                Ok(Request::Submit(action)) => {
                    saved = Some(if demo {
                        action.simulate(&mut sample);
                        true
                    } else {
                        action.submit().is_ok()
                    });
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    });
    let mut dirty = true;
    let mut first = true;
    let mut loading = true;
    loop {
        // Give fast local reads one frame to finish. A slow queue still gets
        // a responsive loading view without a full 160 ms polling delay.
        let update = if first {
            rx.recv_timeout(Duration::from_millis(16)).ok()
        } else {
            rx.try_recv().ok()
        };
        if let Some((update, saved)) = update {
            if v.reply.busy && saved.is_none() {
                continue;
            }
            if let Some(ok) = saved {
                v.reply.finish(!ok);
            }
            loading = false;
            match update {
                Ok((pages, status, summary)) => {
                    v.summary = summary;
                    v.update(pages);
                    v.status = status
                }
                Err(_) => {
                    v.status = Notice::warn(if q {
                        "Queue offline  ·  check q status"
                    } else {
                        "Reading unavailable"
                    })
                }
            };
            dirty = true
        }
        if first {
            transition(term, |f| v.draw(f, q, demo))?;
            if !embedded {
                client::report_painted("drawdown")?;
            }
            first = false;
            dirty = false;
        } else if dirty {
            term.draw(|f| v.draw(f, q, demo))?;
            dirty = false;
        }
        if !event::poll(Duration::from_millis(if loading { 16 } else { 160 }))? {
            continue;
        }
        let mut open = false;
        let mut event = event::read()?;
        if q && matches!(&event,Event::Key(k) if k.kind!=KeyEventKind::Release && k.modifiers.contains(M::CONTROL) && k.code==K::Char('o'))
        {
            return Ok(Exit::Close);
        }
        if v.decision && v.reply.active() && term.size()?.width >= 26 && term.size()?.height >= 9 {
            match v.reply.event(&event, v.status.warning) {
                reply::Intent::Submit(job) => {
                    refresh
                        .send(Request::Submit(job))
                        .map_err(|_| anyhow::anyhow!("Queue offline"))?;
                    dirty = true;
                    loading = true;
                    continue;
                }
                reply::Intent::Redraw => {
                    dirty = true;
                    continue;
                }
                reply::Intent::Pass => {}
            }
        }
        let click = match event {
            Event::Mouse(m) if m.kind == Mouse::Down(MouseButton::Left) => {
                Some(Position::new(m.column, m.row))
            }
            _ => None,
        };
        let menu = matches!(event,Event::Key(k) if k.kind!=KeyEventKind::Release && k.code==K::Char('?') && !v.search)
            || click.is_some_and(|pt| v.menu.contains(pt));
        if menu {
            let mut actions = Vec::new();
            if !v.decision {
                actions.extend([("Search", K::Char('/')), ("All sections", K::Char('m'))]);
            }
            actions.push(("Refresh", K::Char('r')));
            if v.section().is_some_and(Section::has_period) && !q && !demo {
                actions.push(("Change period", K::Char('d')))
            }
            if v.id().is_some() && (v.list_only || v.board()) {
                actions.push(("Open details", K::Enter))
            }
            actions.push(("Close view", K::Char('q')));
            let mut options = actions
                .iter()
                .map(|(label, key)| (format!("{label:<26} {key}"), FG))
                .collect::<Vec<_>>();
            options.push((format!("{:<26} Ctrl K", "Back to Sessions"), FG));
            dirty = true;
            let i = match choose(&blank, term, "Actions", &options, 0) {
                Ok(i) => i,
                Err(e) if matches!(e.downcast_ref::<Cancel>(), Some(Cancel::Home)) => actions.len(),
                Err(_) => continue,
            };
            v.search = false;
            event = Event::Key(if let Some((_, key)) = actions.get(i) {
                event::KeyEvent::new(*key, M::NONE)
            } else {
                event::KeyEvent::new(K::Char('k'), M::CONTROL)
            });
        }
        let hovered = v.sessions.hovered();
        if v.sessions.requested(&event) {
            // The question breadcrumb goes back to the filtered Inbox.
            // Ctrl-K always takes the user to New session.
            if q && matches!(event, Event::Mouse(_)) {
                return Ok(Exit::Close);
            }
            if embedded || !client::focus_picker() {
                return Ok(Exit::Sessions);
            }
            dirty = true;
            continue;
        }
        dirty |= hovered != v.sessions.hovered();
        match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if k.modifiers.contains(M::CONTROL) && k.code == K::Char('c') {
                    break;
                }
                if v.search {
                    match k.code {
                        K::Esc => {
                            v.search = false;
                            v.filter.clear()
                        }
                        K::Enter => v.search = false,
                        _ if erase(&mut v.filter, &k) => {}
                        K::Char(c) if !k.modifiers.contains(M::CONTROL) => v.filter.push(c),
                        _ => {}
                    }
                    v.select(0);
                } else {
                    match k.code {
                        K::Char('q') => break,
                        K::Esc => {
                            if v.back() {
                                break;
                            }
                        }
                        K::Char('t') if !q => {
                            if let Some(index) = v.pages.iter().position(|p| p.0 == Section::Tokens)
                            {
                                v.page(index);
                            }
                        }
                        K::Char('m') => v.all_sections(&blank, term)?,
                        K::Tab | K::Right => v.page(v.tab + 1),
                        K::BackTab | K::Left => v.page(v.tab + v.pages.len().max(1) - 1),
                        K::Char('0') if v.pages.len() > 9 => v.page(9),
                        K::Char(n @ '1'..='9') if (n as usize - 49) < v.pages.len() => {
                            v.page(n as usize - 49)
                        }
                        K::Char('d')
                            if !demo && !q && v.section().is_some_and(Section::has_period) =>
                        {
                            window = (window + 1) % DAYS.len();
                            let _ = refresh.send(Request::Refresh(DAYS[window]));
                            v.status = Notice::info("Updating period…");
                        }
                        K::Char('r') => {
                            let _ = refresh.send(Request::Refresh(DAYS[window]));
                            v.status = Notice::info("Refreshing…")
                        }
                        K::Char('/' | 'f') if !v.decision => v.search = true,
                        K::Enter => open = true,
                        K::Up | K::Char('k') => v.select(v.sel.saturating_sub(1)),
                        K::Down | K::Char('j') => v.select(v.sel + 1),
                        K::PageDown if v.board() => v.select(v.sel + v.rows.len().max(1)),
                        K::PageUp if v.board() => {
                            v.select(v.sel.saturating_sub(v.rows.len().max(1)))
                        }
                        K::PageDown => v.scroll = v.scroll.saturating_add(6).min(v.limit),
                        K::PageUp => v.scroll = v.scroll.saturating_sub(6),
                        K::Home => v.select(0),
                        K::End => v.select(usize::MAX),
                        _ => {}
                    }
                }
            }
            Event::Mouse(m) => match m.kind {
                Mouse::Down(MouseButton::Left) => {
                    let pt = Position::new(m.column, m.row);
                    if v.search_box.contains(pt) {
                        v.search = true
                    } else if v.more.contains(pt) {
                        v.all_sections(&blank, term)?
                    } else if let Some(&(_, i)) = v.tabs.iter().find(|(r, _)| r.contains(pt)) {
                        v.search = false;
                        v.page(i)
                    } else if let Some(&(_, i)) = v.cards.iter().find(|(r, _)| r.contains(pt)) {
                        match i {
                            0 => v.drill(Section::Budget, "next"),
                            3 => v.drill(Section::Tokens, "today"),
                            _ => v.drill(Section::Budget, "budget"),
                        }
                    } else if let Some(&(_, i)) = v.rows.iter().find(|(r, _)| r.contains(pt)) {
                        v.select(i);
                        if v.board() {
                            open = true
                        } else if v.list_only {
                            v.detail = true
                        }
                    }
                }
                Mouse::ScrollDown if m.column >= v.split => {
                    v.scroll = v.scroll.saturating_add(3).min(v.limit)
                }
                Mouse::ScrollUp if m.column >= v.split => v.scroll = v.scroll.saturating_sub(3),
                Mouse::ScrollDown => v.select(v.sel + 1),
                Mouse::ScrollUp => v.select(v.sel.saturating_sub(1)),
                _ => continue,
            },
            Event::Paste(s) if v.search => {
                v.filter.push_str(&clean(&s));
                v.select(0)
            }
            Event::Resize(..) => {}
            _ => continue,
        }
        if open {
            if v.board() {
                v.open_row()
            } else if v.list_only {
                v.detail = true
            }
        }
        if v.board() {
            v.return_to = None;
        }
        dirty = true;
    }
    Ok(Exit::Close)
}

#[cfg(test)]
mod glance_tests {
    use super::*;
    #[test]
    fn layouts_fit_terminal_boundaries() {
        let mut picker = Picker::new(fixture(), true, false);
        picker.combined = true;
        let mut activity = hosts::Activity::new(false);
        let (pages, _, overview) = usage::load(true, 0).unwrap();
        let mut view = View {
            pages,
            summary: overview,
            ..Default::default()
        };
        for w in [
            26, 37, 38, 40, 48, 51, 52, 62, 63, 65, 66, 69, 70, 72, 76, 79, 80, 96, 100, 105, 106,
            119, 132, 174,
        ] {
            for h in [9, 12, 14, 18, 24, 34] {
                let mut t = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
                t.draw(|f| activity.draw(f, &picker)).unwrap();
                t.draw(|f| view.draw(f, false, true)).unwrap();
                assert!(view.rows.iter().all(|(r, _)| r.bottom() < h));
                assert!(
                    view.cards
                        .iter()
                        .all(|(r, _)| r.right() <= w && r.bottom() < h)
                );
            }
        }
        view.open_row();
        assert_eq!(view.section(), Some(Section::Limits));
        assert!(view.list()[view.sel].title.contains("Folio"));
    }
    #[test]
    fn sessions_link_works_in_the_top_margin_and_survives_resize() {
        let mut v = View::default();
        let click = |column, row| {
            Event::Mouse(event::MouseEvent {
                kind: Mouse::Down(MouseButton::Left),
                column,
                row,
                modifiers: M::NONE,
            })
        };
        for w in [26, 30, 33, 34, 58, 80, 180] {
            let mut t = Terminal::new(ratatui::backend::TestBackend::new(w, 28)).unwrap();
            let x = Surface::new(Rect::new(0, 0, w, 28), w < 58, false).x;
            for questions in [true, false] {
                t.draw(|f| v.draw(f, questions, true)).unwrap();
                assert!(v.sessions.requested(&click(x + 1, 0)));
                assert!(v.sessions.requested(&click(x + 2, 1)));
                assert!(!v.sessions.requested(&click(x + 2, 2)));
                assert!(!v.sessions.requested(&click(v.menu.x, 1)));
            }
        }
    }
    #[test]
    fn refresh_preserves_drilldown_and_return_target() {
        let (pages, status, summary) = usage::load(true, 0).unwrap();
        assert!(!status.warning);
        let mut v = View {
            pages,
            summary,
            status,
            ..Default::default()
        };
        let id = v.id().unwrap();
        v.open_row();
        assert_eq!(v.section(), Some(Section::Limits));
        let detail = v.id();
        let (mut fresh, _, _) = usage::load(true, 0).unwrap();
        for p in &mut fresh {
            p.1.reverse();
        }
        v.update(fresh);
        assert_eq!(v.id(), detail);
        assert!(!v.back());
        assert_eq!(v.id(), Some(id));
    }
    #[test]
    fn only_valid_open_decisions_have_a_composer() {
        let pages = questions(&[
            json!({"id":"../bad","status":"open"}),
            json!({"id":"unknown","status":"pending"}),
            json!({"id":"ok","status":"open","question":"Ready?"}),
        ]);
        let mut v = View {
            decision: true,
            ..Default::default()
        };
        v.update(pages);
        assert_eq!(v.list().len(), 1);
        assert_eq!(v.id().as_deref(), Some("ok"));
        let mut t = Terminal::new(ratatui::backend::TestBackend::new(180, 28)).unwrap();
        t.draw(|f| v.draw(f, true, false)).unwrap();
        assert!(v.reply.active());
        v.update(questions(&[json!({"id":"ok","status":"answered"})]));
        t.draw(|f| v.draw(f, true, false)).unwrap();
        assert!(!v.reply.active());
    }
    #[test]
    fn compact_tokens_expose_all_period_totals() {
        let (pages, status, summary) = usage::load(true, 0).unwrap();
        let tab = pages.iter().position(|p| p.0 == Section::Tokens).unwrap();
        let mut v = View {
            pages,
            status,
            summary,
            tab,
            appearance: Appearance {
                compact: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for w in [102, 119, 160] {
            let mut t = Terminal::new(ratatui::backend::TestBackend::new(w, 24)).unwrap();
            t.draw(|f| v.draw(f, false, true)).unwrap();
            let text = t
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            for n in ["42,100", "804,000", "860,000", "2,430,000"] {
                assert!(text.contains(n));
            }
        }
    }
    #[test]
    fn forecasts_are_never_used_as_actuals() {
        let (board, _) = overview::build(
            &json!({"totals":{"projection":{"projected_monthly_spend_usd":15},"estimated_api_value_mtd_usd":110}}),
            false,
            false,
        );
        assert_eq!(board.metrics[1].0, "—");
        assert_eq!(board.metrics[2].0, "$15.00");
    }
}
