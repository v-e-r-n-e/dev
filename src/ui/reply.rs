//! Owner interaction is confined to the local question view. No CLI answer
//! verb, persisted credentials, browser launch or answer on the session feed.
use super::*;
use reqwest::{blocking::Client, header::HeaderValue};
use std::io::Read;

#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Draft {
    #[serde(default)]
    chosen: Option<String>,
    #[serde(default)]
    answer: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Answer,
    Undo,
    Send,
}

pub(super) struct Submission {
    action: Action,
    expected: Value,
    draft: Draft,
}
fn read(response: reqwest::blocking::Response) -> Result<Vec<u8>> {
    ensure!(response.status().is_success(), "Request refused");
    let mut data = vec![];
    response.take(1_048_577).read_to_end(&mut data)?;
    ensure!(data.len() <= 1_048_576, "Oversized response");
    Ok(data)
}
fn token(page: &str) -> Result<HeaderValue> {
    let value = page
        .split_once("'X-Questions-Token':")
        .and_then(|(_, s)| s.trim_start().strip_prefix('\''))
        .and_then(|s| s.split_once('\''))
        .map(|p| p.0)
        .context("Owner page unavailable")?;
    ensure!(
        !value.is_empty()
            && value.len() <= 256
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "Invalid owner page"
    );
    let mut header = HeaderValue::from_str(value)?;
    header.set_sensitive(true);
    Ok(header)
}
const ORIGIN: &str = "http://127.0.0.1:8899";
fn owner(origin: &str) -> Result<(Client, HeaderValue)> {
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()?;
    let page = read(client.get(origin).send()?)?;
    Ok((client, token(std::str::from_utf8(&page)?)?))
}
fn current(client: &Client, origin: &str, id: &str, header: &HeaderValue) -> Result<Value> {
    ensure!(desk::valid_question_id(id), "Invalid question ID");
    let response = client
        .get(format!("{origin}/api/questions/{id}"))
        .header("Origin", origin)
        .header("X-Questions-Token", header.clone())
        .send()?;
    let item: Value = serde_json::from_slice(&read(response)?)?;
    ensure!(item["id"] == id, "Question changed");
    Ok(item)
}
pub(super) fn detail(id: &str) -> Result<Value> {
    // The agent adapter brings up the private tunnel. Only an owner read
    // includes the server's pending answer and undo deadline.
    if desk::queue(&["status"]).is_ok_and(|s| s["ok"] == true) {
        let (client, header) = owner(ORIGIN)?;
        return current(&client, ORIGIN, id, &header);
    }
    desk::queue(&["get", id])
}
impl Submission {
    pub(super) fn simulate(&self, q: &mut Value) {
        match self.action {
            Action::Answer => q["pending"] = json!(self.draft),
            Action::Undo => q["pending"] = Value::Null,
            Action::Send => {
                q["status"] = json!("answered");
                q["chosen"] = q["pending"]["chosen"].take();
                q["answer"] = q["pending"]["answer"].take();
                q["pending"] = Value::Null;
            }
        }
    }
    pub(super) fn submit(&self) -> Result<()> {
        self.post(ORIGIN)
    }
    fn post(&self, origin: &str) -> Result<()> {
        let id = self.expected["id"].as_str().context("Missing question")?;
        ensure!(
            desk::valid_question_id(id) && self.expected["status"] == "open",
            "Question unavailable"
        );
        let endpoint = format!("{origin}/api/questions/{id}");
        let (client, header) = owner(origin)?;
        let fresh = current(&client, origin, id, &header)?;
        ensure!(fresh == self.expected, "Question changed");
        let (path, body) = match (self.action, fresh["pending"].is_null()) {
            (Action::Answer, true) => {
                ensure!(self.draft.valid(), "Empty or invalid answer");
                if let Some(choice) = &self.draft.chosen {
                    ensure!(
                        usage::array(&fresh["options"]).iter().any(|v| v == choice),
                        "Choices changed"
                    );
                }
                ("answer", serde_json::to_vec(&self.draft)?)
            }
            (Action::Undo, false) => ("undo", b"{}".to_vec()),
            (Action::Send, false) => ("send", b"{}".to_vec()),
            _ => bail!("Reply changed"),
        };
        let res = client
            .post(format!("{endpoint}/{path}"))
            .header("Origin", origin)
            .header("X-Questions-Token", header)
            .header("Content-Type", "application/json")
            .body(body)
            .send()?;
        let _: Value = serde_json::from_slice(&read(res)?)?;
        Ok(())
    }
}
impl Draft {
    fn valid(&self) -> bool {
        (self.chosen.is_some() || !self.answer.trim().is_empty())
            && self.answer.chars().count() <= 8000
    }
}
#[derive(Default)]
pub(super) struct Composer {
    record: Option<Value>,
    draft: Draft,
    editing: bool,
    pub busy: bool,
    error: bool,
    choices: Vec<(Rect, usize)>,
    input: Rect,
    submit: Rect,
    undo: Rect,
}
pub(super) enum Intent {
    Pass,
    Redraw,
    Submit(Box<Submission>),
}
impl Composer {
    pub fn sync(&mut self, record: Option<Value>) {
        if self.record == record {
            return;
        }
        let same = self
            .record
            .as_ref()
            .zip(record.as_ref())
            .is_some_and(|(a, b)| {
                [
                    "id",
                    "question",
                    "context",
                    "options",
                    "from",
                    "asked",
                    "recommend",
                ]
                .iter()
                .all(|k| a[*k] == b[*k])
            });
        if !same {
            *self = Self::default();
        }
        if let Some(q) = &record
            && q["pending"].is_object()
        {
            self.draft = serde_json::from_value(q["pending"].clone()).unwrap_or_default();
            self.editing = false;
        }
        self.record = record;
    }
    fn pending(&self) -> bool {
        self.record
            .as_ref()
            .is_some_and(|q| q["pending"].is_object())
    }
    pub fn visible_choices(&self) -> usize {
        self.choices.len()
    }
    pub fn active(&self) -> bool {
        self.record.is_some()
    }
    pub fn finish(&mut self, failed: bool) {
        self.busy = false;
        self.error = failed;
    }
    pub fn draw(
        &mut self,
        f: &mut Frame,
        frame: Surface,
        top: u16,
        demo: bool,
        offline: bool,
    ) -> u16 {
        self.choices.clear();
        self.input = Rect::default();
        self.submit = Rect::default();
        self.undo = Rect::default();
        let Surface { x, w, bottom, .. } = frame;
        let Some(q) = &self.record else { return bottom };
        let pending = self.pending();
        let opts = usage::array(&q["options"]);
        let limit = (bottom - top).saturating_sub(3);
        let n = if pending {
            0
        } else {
            opts.len().min(6).min(limit.saturating_sub(1) as usize)
        };
        let lines = if pending {
            [
                self.draft.chosen.as_deref().unwrap_or(""),
                &self.draft.answer,
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ")
        } else {
            self.draft.answer.clone()
        };
        let empty = lines.is_empty();
        let prompt = if empty && !self.editing {
            "Reply or add a note…".to_owned()
        } else {
            format!(
                "{}{}",
                lines
                    .split('\n')
                    .map(clean_line)
                    .collect::<Vec<_>>()
                    .join("\n"),
                if self.editing { "▏" } else { "" }
            )
        };
        let para = Paragraph::new(prompt)
            .style(Style::new().fg(if empty && !self.editing { DIM } else { FG }))
            .wrap(Wrap { trim: false });
        let depth = para.line_count(w - 5).min(u16::MAX as usize) as u16;
        let height = depth.clamp(1, limit.saturating_sub(n as u16).clamp(1, 4));
        let start = bottom - height - n as u16;
        for (i, o) in opts.iter().take(n).enumerate() {
            let Some(choice) = o.as_str() else { continue };
            let selected = self.draft.chosen.as_deref() == Some(choice);
            let y = start + i as u16;
            let rect = Rect::new(x, y, w, 1);
            paint(f, rect, if selected { ACTIVE } else { PANEL });
            line(
                f,
                x + 1,
                y,
                4,
                &format!("{} {}", i + 1, if selected { "●" } else { "○" }),
                MINT,
            );
            let label = markdown::plain(choice);
            let rec = q["recommend"] == *o && Line::from(label.as_str()).width() + 22 < w as usize;
            line(f, x + 6, y, w - 7, &label, if selected { MINT } else { FG });
            if rec {
                right(f, x + w - 2, y, 12, "Recommended", SOFT);
            }
            self.choices.push((rect, i));
        }
        self.input = Rect::new(x, bottom - height, w, height);
        paint(f, self.input, if self.editing { ACTIVE } else { STRIPE });
        line(f, x + 1, bottom - height, 2, "›", MINT);
        f.render_widget(
            para.scroll((depth.saturating_sub(height), 0)),
            Rect::new(x + 4, bottom - height, w - 5, height),
        );
        let y = bottom;
        if offline || self.busy {
            frame.footer(
                f,
                if self.busy {
                    "Saving…"
                } else {
                    "Offline · draft kept"
                },
                "",
                GOLD,
            );
        } else {
            let can_send = self.draft.valid();
            let button = if pending {
                "Send now [s]"
            } else if can_send {
                "Send ↵"
            } else {
                "Reply ↵"
            };
            let bw = Line::from(button).width() as u16 + 2;
            let status = if self.error {
                "Check status · save failed"
            } else if self.draft.answer.chars().count() > 8000 {
                "Over 8,000 characters"
            } else if pending {
                if demo { "Sample pending" } else { "Sending…" }
            } else if self.editing {
                "Esc  Done editing"
            } else if n > 0 {
                if can_send {
                    "Type a note  ·  Enter  Send"
                } else {
                    "Number  Select   ·   Enter  Reply"
                }
            } else {
                "Enter  Reply"
            };
            paint(f, Rect::new(x, y, w, 1), STATS);
            let bx = x + w - bw;
            self.submit = Rect::new(bx, y, bw, 1);
            paint(f, self.submit, ACTIVE);
            line(f, bx + 1, y, bw - 2, button, MINT);
            let end = if pending {
                self.undo = Rect::new(bx - 10, y, 10, 1);
                line(f, bx - 9, y, 9, "Undo [u]", GOLD);
                bx - 10
            } else {
                bx
            };
            line(
                f,
                x + 1,
                y,
                end.saturating_sub(x + 2),
                status,
                if self.error { GOLD } else { SOFT },
            );
        }
        start
    }
    pub fn event(&mut self, event: &Event, offline: bool) -> Intent {
        let Some(q) = &self.record else {
            return Intent::Pass;
        };
        let pending = self.pending();
        let opts = usage::array(&q["options"]);
        let mut choice = None;
        let mut action = None;
        match event {
            Event::Mouse(m) if m.kind == Mouse::Down(MouseButton::Left) => {
                let pt = Position::new(m.column, m.row);
                if self.submit.contains(pt) {
                    action = Some(if pending {
                        Action::Send
                    } else {
                        Action::Answer
                    })
                } else if pending && self.undo.contains(pt) {
                    action = Some(Action::Undo)
                } else if !pending && self.input.contains(pt) {
                    self.editing = true
                } else if let Some((_, i)) = self.choices.iter().find(|(r, _)| r.contains(pt)) {
                    choice = Some(*i)
                } else {
                    return Intent::Pass;
                }
            }
            Event::Paste(s) if !pending && !self.busy => {
                self.editing = true;
                let value = s.replace("\r\n", "\n").replace('\r', "\n");
                self.draft.answer.push_str(
                    &value
                        .split('\n')
                        .map(clean_line)
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(M::CONTROL);
                if ctrl && matches!(k.code, K::Char('c' | 'k' | 'n')) {
                    return Intent::Pass;
                }
                if self.busy {
                    return Intent::Redraw;
                }
                match k.code {
                    K::Char('u') if pending && !ctrl => action = Some(Action::Undo),
                    K::Char('s') if pending && !ctrl => action = Some(Action::Send),
                    _ if pending => return Intent::Pass,
                    K::Esc if self.editing => self.editing = false,
                    K::Enter if k.modifiers.contains(M::SHIFT) => {
                        self.editing = true;
                        self.draft.answer.push('\n')
                    }
                    K::Enter if k.kind == KeyEventKind::Press => action = Some(Action::Answer),
                    K::Char('j') if ctrl => {
                        self.editing = true;
                        self.draft.answer.push('\n')
                    }
                    _ if self.editing && erase(&mut self.draft.answer, k) => {}
                    K::Char(c) if !ctrl && self.editing && !c.is_control() => {
                        self.draft.answer.push(c)
                    }
                    K::Char(c @ '1'..='6') if !ctrl && !self.editing => {
                        choice = Some(c as usize - '1' as usize)
                    }
                    K::Tab if !opts.is_empty() => {
                        choice = Some(
                            self.draft
                                .chosen
                                .as_ref()
                                .and_then(|v| opts.iter().position(|x| x == v))
                                .map_or(0, |i| (i + 1) % opts.len()),
                        )
                    }
                    K::Char(c) if !ctrl && !matches!(c, '?') && !c.is_control() => {
                        self.editing = true;
                        self.draft.answer.push(c)
                    }
                    _ => return Intent::Pass,
                }
            }
            _ => return Intent::Pass,
        }
        if self.busy {
            return Intent::Redraw;
        }
        if let Some(i) = choice
            && let Some(value) = opts.get(i).and_then(Value::as_str)
        {
            self.draft.chosen = if self.draft.chosen.as_deref() == Some(value) {
                None
            } else {
                Some(value.to_owned())
            };
        }
        if let Some(action) = action
            && !offline
        {
            if action == Action::Answer && !self.draft.valid() {
                self.editing = true;
                return Intent::Redraw;
            }
            self.busy = true;
            self.error = false;
            return Intent::Submit(Box::new(Submission {
                action,
                expected: q.clone(),
                draft: self.draft.clone(),
            }));
        }
        Intent::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn owner_writes_are_explicit_and_bound_to_the_visible_record() {
        for action in [Action::Answer, Action::Undo, Action::Send] {
            for stale in [true, false] {
                let mut q = json!({"id":"q1","status":"open","question":"Which color?","options":["Blue","Red"]});
                let draft = Draft {
                    answer: "Keep it dark".into(),
                    chosen: Some("Blue".into()),
                };
                if action != Action::Answer {
                    q["pending"] = json!(draft);
                }
                let job = Submission {
                    action,
                    expected: q.clone(),
                    draft,
                };
                if stale {
                    q["status"] = json!("withdrawn");
                }
                let server = TcpListener::bind("127.0.0.1:0").unwrap();
                let origin = format!("http://{}", server.local_addr().unwrap());
                let client_origin = origin.clone();
                let client = std::thread::spawn(move || job.post(&client_origin).is_ok());
                let route = match action {
                    Action::Answer => "answer",
                    Action::Send => "send",
                    Action::Undo => "undo",
                };
                let responses = [
                    "'X-Questions-Token':'fixture'".to_owned(),
                    q.to_string(),
                    "{}".to_owned(),
                ];
                for (i, body) in responses.iter().take(if stale { 2 } else { 3 }).enumerate() {
                    let (mut stream, _) = server.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut buf = BufReader::new(&stream);
                    let mut headers = String::new();
                    while !headers.ends_with("\r\n\r\n") {
                        assert_ne!(buf.read_line(&mut headers).unwrap(), 0);
                    }
                    let headers = headers.to_ascii_lowercase();
                    if i == 2 {
                        assert!(headers.starts_with(&format!("post /api/questions/q1/{route} ")));
                        assert!(headers.contains("x-questions-token: fixture"));
                        assert!(headers.contains(&format!("origin: {origin}")));
                        let size = headers
                            .split_once("content-length: ")
                            .unwrap()
                            .1
                            .lines()
                            .next()
                            .unwrap()
                            .parse::<usize>()
                            .unwrap();
                        let mut bytes = vec![0; size];
                        buf.read_exact(&mut bytes).unwrap();
                        let payload: Value = serde_json::from_slice(&bytes).unwrap();
                        assert_eq!(
                            payload,
                            if action == Action::Answer {
                                json!({"answer":"Keep it dark","chosen":"Blue"})
                            } else {
                                json!({})
                            }
                        );
                    } else {
                        assert!(headers.starts_with(if i == 0 {
                            "get / "
                        } else {
                            "get /api/questions/q1 "
                        }));
                        assert_eq!(headers.contains("x-questions-token: fixture"), i == 1);
                    }
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
                drop(server);
                assert_eq!(client.join().unwrap(), !stale);
            }
        }
    }
    #[test]
    fn paste_and_refresh_do_not_submit_an_answer() {
        let mut composer = Composer::default();
        let q = desk::sample_question();
        composer.sync(Some(q.clone()));
        let key = |code| Event::Key(event::KeyEvent::new(code, M::NONE));
        assert!(matches!(
            composer.event(&key(K::Enter), false),
            Intent::Redraw
        ));
        assert!(matches!(
            composer.event(&Event::Paste("123\nline 2".into()), false),
            Intent::Redraw
        ));
        composer.sync(Some(q));
        assert_eq!(composer.draft.answer, "123\nline 2");
        assert!(matches!(
            composer.event(&key(K::Enter), false),
            Intent::Submit(_)
        ));
        assert!(matches!(
            composer.event(&key(K::Enter), false),
            Intent::Redraw
        ));
    }
}
