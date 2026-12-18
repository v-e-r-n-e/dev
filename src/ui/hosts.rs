use super::*;
use std::collections::VecDeque;
#[derive(Clone, Default)]
pub(super) struct Monitor {
    pub lost: bool,
    last: Option<Instant>,
    meter: Meter,
    trail: VecDeque<[Option<u64>; 5]>,
}
fn ratio(m: Option<[u64; 2]>) -> Option<u64> {
    let [used, total] = m?;
    used.saturating_mul(100).checked_div(total)
}
fn pct(n: Option<u64>) -> String {
    n.map_or("   —".into(), |v| format!("{v:>3}%"))
}
fn size(pair: Option<[u64; 2]>) -> String {
    pair.map_or("—".into(), |[used, total]| {
        format!(
            "{:.1} / {:.0} GiB",
            used as f64 / 1024.,
            total as f64 / 1024.
        )
    })
}
fn resources(m: &Meter) -> [Option<u64>; 5] {
    [m.cpu, ratio(m.memory), m.gpu, ratio(m.vram), ratio(m.disk)]
}
fn pressure(n: Option<u64>) -> Color {
    match n {
        Some(95..) => CORAL,
        Some(83..) => GOLD,
        Some(_) => MINT,
        None => FAINT,
    }
}
fn spark(values: impl Iterator<Item = Option<u64>>) -> String {
    let blocks = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    values
        .map(|v| v.map_or('·', |n| blocks[(n.min(100) * 7 / 100) as usize]))
        .collect()
}
impl Monitor {
    pub fn push(&mut self, m: Meter) {
        if m.stamp == 0 || self.meter.stamp == m.stamp {
            return;
        }
        self.lost = false;
        self.last = Some(Instant::now());
        if self.trail.len() >= 48 {
            self.trail.pop_front();
        }
        self.trail.push_back(resources(&m));
        self.meter = m;
    }
    fn disconnected(&self) -> bool {
        self.lost
            || self
                .last
                .is_some_and(|i| i.elapsed() > Duration::from_secs(9))
    }
}
pub(super) fn monitors(demo: bool) -> [Monitor; 2] {
    let mut list = [Monitor::default(), Monitor::default()];
    if demo {
        for i in 1..=24 {
            list[0].push(Meter {
                disk: Some([172032, 524288]),
                vram: Some([14000, 24576]),
                panes: vec![
                    ("%0".into(), 1832, 1940),
                    ("%1".into(), 258, 630),
                    ("%2".into(), 17, 515),
                    ("%3".into(), 3, 67),
                    ("%4".into(), 0, 14),
                ],
                stamp: i,
                cpu: Some(14 + i * 23 % 45),
                memory: Some([31744, 65536]),
                gpu: Some(27 + i * 11 % 18),
                latency: Some(9),
                down: Some(314000),
                up: Some(14000),
            });
        }
    }
    list
}
impl Picker {
    pub(super) fn draw_hosts(&mut self, f: &mut Frame, x: u16, y: u16, w: u16, double: bool) {
        if self.appearance.collapsed {
            paint(f, Rect::new(x, y, w, 1), STATS);
            line(
                f,
                x + 2,
                y,
                w - 4,
                if self.combined {
                    "▸  Hosts   ·   2"
                } else {
                    "▸  Host activity"
                },
                SOFT,
            );
            self.targets.push((Rect::new(x, y, w, 1), Action::Collapse));
            return;
        }
        for index in 0..=u16::from(double) {
            let local = if double { index == 0 } else { native::active() };
            let host = &self.names[local as usize];
            let r = &self.monitors[local as usize];
            let m = &r.meter;
            let n = self.catalog(local).tabs.len();
            let row = y + index;
            let rect = Rect::new(x, row, w, 1);
            self.targets.push((rect, Action::Host(local)));
            let lost = !self.demo && r.disconnected();
            let waiting = r.last.is_none();
            let bg = if self.hovered == Some(Action::Host(local)) {
                ACTIVE
            } else if index == 0 {
                STATS
            } else {
                FIELD
            };
            paint(f, rect, bg);
            let name_w = if w >= 76 { 21 } else { 13 };
            let at = x + name_w + 4;
            line(
                f,
                x + 1,
                row,
                1,
                if lost || waiting { "○" } else { "●" },
                if lost {
                    CORAL
                } else if waiting {
                    DIM
                } else {
                    MINT
                },
            );
            line(f, x + 3, row, name_w, host, FG);
            if lost || waiting {
                line(
                    f,
                    at,
                    row,
                    15,
                    if lost { "Offline" } else { "Connecting…" },
                    if lost { CORAL } else { DIM },
                );
                continue;
            }
            let link = if local {
                "Local".into()
            } else {
                m.latency
                    .map_or("SSH".into(), |ms| format!("{} ms", ms.min(9999)))
            };
            line(f, at, row, 7, &link, SOFT);
            let bars = if w >= 130 {
                6
            } else if (100..111).contains(&w) {
                5
            } else {
                0
            };
            let mut col = at + 8;
            let rates = w >= 111;
            let count_w = if w >= 72 { 12 } else { 5 };
            let end = x + w - count_w - if rates { 26 } else { 0 };
            for (i, (label, value)) in [
                ("CPU", m.cpu),
                ("RAM", ratio(m.memory)),
                ("GPU", m.gpu),
                ("VRAM", ratio(m.vram)),
            ]
            .into_iter()
            .enumerate()
            {
                let len = label.len() as u16;
                if col + len + 5 > end || (i == 3 && value.is_none()) {
                    break;
                }
                line(f, col, row, len, label, DIM);
                right(
                    f,
                    col + len + 5,
                    row,
                    4,
                    &pct(value),
                    match pressure(value) {
                        MINT => FG,
                        c => c,
                    },
                );
                col += len + 6;
                if bars > 0 && i < 2 {
                    gauge(f, col, row, bars, value.map(|n| n as f64), pressure(value));
                    col += bars + 1;
                }
                col += 1;
            }
            if rates && !local {
                line(f, end, row, 12, &format!("↓ {}", rate(m.down)), SOFT);
                line(f, end + 13, row, 12, &format!("↑ {}", rate(m.up)), SOFT);
            }
            let label = if w >= 72 {
                format!("{n} session{}", if n == 1 { "" } else { "s" })
            } else {
                format!("{n}×")
            };
            right(f, x + w - 1, row, count_w - 1, &label, SOFT);
        }
    }
}

#[derive(Default)]
pub(super) struct Activity {
    local: bool,
    scroll: usize,
    max: usize,
    page: usize,
    tabs: Vec<(Rect, bool)>,
    pub sessions: layout::SessionsLink,
}
impl Activity {
    pub fn new(local: bool) -> Self {
        Self {
            local,
            ..Default::default()
        }
    }
    fn switch(&mut self, local: bool) {
        self.local = local;
        self.scroll = 0
    }
    pub fn close_or_handle(&mut self, event: Option<Event>, combined: bool) -> bool {
        match event {
            Some(Event::Key(k)) if k.kind != KeyEventKind::Release => match k.code {
                K::Esc | K::Enter | K::Char('q') => return true,
                K::Char('c') if k.modifiers.contains(M::CONTROL) => return true,
                K::Left | K::Right | K::Tab | K::BackTab if combined => self.switch(!self.local),
                K::Down | K::Char('j') => self.scroll += 1,
                K::Up | K::Char('k') => self.scroll = self.scroll.saturating_sub(1),
                K::PageDown => self.scroll += self.page,
                K::PageUp => self.scroll = self.scroll.saturating_sub(self.page),
                K::Home => self.scroll = 0,
                K::End => self.scroll = self.max,
                _ => {}
            },
            Some(Event::Mouse(m)) => match m.kind {
                Mouse::ScrollDown => self.scroll += 3,
                Mouse::ScrollUp => self.scroll = self.scroll.saturating_sub(3),
                Mouse::Down(MouseButton::Left) => {
                    let pos = Position::new(m.column, m.row);
                    if let Some(&(_, local)) = self.tabs.iter().find(|(r, _)| r.contains(pos)) {
                        self.switch(local)
                    }
                }
                _ => {}
            },
            _ => {}
        }
        self.scroll = self.scroll.min(self.max);
        false
    }
    pub fn draw(&mut self, f: &mut Frame, p: &Picker) {
        let area = f.area();
        paint(f, area, BG);
        self.tabs.clear();
        self.sessions = layout::SessionsLink::default();
        if area.width < 38 || area.height < 14 {
            line(
                f,
                1,
                1,
                area.width,
                "Expand terminal   ·   Esc to return",
                DIM,
            );
            return;
        }
        let frame = Surface::new(area, area.width < 58, false);
        let Surface { x, w, top, bottom } = frame;
        let h = area.height;
        let l = x + 2;
        let end = x + w - 2;
        let r = &p.monitors[self.local as usize];
        let m = &r.meter;
        let wide = w >= 96;
        let tiny = w < 63;
        let lost = !p.demo && r.disconnected();
        let state = if p.demo {
            "Sample data"
        } else if lost {
            "Offline"
        } else if r.last.is_none() {
            "Connecting…"
        } else {
            "● Live"
        };
        let tone = if lost {
            CORAL
        } else if r.last.is_none() {
            DIM
        } else {
            MINT
        };
        self.sessions.draw(f, frame, "Stats");
        right(f, end, top, 13, state, tone);
        let tab_y = top + if h >= 18 { 2 } else { 1 };
        let mut col = x;
        let tab_w = if p.combined { w / 2 } else { w };
        for local in [true, false] {
            if !p.combined && local != self.local {
                continue;
            }
            let host = &p.names[local as usize];
            let width = (Line::from(host.as_str()).width() as u16 + 4).min(tab_w);
            let rect = Rect::new(col, tab_y, width, 1);
            frame.tab(f, rect, host, local == self.local);
            self.tabs.push((rect, local));
            col += width;
        }
        let mut y = tab_y + if h >= 18 { 2 } else { 1 };
        if r.last.is_none() {
            line(
                f,
                l,
                y,
                w - 4,
                if lost {
                    "Host offline. Return to refresh."
                } else {
                    "Waiting for a host reading…"
                },
                DIM,
            );
            return;
        }
        let values = resources(m);
        let bar = if wide {
            16
        } else if tiny {
            0
        } else {
            9
        };
        let tail = if wide {
            24
        } else if tiny {
            0
        } else {
            12
        };
        let cap = if tiny { end } else { end - tail - 4 };
        if h >= 18 {
            line(f, l, y, 10, "Resource", DIM);
            right(f, l + 15, y, 5, "Used", DIM);
            right(f, cap, y, 18, "Used / total", DIM);
            if !tiny {
                right(f, end, y, tail, "Recent", DIM)
            }
            y += 1;
        }
        let mut stripe = false;
        for (i, name) in ["CPU", "Memory", "GPU", "VRAM", "Disk"].iter().enumerate() {
            if i == 3 && m.vram.is_none() {
                continue;
            }
            if stripe && p.appearance.stripes {
                paint(f, Rect::new(x, y, w, 1), FIELD)
            }
            stripe = !stripe;
            let value = values[i];
            let color = if lost { DIM } else { pressure(value) };
            line(f, l, y, 9, name, TEXT);
            right(f, l + 15, y, 5, &pct(value), color);
            if !tiny {
                gauge(f, l + 17, y, bar, value.map(|v| v as f64), color);
                if value.is_some() {
                    let recent = spark(
                        r.trail
                            .iter()
                            .skip(r.trail.len().saturating_sub(tail as usize))
                            .map(|a| a[i]),
                    );
                    right(f, end, y, tail, &recent, if lost { FAINT } else { SOFT });
                }
            }
            if let Some(pair) = [None, m.memory, None, m.vram, m.disk][i] {
                right(
                    f,
                    cap,
                    y,
                    if tiny { w - 20 } else { 21 },
                    &size(Some(pair)),
                    TEXT,
                )
            }
            y += 1;
        }
        if h >= 20 {
            y += 1
        }
        let link = if self.local {
            "Local".into()
        } else {
            let ping = m.latency.map_or("—".into(), |ms| format!("{ms} ms"));
            if w >= 72 {
                format!(
                    "SSH  {ping}     Tailscale    ↓ {}    ↑ {}",
                    rate(m.down),
                    rate(m.up)
                )
            } else {
                format!("SSH  {ping}   ↓ {}  ↑ {}", rate(m.down), rate(m.up))
            }
        };
        line(f, l, y, w - 4, &link, SOFT);
        let mut rows = p
            .catalog(self.local)
            .tabs
            .iter()
            .map(|t| {
                let entry = m.panes.iter().find(|a| a.0 == t.pane);
                (entry.map(|e| e.1), entry.map(|e| e.2), t)
            })
            .collect::<Vec<_>>();
        rows.sort_by_key(|(cpu, rss, _)| std::cmp::Reverse((*cpu, *rss)));
        let count = rows.len();
        if w >= 72 || self.local {
            right(
                f,
                end,
                y,
                14,
                &format!("{count} session{}", if count == 1 { "" } else { "s" }),
                TEXT,
            )
        }
        y += if h >= 20 { 2 } else { 1 };
        let cpu = end - 12;
        let agent = cpu.saturating_sub(25);
        let title_w = if tiny { cpu - 10 - l } else { agent - 2 - l };
        paint(f, Rect::new(x, y, w, 1), STATS);
        line(f, l, y, title_w, "Conversation", SOFT);
        if !tiny {
            line(f, agent, y, 14, "Agent", SOFT)
        }
        right(f, cpu, y, 9, "CPU", SOFT);
        right(f, end, y, 10, "RSS", SOFT);
        y += 1;
        self.page = bottom.saturating_sub(y) as usize;
        self.max = count.saturating_sub(self.page);
        self.scroll = self.scroll.min(self.max);
        if count == 0 {
            line(f, l, y, w - 4, "No active sessions", DIM)
        }
        for (index, (usage, mem, t)) in rows.iter().skip(self.scroll).take(self.page).enumerate() {
            if p.appearance.stripes && (self.scroll + index) % 2 == 1 {
                paint(f, Rect::new(x, y, w, 1), FIELD)
            }
            line(f, l, y, title_w, &t.task, TEXT);
            if !tiny {
                line(f, agent, y, 14, &t.program, DIM)
            }
            let cpu_text = usage.map_or("—".into(), |n| format!("{:.1}%", n as f64 / 10.));
            let ram = mem.map_or("—".into(), |n| {
                if n >= 1024 {
                    format!("{:.1} GiB", n as f64 / 1024.)
                } else {
                    format!("{n} MiB")
                }
            });
            right(
                f,
                cpu,
                y,
                9,
                &cpu_text,
                if usage.is_some_and(|n| n >= 1000) {
                    MINT
                } else {
                    FG
                },
            );
            right(f, end, y, 10, &ram, SOFT);
            y += 1;
        }
        let hint = if lost {
            "Offline  ·  Last known readings"
        } else if w >= 74 {
            "100% CPU = one core    ·    RSS includes child processes"
        } else {
            "100% CPU = one core"
        };
        let range = if count > 0 {
            format!(
                "{}–{} of {count}",
                self.scroll + 1,
                (self.scroll + self.page).min(count)
            )
        } else {
            String::new()
        };
        frame.footer(f, hint, &range, DIM);
    }
}
