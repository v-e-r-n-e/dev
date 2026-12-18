//! Local reporting. Credentials and provider commands stay outside this reader.
use super::*;
#[path = "ledger.rs"]
mod ledger;
use chrono::{DateTime, Local, Utc};
use desk::{Entry, Notice, Page, Section, overview};
use std::io::{BufReader, Seek, SeekFrom};
pub(super) fn path() -> Option<PathBuf> {
    let p = native::root().join("drawdown");
    if p.exists() {
        return fs::read_to_string(p)
            .ok()
            .map(|s| expand(s.trim()))
            .filter(|p| p.is_absolute());
    }
    ["dev", "drawdown", "tally"]
        .iter()
        .map(|name| {
            home()
                .join(".local/share")
                .join(name)
                .join("last_report.json")
        })
        .find(|p| p.is_file())
}
pub(super) fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
pub(super) fn money(x: &Value) -> String {
    x.as_f64().map_or("—".into(), |n| format!("${n:.2}"))
}
pub(super) fn num(x: &Value) -> String {
    x.as_f64().map_or("—".into(), |v| match v as i64 {
        1_000_000_000.. => format!("{:.2}B", v / 1e9),
        1_000_000.. => format!("{:.2}M", v / 1e6),
        10_000.. => format!("{:.1}k", v / 1e3),
        _ if v.fract() != 0. => format!("{v:.2}"),
        _ => format!("{v:.0}"),
    })
}
fn date(s: &str) -> String {
    DateTime::parse_from_rfc3339(s).map_or_else(
        |_| clean(s),
        |d| d.with_timezone(&Local).format("%b %d  %H:%M").to_string(),
    )
}
fn label(v: &Value, k: &str) -> String {
    let x = &v[k];
    if k.ends_with("_usd") {
        money(x)
    } else if k.ends_with("_pct") {
        x.as_f64().map_or("—".into(), |n| format!("{n:.1}%"))
    } else if let Some(s) = x.as_str() {
        date(s)
    } else if x.is_number() {
        num(x)
    } else if let Some(b) = x.as_bool() {
        if b { "Yes" } else { "No" }.into()
    } else {
        "—".into()
    }
}
fn field_title(k: &str) -> String {
    let human = match k {
        "total_monthly_cost_usd" => "Monthly cost",
        "total_annualized_cost_usd" => "Annualized cost",
        "total_usd_credits_remaining" => "USD credits left",
        "total_non_usd_credits_remaining" => "Other credits left",
        "fixed_monthly_subscriptions_usd" => "Fixed subscriptions",
        "projected_monthly_spend_usd" => "Monthly forecast",
        "projected_annual_spend_usd" => "Annual forecast",
        "projected_variable_overage_usd" => "Overage forecast",
        "estimated_api_value_today_usd" => "API estimate today",
        "estimated_api_value_7d_usd" => "API estimate · 7d",
        "estimated_api_value_30d_usd" => "API estimate · 30d",
        "estimated_api_value_mtd_usd" => "API estimate MTD",
        "actual_spend_mtd_usd" => "Spent this month",
        "actual_spend_30d_usd" => "Spent · 30d",
        "api_rate_usd" => "API estimate",
        "resets_at" => "Next reset",
        "quota_updated_at" => "Quota updated",
        _ => {
            let mut title = k
                .trim_end_matches("_usd")
                .trim_end_matches("_pct")
                .replace('_', " ")
                .replace("api ", "API ")
                .replace("mtd", "MTD");
            if let Some(c) = title.get_mut(..1) {
                c.make_ascii_uppercase()
            }
            return title;
        }
    };
    human.to_string()
}
fn fields(e: &mut Entry, v: &Value, keys: &str) {
    for k in keys.split_whitespace() {
        if v[k].is_null() || v[k] == "" || v[k].is_object() || v[k].is_array() {
            continue;
        }
        let name = field_title(k);
        let value = label(v, k);
        if name.len() + value.len() <= 36 && !value.is_empty() {
            e.body.push(Line::from(vec![
                Span::styled(format!("{name:<23}"), DIM),
                Span::styled(format!("{value:>13}"), FG),
            ]));
        } else {
            e.row(&name, DIM);
            e.row(&value, TEXT)
        }
    }
}
fn heading(e: &mut Entry, name: &str) {
    e.row("", DIM);
    e.row(name, MINT)
}
fn bar(p: f64) -> String {
    let n = (p.clamp(0., 100.) * 0.24).round() as usize;
    format!("{}{}  {p:.1}%", "━".repeat(n), "┄".repeat(24 - n))
}
pub(super) fn pct(p: f64) -> Color {
    if p <= 10. {
        CORAL
    } else if p <= 25. {
        GOLD
    } else {
        MINT
    }
}
fn spark(xs: &[f64]) -> String {
    let max = xs.iter().copied().fold(1., f64::max);
    xs.iter()
        .map(|x| ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][(x * 7. / max).clamp(0., 7.) as usize])
        .collect()
}
pub(super) fn remaining(bucket: &Value) -> Option<f64> {
    bucket["remaining_percent"]
        .as_f64()
        .filter(|v| (0.0..=100.0).contains(v))
}
// Routing is authoritative for availability. A model-specific zero does not
// tell us whether the account can still run other models.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Availability {
    pub usable: usize,
    pub ranked: usize,
}
impl Availability {
    pub fn read(report: &Value) -> Self {
        let mut counts = Self::default();
        for route in ranked_routes(report) {
            if let Some(usable) = route["usable"].as_bool() {
                counts.ranked += 1;
                counts.usable += usize::from(usable);
            }
        }
        counts
    }
    pub fn label(&self) -> String {
        if self.ranked == 0 {
            "—".into()
        } else {
            format!("{}/{}", self.usable, self.ranked)
        }
    }
}

pub(super) fn enabled_accounts(report: &Value) -> impl Iterator<Item = &Value> {
    array(&report["accounts"])
        .iter()
        .filter(|a| a["account"]["enabled"] != false)
}
// Count each enabled account only once, preserving the collector's preference order.
pub(super) fn ranked_routes(report: &Value) -> impl Iterator<Item = &Value> {
    let mut ids = enabled_accounts(report)
        .filter_map(|a| a["account"]["id"].as_str())
        .filter(|id| !id.is_empty())
        .collect::<std::collections::HashSet<_>>();
    array(&report["routing"]["ranked"])
        .iter()
        .filter(move |r| r["account_id"].as_str().is_some_and(|id| ids.remove(id)))
}
pub(super) fn key_limit<'a>(account: &'a Value, report: &Value) -> Option<&'a Value> {
    let route = account["account"]["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .and_then(|id| {
            array(&report["routing"]["ranked"])
                .iter()
                .find(|r| r["account_id"] == id)
        });
    let buckets = array(&account["buckets"]);
    let binding = route
        .and_then(|r| r["binding"]["bucket_id"].as_str())
        .filter(|id| !id.is_empty());
    binding
        .and_then(|id| buckets.iter().find(|b| b["id"] == id))
        .or_else(|| {
            buckets.iter().min_by(|a, b| {
                remaining(a)
                    .unwrap_or(101.)
                    .total_cmp(&remaining(b).unwrap_or(101.))
            })
        })
}

pub(super) fn limit_id(account: &str, b: &Value) -> String {
    match b["id"].as_str().filter(|s| !s.is_empty()) {
        Some(id) => format!("{account}/{id}"),
        None => format!("{account}/{}/{}", text(b, "window"), text(b, "name")),
    }
}
pub(super) fn limit_name(b: &Value) -> String {
    let window = clean(&text(b, "window"));
    let kind = match b["id"].as_str() {
        Some("gemini-weekly" | "gemini-5h") => "Gemini",
        Some("3p-weekly" | "3p-5h") => "Third-party",
        Some("claude-7d") => "General",
        Some("claude-7d-fable") => "Fable",
        Some("codex-primary") => "Primary",
        _ => b["name"].as_str().unwrap_or_default(),
    };
    if kind.is_empty() {
        return window;
    }
    if window.is_empty() || kind.to_lowercase().contains(&window.to_lowercase()) {
        return clean(kind);
    }
    format!("{} · {window}", clean(kind))
}
pub(super) struct Report {
    pub data: Value,
    pub stale: bool,
    path: Option<PathBuf>,
    generated: Option<DateTime<Utc>>,
}
impl Report {
    fn read(path: PathBuf) -> Result<Self> {
        ensure!(path.is_file(), "Expected a report file");
        let file = fs::File::open(&path)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 32 * 1024 * 1024,
            "Invalid or oversized report"
        );
        let data: Value = serde_json::from_reader(BufReader::new(file))?;
        ensure!(data.is_object(), "Expected a report object");
        let now = Utc::now();
        let expired = |stamp: DateTime<Utc>| (now - stamp).abs() > chrono::Duration::minutes(5);
        let stamp = &data["generated_at"];
        let generated = stamp.as_str().and_then(|s| s.parse::<DateTime<Utc>>().ok());
        let stale = expired(meta.modified()?.into()) || generated.map_or(!stamp.is_null(), expired);
        Ok(Self {
            data,
            stale,
            path: Some(path),
            generated,
        })
    }
}
pub(super) fn report(demo: bool) -> Result<Option<Report>> {
    if demo {
        let data = json!({
          "accounts":[
           {"account":{"id":"studio","label":"Studio","provider":"Sample","plan":"Pro"},"usage":{"today":{"total_tokens":25000,"input_tokens":21500,"output_tokens":3500,"reasoning_tokens":1100,"cache_read_tokens":6100,"cache_write_tokens":150,"turns":4}},"buckets":[{"name":"Session","window":"5h","remaining_percent":62.5,"demo_reset":"48m"},{"name":"All models","window":"Weekly","remaining_percent":84.2,"demo_reset":"4d 12h"}]},
           {"account":{"id":"folio","label":"Folio","provider":"Canvas","plan":"Plus"},"usage":{"today":{"total_tokens":17100,"input_tokens":13600,"output_tokens":3500,"reasoning_tokens":1100,"cache_read_tokens":6100,"cache_write_tokens":150,"turns":4}},"buckets":[{"name":"Session","window":"5h","remaining_percent":12.3,"demo_reset":"2h 10m"},{"name":"All models","window":"Weekly","remaining_percent":51.8,"demo_reset":"3d 4h"}]}
          ],
          "totals":{"tokens_today":42100,"tokens_7d":804000,"tokens_mtd":860000,"tokens_30d":2430000,"total_monthly_cost_usd":20,"token_spend":{"actual_spend_mtd_usd":14.10},"projection":{"fixed_monthly_subscriptions_usd":20,"projected_monthly_spend_usd":24.2},
            "by_provider":[{"provider":"sample","display_name":"Sample","account_count":1,"tokens_today":25000,"tokens_7d":410000,"tokens_mtd":440000,"tokens_30d":1270000,"actual_spend_mtd_usd":8.1,"projected_monthly_spend_usd":14.2},{"provider":"canvas","display_name":"Canvas","account_count":1,"tokens_today":17100,"tokens_7d":394000,"tokens_mtd":420000,"tokens_30d":1160000,"actual_spend_mtd_usd":6,"projected_monthly_spend_usd":10}]},
          "routing":{"reason":"More weekly capacity available","ranked":[{"account_id":"studio","label":"Studio","provider":"Sample","usable":true},{"account_id":"folio","label":"Folio","provider":"Canvas","usable":true}]},
          "projects":[{"name":"Orbit","total_tokens":42100,"api_rate_usd":3.74,"turns":8}]
        });
        return Ok(Some(Report {
            data,
            stale: false,
            path: None,
            generated: None,
        }));
    }
    path().map(Report::read).transpose()
}
fn history(path: &Path) -> Option<Entry> {
    let mut f = fs::File::open(path.with_file_name("history.jsonl")).ok()?;
    let start = f.metadata().ok()?.len().saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(start)).ok()?;
    let readings = BufReader::new(f)
        .lines()
        .skip(usize::from(start > 0))
        .map_while(Result::ok)
        .filter_map(|s| serde_json::from_str::<Value>(&s).ok())
        .collect::<Vec<_>>();
    let rows = &readings[readings.len().saturating_sub(48)..];
    let mut e = Entry::new(
        "history",
        "Recent readings",
        &format!(
            "{}  →  {}",
            date(&text(rows.first()?, "ts")),
            date(&text(rows.last()?, "ts"))
        ),
    );
    for k in [
        "tokens_today",
        "projected_monthly_spend_usd",
        "estimated_api_value_30d_usd",
    ] {
        let vals = rows
            .iter()
            .filter_map(|v| v[k].as_f64())
            .collect::<Vec<_>>();
        heading(&mut e, &k.replace('_', " "));
        e.row(&spark(&vals), MINT);
    }
    if let Some(b) = rows.last()?["bucket_remaining"].as_object() {
        for k in b.keys() {
            let vals = rows
                .iter()
                .filter_map(|v| v["bucket_remaining"][k].as_f64())
                .collect::<Vec<_>>();
            if let Some(last) = vals.last() {
                heading(&mut e, &format!("{k}   {last:.0}%"));
                e.row(&spark(&vals), pct(*last))
            }
        }
    }
    Some(e)
}
const SPEND: &str = "actual_spend_mtd_usd actual_spend_30d_usd api_rate_today_usd api_rate_7d_usd api_rate_mtd_usd api_rate_30d_usd savings_30d_usd effective_discount_pct actual_per_mtok_30d_usd api_per_mtok_30d_usd";
fn budget_page(r: &Value) -> Page {
    let t = &r["totals"];
    let p = &t["projection"];
    let mut budget = Entry::new(
        "budget",
        "Budget",
        &format!(
            "{} projected this month",
            money(&p["projected_monthly_spend_usd"])
        ),
    );
    fields(
        &mut budget,
        t,
        "total_monthly_cost_usd total_annualized_cost_usd total_usd_credits_remaining total_non_usd_credits_remaining active_accounts live_accounts",
    );
    heading(&mut budget, "Forecast");
    fields(
        &mut budget,
        p,
        "fixed_monthly_subscriptions_usd projected_variable_overage_usd usage_charges_mtd_usd usage_charges_projected_usd projected_monthly_spend_usd projected_annual_spend_usd daily_api_equiv_pace_usd projected_30d_api_equiv_usd projected_roi_multiplier",
    );
    for v in array(&p["upcoming_renewals"]) {
        heading(&mut budget, &text(v, "label"));
        fields(&mut budget, v, "provider renewal_day days_until amount_usd")
    }
    for (key, name) in [
        ("spend_by_card", "Cards"),
        ("spend_by_provider", "Providers"),
    ] {
        if let Some(list) = t[key].as_object() {
            heading(&mut budget, name);
            for (label, v) in list {
                budget.row(&format!("{label:<24}  {}", money(v)), SOFT)
            }
        }
    }
    let mut usage = Entry::new(
        "tokens",
        "Usage",
        &format!("{} tokens today", num(&t["tokens_today"])),
    );
    fields(
        &mut usage,
        t,
        "tokens_today tokens_7d tokens_mtd tokens_30d estimated_api_value_today_usd estimated_api_value_7d_usd estimated_api_value_mtd_usd estimated_api_value_30d_usd value_multiplier_30d",
    );
    heading(&mut usage, "Plan spend and API estimates");
    fields(&mut usage, &t["token_spend"], SPEND);
    let mut items = vec![budget, usage];
    let routing = &r["routing"];
    let mut next = Entry::new("next", "Which account next?", &text(routing, "reason"));
    next.row(&text(routing, "reason"), TEXT);
    for a in array(&routing["ranked"]) {
        heading(&mut next, &text(a, "label"));
        fields(&mut next, a, "provider usable score binding command")
    }
    items.push(next);
    let mut waste = Entry::new(
        "waste",
        "Unused capacity",
        &format!("{} days", num(&r["waste"]["days"])),
    );
    fields(
        &mut waste,
        &r["waste"]["overall"],
        "weekly_windows avg_unused_weekly_pct hours_at_zero model_hours_at_zero hours_at_zero_at_least est_unused_usd",
    );
    for b in array(&r["waste"]["limits"]) {
        heading(&mut waste, &text(b, "name"));
        fields(
            &mut waste,
            b,
            "account_id window windows at_zero_before_readings",
        )
    }
    items.push(waste);
    for v in array(&t["by_provider"]) {
        let mut e = Entry::new(
            &text(v, "provider"),
            &text(v, "display_name"),
            &format!("{} tokens this month", num(&v["tokens_mtd"])),
        );
        fields(
            &mut e,
            v,
            "account_count live_count monthly_cost_usd projected_monthly_spend_usd usd_credits_remaining non_usd_credits_remaining avg_5h_remaining_pct avg_weekly_remaining_pct best_headroom_label best_headroom_remaining_pct tokens_today tokens_7d tokens_mtd tokens_30d api_equiv_mtd_usd api_equiv_30d_usd",
        );
        fields(&mut e, v, SPEND);
        items.push(e)
    }
    Page(Section::Budget, items)
}

// Keep reported totals authoritative. Cache and reasoning counts can overlap
// input/output, and providers differ in how they include those categories.
pub(super) fn exact(v: &Value) -> String {
    let Some(n) = v.as_u64() else {
        return "—".into();
    };
    let mut s = n.to_string();
    let mut i = s.len();
    while i > 3 {
        i -= 3;
        s.insert(i, ',');
    }
    s
}
fn tokens_page(r: &Value) -> Page {
    let totals = &r["totals"];
    let mut items = vec![];
    for (id, key, period) in [
        ("today", "tokens_today", "Today"),
        ("last_7d", "tokens_7d", "Last 7 days"),
        ("month_to_date", "tokens_mtd", "Month to date"),
        ("last_30d", "tokens_30d", "Last 30 days"),
    ] {
        let total = &totals[key];
        let mut entry = Entry::new(id, period, &format!("{} tokens", exact(total)));
        let mut parts = array(&totals["by_provider"]).iter().collect::<Vec<_>>();
        parts.sort_by_key(|a| std::cmp::Reverse(a[key].as_u64()));
        if !parts.is_empty() {
            heading(&mut entry, "By provider");
            for part in parts {
                let name = part["display_name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .or_else(|| part["provider"].as_str())
                    .unwrap_or("Unknown");
                entry.row(&format!("{name:<21} {:>16}", exact(&part[key])), FG);
            }
        }
        let mut accounts = array(&r["accounts"])
            .iter()
            .filter(|a| a["usage"][id]["total_tokens"].is_u64())
            .collect::<Vec<_>>();
        accounts.sort_by_key(|a| std::cmp::Reverse(a["usage"][id]["total_tokens"].as_u64()));
        if !accounts.is_empty() {
            let sum = |field: &str| {
                accounts
                    .iter()
                    .try_fold(0u64, |n, a| n.checked_add(a["usage"][id][field].as_u64()?))
            };
            if total.is_u64() && sum("total_tokens") == total.as_u64() {
                heading(&mut entry, "Reported counts");
                for (field, label) in [
                    ("input_tokens", "Input"),
                    ("output_tokens", "Output"),
                    ("cache_read_tokens", "Cache read"),
                    ("cache_write_tokens", "Cache write"),
                    ("reasoning_tokens", "Reasoning"),
                    ("turns", "Turns"),
                ] {
                    let count = sum(field);
                    entry.row(&format!("{label:<21} {:>16}", exact(&json!(count))), TEXT);
                }
                entry.row("Cache and reasoning can overlap other counts.", DIM);
            }
            heading(&mut entry, "By account");
            for a in accounts {
                let name = clean(&text(&a["account"], "label"));
                entry.row(
                    &format!("{name:<21} {:>16}", exact(&a["usage"][id]["total_tokens"])),
                    FG,
                );
            }
        }
        if entry.body.is_empty() && !total.is_u64() {
            entry.row("No token readings for this period", DIM);
        }
        items.push(entry);
    }
    Page(Section::Tokens, items)
}
fn pages(r: &Value) -> Vec<Page> {
    let mut accounts = vec![];
    let mut limits = vec![];
    for a in array(&r["accounts"]) {
        let c = &a["account"];
        let id = text(c, "id");
        let title = text(c, "label");
        let provider = text(c, "provider");
        let mut e = Entry::new(&id, &title, &format!("{provider}  ·  {}", text(c, "plan")));
        fields(
            &mut e,
            c,
            "id provider plan enabled billing_cycle monthly_cost_usd",
        );
        fields(
            &mut e,
            a,
            "auth_status effective_monthly_cost_usd quota_updated_at collected_at",
        );
        for b in array(&a["buckets"]) {
            let name = limit_name(b);
            let left = remaining(b);
            let display = left.map_or("—".into(), |v| format!("{v:.0}%"));
            heading(&mut e, &name);
            let mut limit = Entry::new(
                &limit_id(&id, b),
                &format!("{display:>4}  {name}  ·  {title}"),
                &format!("{provider}  ·  {}", text(b, "name")),
            );
            if let Some(v) = left {
                let tone = pct(v);
                e.row(&bar(v), tone);
                limit.tone = tone;
                limit.row(&bar(v), tone)
            }
            fields(&mut e, b, "resets_at");
            fields(&mut limit, b, "resets_at description source");
            fields(&mut limit, a, "quota_updated_at");
            if let Ok(reset) = DateTime::parse_from_rfc3339(&text(b, "resets_at")) {
                let mins = (reset.with_timezone(&Utc) - Utc::now()).num_minutes();
                if mins > 0 {
                    limit.row(&format!("Reset in {}h {}m", mins / 60, mins % 60), MINT);
                    if let Some(v) = left {
                        limit.row(
                            &format!("Even pace   {:.2}% per hour", v * 60. / mins as f64),
                            SOFT,
                        )
                    }
                } else {
                    limit.row("Reset passed  ·  awaiting fresh data", GOLD)
                }
            }
            if c["enabled"] != false {
                limits.push((left.unwrap_or(101.), limit))
            }
        }
        for credit in array(&a["credits"]) {
            heading(&mut e, &text(credit, "label"));
            fields(&mut e, credit, "remaining unit unlimited source")
        }
        heading(&mut e, "Spend");
        fields(&mut e, &a["token_spend"], SPEND);
        let u = &a["usage"];
        for (k, name) in [
            ("today", "Today"),
            ("last_7d", "7 days"),
            ("month_to_date", "This month"),
            ("last_30d", "30 days"),
        ] {
            heading(&mut e, name);
            fields(
                &mut e,
                &u[k],
                "total_tokens input_tokens output_tokens cache_read_tokens cache_write_tokens reasoning_tokens turns estimated_api_value_usd",
            )
        }
        for (k, name) in [("by_model_30d", "Models"), ("by_day_30d", "Daily usage")] {
            if let Some(map) = u[k].as_object() {
                heading(&mut e, name);
                if k == "by_day_30d" {
                    e.row(
                        &spark(
                            &map.values()
                                .filter_map(|v| v["total_tokens"].as_f64())
                                .collect::<Vec<_>>(),
                        ),
                        MINT,
                    )
                }
                for (k, v) in map {
                    e.row(
                        &format!(
                            "{k:<22}  {:>8}  {:>10}",
                            num(&v["total_tokens"]),
                            money(&v["estimated_api_value_usd"])
                        ),
                        TEXT,
                    )
                }
            }
        }
        accounts.push(e)
    }
    limits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut result = vec![
        Page(
            Section::Limits,
            limits.into_iter().map(|(_, e)| e).collect(),
        ),
        Page(Section::Accounts, accounts),
    ];
    for (name, values, title_key, details) in [
        (
            Section::Projects,
            &r["projects"],
            "name",
            "path last_active total_tokens turns input_tokens output_tokens cache_read_tokens cache_write_tokens share_pct api_rate_usd",
        ),
        (
            Section::Sessions,
            &r["sessions"],
            "project",
            "account_label provider model project_path first_at last_at turns total_tokens api_rate_usd id",
        ),
        (
            Section::History,
            &r["ledger"]["by_month"],
            "month",
            "total_tokens turns api_rate_usd",
        ),
        (
            Section::Records,
            &r["records"]["entries"],
            "title",
            "value unit start end turns today best_30d",
        ),
        (
            Section::Alerts,
            &r["alerts"],
            "title",
            "kind at account_id bucket_id body remaining_pct resets_at shown",
        ),
        (
            Section::Sources,
            &r["sources"],
            "name",
            "path files files_read turns_added",
        ),
    ] {
        let mut items = vec![];
        for v in array(values) {
            let title = text(v, title_key);
            let note = match name {
                Section::Records => format!("{} {}", label(v, "value"), text(v, "unit")),
                Section::Alerts => format!("{}   {}", date(&text(v, "at")), text(v, "account_id")),
                Section::Sources => format!("{} files", num(&v["files_read"])),
                Section::Sessions => format!(
                    "{}   {}   {}",
                    text(v, "provider"),
                    money(&v["api_rate_usd"]),
                    date(&text(v, "last_at"))
                ),
                _ => format!(
                    "{} tokens   ·   {} API",
                    num(&v["total_tokens"]),
                    money(&v["api_rate_usd"])
                ),
            };
            let mut e = Entry::new(
                &format!(
                    "{title}/{}{}{}",
                    text(v, "id"),
                    text(v, "at"),
                    text(v, "path")
                ),
                &title,
                &note,
            );
            fields(&mut e, v, details);
            for k in ["by_provider", "by_account"] {
                if !array(&v[k]).is_empty() {
                    heading(&mut e, &k.replace('_', " "));
                    for part in array(&v[k]) {
                        let title = ["label", "provider", "id"]
                            .iter()
                            .find_map(|k| part[k].as_str())
                            .unwrap_or("Other");
                        e.row(
                            &format!(
                                "{title:<18}  {:>8} tokens  {:>10} API",
                                num(&part["total_tokens"]),
                                money(&part["api_rate_usd"])
                            ),
                            TEXT,
                        )
                    }
                }
            }
            items.push(e)
        }
        result.push(Page(name, items))
    }
    result.push(budget_page(r));
    result.push(tokens_page(r));
    result
}
pub fn load(demo: bool, days: u32) -> Result<(Vec<Page>, Notice, Option<overview::Overview>)> {
    let Some(report) = report(demo)? else {
        let mut e = Entry::new("setup", "Connect a usage report", "Client only");
        e.row(
            "Put the absolute path to last_report.json in ~/.config/dev/drawdown, then refresh.",
            TEXT,
        );
        return Ok((
            vec![Page(Section::Setup, vec![e])],
            Notice::warn("No report"),
            None,
        ));
    };
    let mut pages = pages(&report.data);
    if let Some(h) = report.path.as_deref().and_then(history) {
        entries(&mut pages, Section::History).insert(0, h);
    }
    let mut warning = !demo && (report.stale || report.generated.is_none());
    let mut status = match report.generated {
        _ if demo => "Sample data".into(),
        Some(stamp) => format!(
            "{}   {}",
            if report.stale { "Stale" } else { "Updated" },
            stamp.with_timezone(&Local).format("%b %d  %H:%M")
        ),
        None if report.stale => "Stale · no valid timestamp".into(),
        None => "No timestamp".into(),
    };
    if !demo && days > 0 {
        match ledger::drill(days) {
            Ok((projects, sessions)) => {
                *entries(&mut pages, Section::Projects) = projects;
                *entries(&mut pages, Section::Sessions) = sessions;
                status = format!("Projects & sessions · {days}d    {status}");
            }
            Err(_) => {
                warning = true;
                status = format!("Ledger unavailable · showing report   {status}");
            }
        }
    }
    let (summary, front) = overview::build(&report.data, report.stale, demo);
    pages.insert(0, front);
    Ok((
        pages,
        Notice {
            text: status,
            warning,
        },
        Some(summary),
    ))
}

fn entries(pages: &mut [Page], section: Section) -> &mut Vec<Entry> {
    &mut pages
        .iter_mut()
        .find(|p| p.0 == section)
        .expect("Drawdown section")
        .1
}

#[derive(Debug, PartialEq, Eq)]
enum Output {
    Json,
    Line,
    Page(Section, Option<u32>),
    Entry(&'static str),
}
fn parse(args: &[String]) -> Result<Option<Output>> {
    let mut words = args
        .iter()
        .map(String::as_str)
        .filter(|&s| s != "--demo")
        .collect::<Vec<_>>();
    ensure!(args.len() - words.len() <= 1, "Use --demo once");
    let days = match words.as_slice() {
        ["projects" | "sessions", "--days", n] => {
            let days = n.parse()?;
            ensure!((1..=3650).contains(&days), "Choose 1 to 3650 days");
            words.truncate(1);
            Some(days)
        }
        _ => None,
    };
    Ok(Some(match words.as_slice() {
        [] => return Ok(None),
        ["--json"] => Output::Json,
        ["line"] => Output::Line,
        ["next"] => Output::Entry("next"),
        ["waste"] => Output::Entry("waste"),
        ["status"] => Output::Page(Section::Budget, None),
        ["limits"] => Output::Page(Section::Limits, None),
        ["accounts"] => Output::Page(Section::Accounts, None),
        ["projects"] => Output::Page(Section::Projects, days),
        ["sessions"] => Output::Page(Section::Sessions, days),
        ["records"] => Output::Page(Section::Records, None),
        ["history"] => Output::Page(Section::History, None),
        ["alerts"] => Output::Page(Section::Alerts, None),
        ["sources"] => Output::Page(Section::Sources, None),
        _ => bail!(
            "Use dev drawdown [--demo] [--json | line | status | limits | accounts | next | waste | projects | sessions | records | history | alerts | sources] [--days N]"
        ),
    }))
}
pub fn command(args: &[String], demo: bool) -> Result<bool> {
    let Some(output) = parse(args)? else {
        return Ok(false);
    };
    let report = report(demo)?.context("No report configured")?;
    let items = match output {
        Output::Json => {
            println!("{}", report.data);
            return Ok(true);
        }
        Output::Line => {
            let mut reading = tools::Reading::default();
            reading.load(&report);
            println!("{}", reading.label());
            return Ok(true);
        }
        Output::Entry(id) => budget_page(&report.data)
            .1
            .into_iter()
            .filter(|e| e.id == id)
            .collect(),
        Output::Page(section, Some(days)) if !demo => {
            let (projects, sessions) = ledger::drill(days)?;
            if section == Section::Projects {
                projects
            } else {
                sessions
            }
        }
        Output::Page(section, _) => std::mem::take(entries(&mut pages(&report.data), section)),
    };
    for e in items {
        println!("{}  {}", e.title, e.note);
        for line in e.body {
            println!("{line}")
        }
    }
    Ok(true)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_counts_do_not_sum_overlapping_or_incomplete_fields() {
        let Page(_, items) = tokens_page(
            &json!({"totals":{"tokens_today":10001,"tokens_7d":0},"accounts":[{"usage":{"today":{"total_tokens":10001,"input_tokens":9000,"output_tokens":1001,"reasoning_tokens":300}}}]}),
        );
        assert_eq!(items[0].note, "10,001 tokens");
        assert_eq!(items[1].note, "0 tokens");
        assert_eq!(items[2].note, "— tokens");
        let rows = items[0]
            .body
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        assert!(
            rows.iter()
                .any(|r| r.starts_with("Input") && r.ends_with("9,000"))
        );
        assert!(
            rows.iter()
                .any(|r| r.starts_with("Cache read") && r.ends_with('—'))
        );
    }
    #[test]
    fn demo_is_independent() {
        let (pages, _, _) = load(true, 0).unwrap();
        assert_eq!(
            pages.iter().map(|p| p.0).collect::<Vec<_>>(),
            [
                Section::Overview,
                Section::Limits,
                Section::Accounts,
                Section::Projects,
                Section::Sessions,
                Section::History,
                Section::Records,
                Section::Alerts,
                Section::Sources,
                Section::Budget,
                Section::Tokens
            ]
        );
        assert!(pages[1].1[0].title.contains("12%"));
        assert_eq!(pages[3].1[0].title, "Orbit");
    }
    #[test]
    fn one_overview_row_keeps_distinct_model_limits_and_follows_the_binding() {
        let mut report = json!({
            "accounts":[{"account":{"id":"one","label":"Test"},"buckets":[
                {"id":"gemini-weekly","name":"Weekly","window":"weekly","remaining_percent":0},
                {"id":"3p-weekly","name":"Weekly","window":"weekly","remaining_percent":85}
            ]}],
            "routing":{"ranked":[{"account_id":"one","usable":true,"binding":{"bucket_id":"3p-weekly"}}]}
        });
        let (overview, rows) = overview::build(&report, false, false);
        assert_eq!(overview.metrics[0].0, "1/1");
        assert_eq!(rows.1.len(), 1);
        assert!(rows.1[0].note.contains("Third-party"));
        let mut sections = pages(&report);
        let limits = entries(&mut sections, Section::Limits);
        assert_eq!(limits.len(), 2);
        assert!(limits[0].title.contains("Gemini"));
        assert!(limits[1].title.contains("Third-party"));
        report["routing"] = Value::Null;
        let (unranked, fallback) = overview::build(&report, false, false);
        assert_eq!(unranked.metrics[0].0, "—");
        assert_eq!(rows.1[0].id, fallback.1[0].id);
        assert!(fallback.1[0].note.contains("Gemini"));
    }
    #[test]
    fn rejects_bad_arguments_before_loading_a_report() {
        let args = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        for s in [
            "--json --dmeo",
            "--demo --demo",
            "line --days 1",
            "projects --days",
            "sessions --days 0",
            "status extra",
        ] {
            assert!(parse(&args(s)).is_err(), "{s}");
        }
        assert_eq!(parse(&args("--json --demo")).unwrap(), Some(Output::Json));
        assert_eq!(
            parse(&args("projects --days 7")).unwrap(),
            Some(Output::Page(Section::Projects, Some(7)))
        );
    }
    #[test]
    fn stale_report_detected_by_file_or_generation_time() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("report.json");
        for value in [
            json!({"generated_at":"2000-01-01T00:00:00Z"}),
            json!({"generated_at":"invalid"}),
        ] {
            fs::write(&p, value.to_string()).unwrap();
            assert!(Report::read(p.clone()).unwrap().stale);
        }
        fs::write(&p, "{}").unwrap();
        assert!(!Report::read(p.clone()).unwrap().stale);
        fs::File::open(&p)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(360))
            .unwrap();
        assert!(Report::read(p).unwrap().stale);
    }
}
