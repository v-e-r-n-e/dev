//! Shared geometry and controls. Rows and hit targets use terminal coordinates.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Layout {
    pub x: u16,
    pub w: u16,
    pub top: u16,
    pub bottom: u16,
}
impl Layout {
    pub fn new(area: Rect, compact: bool, demo_picker: bool) -> Self {
        let w = if compact {
            area.width
        } else {
            area.width
                .saturating_sub(4)
                .min(if demo_picker { 106 } else { 132 })
        };
        let top = u16::from(area.height >= 16);
        Self {
            x: (area.width - w) / 2,
            w,
            top,
            bottom: area.height.saturating_sub(top + 1),
        }
    }
    pub fn brand(self, f: &mut Frame, title: &str, count: usize) {
        let Self { x, w, top, .. } = self;
        line(f, x + 1, top, 1, "◈", MINT);
        line(f, x + 4, top, 4, "dev", FG);
        if !title.is_empty() {
            let offset = if w < 46 { 9 } else { 13 };
            line(f, x + offset - 3, top, 1, "/", FAINT);
            line(f, x + offset, top, w.saturating_sub(offset), title, SOFT);
            if w >= 66 {
                line(f, x + offset + 11, top, 8, &format!("{count:>2}"), DIM);
            }
        }
    }
    pub fn actions(self, f: &mut Frame, mini: bool, highlight: bool) -> Rect {
        let width = if mini { 5 } else { 13 };
        let r = Rect::new(self.x + self.w - width, self.top, width, 1);
        paint(f, r, if highlight { ACTIVE } else { PANEL });
        line(
            f,
            r.x,
            r.y,
            r.width,
            if mini {
                " ••• "
            } else {
                " ••• Actions "
            },
            if highlight { MINT } else { SOFT },
        );
        r
    }
    pub fn search(
        self,
        f: &mut Frame,
        bar: Rect,
        query: &str,
        hint: &str,
        focus: bool,
        counter: &str,
    ) {
        let (x, w, y) = (bar.x, bar.width, bar.y + bar.height / 2);
        paint(f, bar, FIELD);
        if bar.height == 3 {
            f.render_widget(
                Block::bordered()
                    .border_type(ratatui::widgets::BorderType::Rounded)
                    .border_style(Style::new().fg(if focus { MINT } else { RULE })),
                bar,
            );
        }
        let offset = if w >= 54 { 3 } else { 1 };
        line(f, x + offset, y, 1, "›", MINT);
        let label = if focus {
            format!("{query}▏")
        } else if query.is_empty() {
            hint.into()
        } else {
            query.into()
        };
        let reserve = if counter.is_empty() { 0 } else { 11 };
        line(
            f,
            x + offset + 3,
            y,
            w.saturating_sub(offset + 5 + reserve),
            &label,
            if focus || !query.is_empty() { FG } else { DIM },
        );
        if !counter.is_empty() {
            line(f, x + w - 11, y, 10, counter, DIM);
        }
    }
    pub fn tab(self, f: &mut Frame, r: Rect, name: &str, active: bool) {
        if active {
            paint(f, r, ACTIVE)
        }
        line(
            f,
            r.x + 1,
            r.y,
            r.width.saturating_sub(2),
            name,
            if active { MINT } else { SOFT },
        );
    }
    pub fn footer(self, f: &mut Frame, text: &str, note: &str, tone: Color) {
        let Self {
            x, w, bottom: y, ..
        } = self;
        paint(f, Rect::new(x, y, w, 1), STATS);
        let reserved = Line::from(note).width().min((w / 2) as usize) as u16;
        line(f, x + 2, y, w.saturating_sub(6 + reserved), text, tone);
        right(f, x + w - 2, y, reserved, note, SOFT);
    }
}

/// A direct route to the picker, independent of search and detail history.
#[derive(Default)]
pub(super) struct SessionsLink {
    hit: Rect,
    hovered: bool,
}
impl SessionsLink {
    pub fn draw(&mut self, f: &mut Frame, frame: Layout, title: &str) {
        self.draw_link(
            f,
            frame,
            title,
            if frame.w < 30 {
                " ← Home "
            } else {
                " ← Sessions "
            },
        );
    }
    pub fn draw_inbox(&mut self, f: &mut Frame, frame: Layout, title: &str) {
        self.draw_link(f, frame, title, " ← Inbox ");
    }
    fn draw_link(&mut self, f: &mut Frame, frame: Layout, title: &str, label: &str) {
        let Layout { x, w, top, .. } = frame;
        let width = Line::from(label).width() as u16;
        let button = Rect::new(x, top, width, 1);
        // Include the top margin, as with the Actions button in the picker.
        self.hit = Rect::new(x, 0, width, top + 1);
        paint(f, button, if self.hovered { ACTIVE } else { PANEL });
        line(
            f,
            x,
            top,
            width,
            label,
            if self.hovered { FG } else { MINT },
        );
        line(
            f,
            button.right() + 2,
            top,
            w.saturating_sub(width + 2),
            title,
            SOFT,
        );
    }
    pub fn requested(&mut self, event: &Event) -> bool {
        match event {
            Event::Key(k) => {
                k.kind != KeyEventKind::Release
                    && k.modifiers.contains(M::CONTROL)
                    && matches!(k.code, K::Char('k' | 'n'))
            }
            Event::Mouse(m) => {
                self.hovered = self.hit.contains(Position::new(m.column, m.row));
                self.hovered && m.kind == Mouse::Down(MouseButton::Left)
            }
            _ => false,
        }
    }
    pub fn hovered(&self) -> bool {
        self.hovered
    }
}
