//! Full-screen Drawdown overview. Rows target the existing detail pages.
use super::*;
use chrono::{DateTime, Utc};
use usage::{array, money, num, pct};

pub(super) enum Row {
    Limit {
        provider: String,
        target: String,
        name: String,
        left: Option<f64>,
        reset: String,
    },
    Provider {
        accounts: String,
        tokens: String,
        actual: String,
        forecast: String,
    },
}
pub(in crate::ui) struct Overview {
    pub metrics: [(String, String, Color); 4],
    pub stale: bool,
}
fn reset(b: &Value) -> String {
    let Some(t) = b["resets_at"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
    else {
        return "—".into();
    };
    let sec = (t.with_timezone(&Utc) - Utc::now()).num_seconds();
    let min = (sec + 59) / 60;
    if sec <= 0 {
        "Due".into()
    } else if min >= 1440 {
        format!("{}d {}h", min / 1440, min / 60 % 24)
    } else if min >= 60 {
        format!("{}h {}m", min / 60, min % 60)
    } else {
        format!("{min}m")
    }
}
pub(in crate::ui) fn build(r: &Value, stale: bool, demo: bool) -> (Overview, Page) {
    let t = &r["totals"];
    let mut items = vec![];
    let availability = usage::Availability::read(r);
    for a in usage::enabled_accounts(r) {
        let Some(b) = usage::key_limit(a, r) else {
            continue;
        };
        let acct = &a["account"];
        let provider = clean(&text(acct, "provider"));
        let label = clean(&text(acct, "label"));
        let id = text(acct, "id");
        let left = usage::remaining(b);
        let name = usage::limit_name(b);
        // The selection belongs to the account even when its binding changes.
        let mut e = Entry::new(
            &format!("account/{id}"),
            &label,
            &format!("{provider} {name}"),
        );
        let remaining = if demo {
            clean(&text(b, "demo_reset"))
        } else {
            reset(b)
        };
        e.tone = if stale { DIM } else { left.map_or(DIM, pct) };
        e.table = Some(Box::new(Row::Limit {
            provider,
            target: usage::limit_id(&id, b),
            name,
            left,
            reset: remaining,
        }));
        items.push((left.unwrap_or(101.), e));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut entries = items.into_iter().map(|(_, e)| e).collect::<Vec<_>>();
    let suggested = usage::ranked_routes(r)
        .find(|route| route["usable"] == true)
        .map(|a| clean(&text(a, "label")))
        .filter(|label| !label.is_empty());
    for v in array(&t["by_provider"]) {
        let mut e = Entry::new(
            &text(v, "provider"),
            &text(v, "display_name"),
            &text(v, "provider"),
        );
        e.table = Some(Box::new(Row::Provider {
            accounts: num(&v["account_count"]),
            tokens: num(&v["tokens_mtd"]),
            actual: money(&v["actual_spend_mtd_usd"]),
            forecast: money(&v["projected_monthly_spend_usd"]),
        }));
        entries.push(e)
    }
    let ready = (
        availability.label(),
        match suggested {
            Some(label) => format!("Next up   {label}"),
            None if availability.ranked == 0 => "No ranking".into(),
            None => "Ranked accounts".into(),
        },
        if stale || availability.ranked == 0 {
            DIM
        } else if availability.usable == 0 {
            CORAL
        } else {
            MINT
        },
    );
    let metrics = [
        ready,
        (
            money(&t["token_spend"]["actual_spend_mtd_usd"]),
            "Actual spend".into(),
            FG,
        ),
        (
            money(&t["projection"]["projected_monthly_spend_usd"]),
            format!(
                "{} fixed",
                money(&t["projection"]["fixed_monthly_subscriptions_usd"])
            ),
            FG,
        ),
        (
            usage::exact(&t["tokens_today"]),
            format!(
                "{} MTD  ·  {} 7d",
                num(&t["tokens_mtd"]),
                num(&t["tokens_7d"])
            ),
            MINT,
        ),
    ];
    (
        Overview { metrics, stale },
        Page(Section::Overview, entries),
    )
}

impl View {
    pub(super) fn board(&self) -> bool {
        self.section() == Some(Section::Overview) && self.summary.is_some()
    }
    pub(super) fn drill(&mut self, section: Section, id: &str) {
        let Some(tab) = self.pages.iter().position(|p| p.0 == section) else {
            return;
        };
        let pos = self.pages[tab]
            .1
            .iter()
            .position(|e| e.id == id)
            .unwrap_or(0);
        self.return_to = Some((self.id(), std::mem::take(&mut self.filter)));
        self.page(tab);
        self.select(pos);
        self.detail = true;
    }
    pub(super) fn open_row(&mut self) {
        if let Some(e) = self.list().get(self.sel) {
            let (section, target) = match e.table.as_deref() {
                Some(Row::Limit { target, .. }) => (Section::Limits, target.clone()),
                _ => (Section::Budget, e.id.clone()),
            };
            self.drill(section, &target);
        } else {
            self.drill(Section::Budget, "budget")
        }
    }
    pub(super) fn draw_overview(&mut self, f: &mut Frame, frame: Surface, top: u16) {
        let Surface {
            x, w, bottom: foot, ..
        } = frame;
        let h = foot + 1;
        let l = x + 2;
        let end = x + w - 2;
        let summary = self.summary.as_ref().unwrap();
        let narrow = w < 66;
        let tall = h >= 25;
        let small = h < 18;
        let cols = if narrow { 2 } else { 4 };
        let depth = if tall && !narrow { 3 } else { 2 };

        let bottom = top + (4 / cols) * depth;
        let mut clicks = vec![];
        let titles = if w >= 90 {
            [
                "Accounts ready",
                "Spent this month",
                "Budget forecast",
                "Tokens today",
            ]
        } else {
            ["Ready", "Spent MTD", "Forecast", "Today · tokens"]
        };
        for (i, (main, sub, tone)) in summary.metrics.iter().enumerate() {
            let col = i as u16 % cols;
            let left = x + w * col / cols;
            let width = x + w * (col + 1) / cols - left;
            let y = top + i as u16 / cols * depth;
            let rect = Rect::new(left, y, width, depth);
            paint(f, rect, FIELD);
            if col > 0 {
                for n in 0..depth {
                    line(f, left, y + n, 1, "│", RULE)
                }
            }
            line(f, left + 2, y, width - 3, titles[i], DIM);
            line(f, left + 2, y + 1, width - 3, main, *tone);
            if depth == 3 {
                line(f, left + 2, y + 2, width - 3, sub, SOFT)
            }
            clicks.push((rect, i));
        }
        let items = self.list();
        let count = items.len();
        let mut hit = vec![];
        let mut y = bottom + u16::from(!small);
        let room = (h - 1).saturating_sub(y);
        let mut blocks = vec![];
        let mut prev = 0;
        // Reserve the same vertical space for section headings on each refresh.
        for (i, e) in items.iter().enumerate() {
            let kind = match e.table.as_deref() {
                Some(Row::Limit { .. }) => 1,
                Some(Row::Provider { .. }) => 2,
                _ => continue,
            };
            if prev != kind {
                if prev != 0 && !small {
                    blocks.push((0, None))
                }
                blocks.push((kind, None))
            }
            blocks.push((kind, Some(i)));
            prev = kind;
        }
        let focus = blocks
            .iter()
            .position(|&(_, i)| i == Some(self.sel))
            .unwrap_or(0);
        let start = (focus + 1).saturating_sub(room as usize);
        let bar = if w >= 106 {
            16
        } else if w >= 70 {
            9
        } else {
            0
        };
        let pct_end = end - 12 - if bar > 0 { bar + 2 } else { 0 };
        let window = if w >= 100 {
            l + 41
        } else if w >= 66 {
            l + 22
        } else {
            l + width_for_account(w)
        };
        let col_end = if w < 52 { end - 8 } else { pct_end };
        let account_width = if w >= 100 { 23 } else { window - l - 1 };
        let wide = w >= 100;
        let provider_cols = if wide {
            4
        } else if narrow {
            2
        } else {
            3
        };
        let spacing = if wide {
            17
        } else if narrow {
            11
        } else {
            14
        };
        for (kind, idx) in blocks.iter().skip(start).take(room as usize).copied() {
            if kind == 0 {
                y += 1;
                continue;
            }
            if let Some(i) = idx {
                hit.push((Rect::new(x, y, w, 1), i));
                if self.sel == i {
                    paint(f, Rect::new(x, y, w, 1), ACTIVE);
                    line(f, x, y, 1, "▎", MINT);
                } else if self.appearance.stripes && i % 2 == 1 {
                    paint(f, Rect::new(x, y, w, 1), STRIPE)
                }
            } else {
                paint(f, Rect::new(x, y, w, 1), STATS)
            }
            let e = idx.map(|i| items[i]);
            match (kind, e.and_then(|v| v.table.as_deref())) {
                (1, None) => {
                    line(f, l, y, account_width, "Account", SOFT);
                    if wide {
                        line(f, l + 25, y, 14, "Provider", SOFT)
                    }
                    if window + 7 < col_end.saturating_sub(7) {
                        line(f, window, y, 9, "Key limit", SOFT)
                    }
                    if bar > 0 {
                        line(f, col_end - 6, y, 12, "Remaining", SOFT);
                    } else {
                        right(f, col_end, y, 6, "Left", SOFT);
                    }
                    right(
                        f,
                        end,
                        y,
                        if w < 52 { 7 } else { 10 },
                        if w < 52 { "Reset" } else { "Resets in" },
                        SOFT,
                    );
                }
                (
                    _,
                    Some(Row::Limit {
                        provider,
                        name,
                        left,
                        reset,
                        ..
                    }),
                ) => {
                    let e = e.unwrap();
                    line(f, l, y, account_width, &e.title, FG);
                    if wide {
                        line(f, l + 25, y, 14, provider, DIM)
                    }
                    let window_width = col_end.saturating_sub(8 + window);
                    if window_width > 0 {
                        line(f, window, y, window_width, name, SOFT);
                    }
                    right(
                        f,
                        col_end,
                        y,
                        6,
                        &left.map_or("—".into(), |p| format!("{p:.1}%")),
                        if left.is_none() { DIM } else { e.tone },
                    );
                    if bar > 0 {
                        gauge(f, col_end + 2, y, bar, *left, e.tone)
                    }
                    right(
                        f,
                        end,
                        y,
                        if w < 52 { 7 } else { 10 },
                        reset,
                        if reset == "Due" { GOLD } else { SOFT },
                    );
                }
                (2, row) => {
                    let cols = match row {
                        Some(Row::Provider {
                            accounts,
                            tokens,
                            actual,
                            forecast,
                        }) => [
                            accounts.as_str(),
                            tokens.as_str(),
                            actual.as_str(),
                            forecast.as_str(),
                        ],
                        _ => ["Accounts", "Tokens MTD", "Spent MTD", "Forecast"],
                    };
                    line(
                        f,
                        l,
                        y,
                        w - 5 - provider_cols * spacing,
                        e.map_or("Provider", |v| &v.title),
                        if e.is_none() { SOFT } else { FG },
                    );
                    for k in 0..provider_cols {
                        right(
                            f,
                            end - spacing * k,
                            y,
                            spacing - 1,
                            cols[(3 - k) as usize],
                            if e.is_none() { SOFT } else { TEXT },
                        );
                    }
                }
                _ => {}
            }
            y += 1;
        }
        if items.is_empty() {
            line(
                f,
                l,
                bottom + 1,
                w - 4,
                if self.filter.is_empty() {
                    "No usage readings yet"
                } else {
                    "No matches"
                },
                DIM,
            )
        }
        let (hint, tone) = if summary.stale || self.status.warning {
            (self.status.text.as_str(), GOLD)
        } else {
            ("API values are estimates", DIM)
        };
        frame.footer(
            f,
            hint,
            &format!("{} / {count}", (self.sel + 1).min(count)),
            tone,
        );
        self.list_only = false;
        self.rows = hit;
        self.cards = clicks;
        self.split = f.area().width;
        self.scroll = 0;
        self.limit = 0;
    }
}
fn width_for_account(width: u16) -> u16 {
    (width / 3).min(21)
}
