//! One fast path for live setup and a replayable, entirely synthetic practice run.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Local,
    Remote,
    Demo,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Welcome,
    Local,
    Remote,
}

struct Setup {
    step: Step,
    focus: usize,
    agents: Vec<(String, String)>,
    chosen: usize,
    folder: String,
    remote: String,
    warm: bool,
    existing: bool,
    set_default: bool,
    launching: bool,
    tour: bool,
    discovery_error: Option<String>,
    message: String,
    targets: Vec<Rect>,
}

pub fn onboarding(requested: Option<bool>, force: bool) -> Result<Option<Place>> {
    setup(requested, force, None)
}

pub fn setup(requested: Option<bool>, force: bool, launch: Option<&str>) -> Result<Option<Place>> {
    let local = requested.unwrap_or_else(native::default_local);
    // Workspace and profiles belong to the service, even on the host itself.
    if requested == Some(true) && native::service() {
        return Ok(Some(Place::Local));
    }
    if !force {
        if local && native::ready() {
            return Ok(Some(Place::Local));
        }
        if !local && native::remote() {
            return Ok(Some(Place::Remote));
        }
    }
    let mut setup = Setup::live(requested, force, launch);
    let place = setup.show(requested.is_some())?;
    if setup.set_default
        && let Some(Place::Local | Place::Remote) = place
    {
        private(
            &native::root().join("default"),
            if place == Some(Place::Local) {
                b"local"
            } else {
                b"remote"
            },
        )?;
    }
    Ok(place)
}

// Never use an installed profile, feed or client connection in the tour.
pub fn tour() -> Result<()> {
    let mut setup = Setup::sample();
    let Some(place) = setup.show(false)? else {
        return Ok(());
    };
    let mut data = fixture();
    let mut local = Snapshot {
        agents: data.agents.clone(),
        tabs: data.tabs.split_off(3),
        workspace: setup.folder.clone(),
        ..Snapshot::default()
    };
    for t in &mut local.tabs {
        t.cwd = setup.folder.clone();
    }
    let mut picker = Picker::new(data, true, false);
    if place == Place::Remote {
        let host = setup
            .remote
            .rsplit('@')
            .next()
            .unwrap_or("workbox")
            .to_owned();
        picker.names[0] = host.clone();
        for t in &mut picker.data.tabs {
            t.host = host.clone();
        }
    }
    picker.combined = true;
    picker.receive(true, local);
    picker.monitors[1].push(Meter {
        stamp: 1,
        cpu: Some(12),
        memory: Some([6400, 16384]),
        ..Meter::default()
    });
    if place == Place::Local {
        picker.flip_host();
        picker.chosen = setup.agents[setup.chosen].0.clone();
        if let Some(card) = picker
            .other
            .agents
            .iter_mut()
            .find(|a| a.id == picker.chosen)
        {
            card.warm = usize::from(setup.warm);
            card.ready = card.warm;
            card.state = if setup.warm { "Ready" } else { "Start" }.into();
        }
    }
    picker.show(&mut None)?;
    Ok(())
}

impl Setup {
    fn sample() -> Self {
        Self {
            step: Step::Welcome,
            focus: 0,
            agents: fixture()
                .agents
                .into_iter()
                .map(|a| (a.id, a.name))
                .collect(),
            chosen: 0,
            folder: "~/Projects/orbit".into(),
            remote: "workbox".into(),
            warm: false,
            existing: false,
            set_default: false,
            launching: false,
            tour: true,
            discovery_error: None,
            message: String::new(),
            targets: vec![],
        }
    }
    fn live(requested: Option<bool>, force: bool, launch: Option<&str>) -> Self {
        let cfg = native::root().join("local");
        let last =
            fs::read_to_string(home().join(".local/state/dev/local/agent")).unwrap_or_default();
        let (agents, discovery_error) = match native::discover() {
            Ok(agents) => (agents, None),
            Err(_) => (
                vec![],
                Some("Check ~/.config/dev/local/agents.toml and reopen setup.".into()),
            ),
        };
        let chosen = agents
            .iter()
            .position(|a| a.0 == launch.unwrap_or(last.trim()))
            .unwrap_or(0);
        let folder = fs::read_to_string(cfg.join("workspace")).unwrap_or_else(|_| {
            let cwd = env::current_dir().unwrap_or_else(|_| home());
            if cwd != home()
                && let Ok(relative) = cwd.strip_prefix(home())
            {
                return format!("~/{}", relative.display());
            }
            if home().join("Projects").is_dir() {
                "~/Projects".into()
            } else {
                "~".into()
            }
        });
        Self {
            step: match requested {
                Some(true) => Step::Local,
                Some(false) => Step::Remote,
                None => Step::Welcome,
            },
            focus: 0,
            chosen,
            agents,
            folder: folder.trim().into(),
            remote: client::configured_host().unwrap_or_default(),
            warm: false,
            launching: launch.is_some(),
            set_default: force && requested.is_none(),
            existing: cfg.join("agents.toml").is_file(),
            tour: false,
            discovery_error,
            message: String::new(),
            targets: vec![],
        }
    }
    fn show(&mut self, direct: bool) -> Result<Option<Place>> {
        terminal::enable_raw_mode()?;
        let _restore = Restore;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        let blank = Picker::new(Snapshot::default(), true, false);
        let mut pressed = None;
        loop {
            term.draw(|f| self.draw(f))?;
            let Some(event) = visible_event(&term)? else {
                pressed = None;
                continue;
            };
            let count = self.targets.len().max(1);
            let previous = self.focus;
            let mut activate = false;
            let mut cycle = None;
            match event {
                Event::Key(k) if k.kind != KeyEventKind::Release => match k.code {
                    K::Esc => {
                        if direct || self.step == Step::Welcome {
                            return Ok(None);
                        }
                        self.focus = usize::from(self.step == Step::Remote);
                        self.step = Step::Welcome;
                        self.message.clear();
                        continue;
                    }
                    K::Char('c') if k.modifiers.contains(M::CONTROL) => return Ok(None),
                    K::Up | K::BackTab => self.focus = (self.focus + count - 1) % count,
                    K::Down | K::Tab => self.focus = (self.focus + 1) % count,
                    K::Home => self.focus = 0,
                    K::End => self.focus = count - 1,
                    K::Left | K::Right
                        if self.step == Step::Local && (2..=3).contains(&self.focus) =>
                    {
                        cycle = Some(k.code == K::Right);
                        activate = true;
                    }
                    K::Enter | K::Char(' ') => activate = true,
                    _ => {}
                },
                Event::Mouse(m) => {
                    let hit = self
                        .targets
                        .iter()
                        .position(|r| r.contains((m.column, m.row).into()));
                    match m.kind {
                        Mouse::Down(MouseButton::Left) => pressed = hit,
                        Mouse::Up(MouseButton::Left) => {
                            if let Some(i) = hit
                                && pressed.take() == hit
                            {
                                self.focus = i;
                                activate = true;
                            }
                        }
                        Mouse::Moved => {
                            if let Some(i) = hit {
                                self.focus = i
                            }
                        }
                        Mouse::ScrollDown => self.focus = (self.focus + 1).min(count - 1),
                        Mouse::ScrollUp => self.focus = self.focus.saturating_sub(1),
                        _ => {}
                    }
                }
                _ => {}
            }
            if previous != self.focus || activate {
                self.message.clear();
            }
            if !activate {
                continue;
            }
            match self.apply(&blank, &mut term, cycle) {
                Ok(Some(place)) => return Ok(Some(place)),
                Err(e) if !e.is::<Cancel>() => self.message = clean(&e.to_string()),
                _ => {}
            }
        }
    }
    fn apply(
        &mut self,
        blank: &Picker,
        t: &mut Screen,
        cycle: Option<bool>,
    ) -> Result<Option<Place>> {
        match self.step {
            Step::Welcome => {
                if self.focus == 2 {
                    return Ok(Some(Place::Demo));
                }
                if self.focus == 0 && !self.tour && native::service() {
                    return Ok(Some(Place::Local));
                }
                self.step = if self.focus == 0 {
                    Step::Local
                } else {
                    Step::Remote
                };
                self.focus = 0;
            }
            Step::Local => match self.focus {
                0 => {
                    if self.tour {
                        return Ok(Some(Place::Local));
                    }
                    if let Some(error) = &self.discovery_error {
                        bail!("{error}")
                    }
                    let agent = &self
                        .agents
                        .get(self.chosen)
                        .context("No terminal found. Check your shell and PATH.")?
                        .0;
                    native::check_tmux()?;
                    native::configure(&self.folder, agent, self.warm)?;
                    return Ok(Some(Place::Local));
                }
                1 => {
                    let folder = input(
                        blank,
                        t,
                        "Starting folder",
                        "Enter a trusted folder. Use ~ or an absolute path.",
                        &self.folder,
                    )?;
                    ensure!(
                        folder == "~" || folder.starts_with("~/") || folder.starts_with('/'),
                        "Use an absolute path or ~/Projects."
                    );
                    ensure!(
                        self.tour || expand(&folder).is_dir(),
                        "Folder not found. Choose an existing directory."
                    );
                    self.folder = folder;
                    self.focus = 0;
                }
                2 if !self.agents.is_empty() => {
                    if let Some(next) = cycle {
                        let len = self.agents.len();
                        self.chosen = (self.chosen + if next { 1 } else { len - 1 }) % len;
                    } else {
                        let options = self
                            .agents
                            .iter()
                            .map(|(_, name)| (name.clone(), FG))
                            .collect::<Vec<_>>();
                        self.chosen = choose(blank, t, "First terminal", &options, self.chosen)?;
                        self.focus = 0;
                    }
                }
                3 if !self.existing => self.warm = cycle.unwrap_or(!self.warm),
                _ => {}
            },
            Step::Remote => {
                if self.focus == 1 || self.remote.is_empty() {
                    let host = input(
                        blank,
                        t,
                        "SSH destination",
                        "SSH alias or user@host only. Never enter a password.",
                        &self.remote,
                    )?;
                    client::validate_destination(&host)?;
                    self.remote = host;
                    self.focus = 0;
                } else {
                    if self.tour {
                        return Ok(Some(Place::Remote));
                    }
                    ensure!(
                        env::var("DEV_HOST").map_or(true, |v| v.trim() == self.remote),
                        "DEV_HOST overrides the saved destination. Unset it before switching hosts."
                    );
                    self.message = "Checking SSH and Dev…   Esc to cancel".into();
                    t.draw(|f| self.draw(f))?;
                    self.message.clear();
                    client::check_host(&self.remote, || {
                        if event::poll(Duration::from_millis(45))? {
                            match event::read()? {
                                Event::Key(k)
                                    if k.code == K::Esc
                                        || (k.code == K::Char('c')
                                            && k.modifiers.contains(M::CONTROL)) =>
                                {
                                    return Err(Cancel::Back.into());
                                }
                                _ => {}
                            }
                        }
                        Ok(())
                    })?;
                    private(&native::root().join("host"), self.remote.as_bytes())?;
                    return Ok(Some(Place::Remote));
                }
            }
        }
        Ok(None)
    }
    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        paint(f, area, BG);
        self.targets.clear();
        let (cols, h) = (area.width, area.height);
        if cols < 20 || h < 8 {
            line(f, 0, 0, cols, "Expand terminal", DIM);
            return;
        }
        let agent = self
            .agents
            .get(self.chosen)
            .map_or("No terminal found", |a| a.1.as_str());
        let found = match self.agents.len() {
            _ if !self.tour && native::service() => "Shared Dev sessions on this host".into(),
            0 => "Check local setup".into(),
            1 => format!("{agent} available"),
            n => {
                let first = &self.agents[0].1;
                let second = &self.agents[1].1;
                if n == 2 {
                    format!("{first} · {second}")
                } else {
                    format!("{first} · {second} · +{}", n - 2)
                }
            }
        };
        let mut items = match self.step {
            Step::Welcome => vec![
                (native::label(), found),
                ("SSH host", "Work on a Linux machine".into()),
                ("Explore the demo", "Fictional sessions, offline".into()),
            ],
            Step::Local => vec![
                (
                    if self.launching {
                        "Start session"
                    } else {
                        "Open workspace"
                    },
                    format!("{}  ·  {agent}", native::label()),
                ),
                ("Starting folder", self.folder.clone()),
                ("First terminal", format!("{agent}  ‹ ›")),
            ],
            Step::Remote => vec![
                (
                    if self.remote.is_empty() {
                        "Enter SSH host"
                    } else if self.tour {
                        "Preview workspace"
                    } else {
                        "Check & connect"
                    },
                    if self.tour {
                        "Offline practice".into()
                    } else {
                        "Verify SSH and Dev".into()
                    },
                ),
                (
                    "Destination",
                    if self.remote.is_empty() {
                        "alias or user@host".into()
                    } else {
                        self.remote.clone()
                    },
                ),
            ],
        };
        if self.step == Step::Local && !self.existing {
            items.push((
                "Keep one ready",
                if self.warm {
                    format!("On  ·  Prelaunch {agent}")
                } else {
                    "Off  ·  Start on demand".into()
                },
            ));
        }
        let (title, subtitle) = match self.step {
            Step::Welcome => ("Welcome to Dev", "Where should your agents run?"),
            Step::Local => (
                "Your workspace",
                "Choose a trusted folder and your first terminal.",
            ),
            Step::Remote => (
                "Connect over SSH",
                "Use an SSH alias or user@host. Keep your keys in OpenSSH.",
            ),
        };
        let w = cols.saturating_sub(if cols >= 54 { 6 } else { 2 }).min(84);
        let wide = w >= 70 && h >= 22;
        let full = h >= 21 && w >= 44;
        let x = (cols - w) / 2;
        let y = if full { (h - 21) / 2 } else { 0 };
        let left = if wide { w / 2 - 1 } else { w };
        let start = if full {
            y + 6
        } else if h >= 16 {
            3
        } else {
            1
        };
        let stride = if full {
            3
        } else if h >= 12 {
            2
        } else {
            1
        };
        if full {
            line(f, x, y, w, "◈  dev", MINT);
            let step = if self.step == Step::Welcome {
                "01   ━━━ ┄┄┄   02"
            } else {
                "01   ━━━ ━━━   02"
            };
            right(f, x + w, y, 18, step, MINT);
            if self.tour {
                line(f, x + 10, y, w - 29, "TOUR  ·  No changes", GOLD);
            }
            line(f, x, y + 2, w, title, FG);
            f.buffer_mut()
                .set_style(Rect::new(x, y + 2, w, 1), Style::new().bold());
            line(f, x, y + 3, w, subtitle, SOFT);
        } else {
            line(f, x, 0, w, title, MINT);
            if self.tour && w >= 30 {
                right(f, x + w, 0, 6, "TOUR", GOLD);
            }
            if start == 3 {
                line(f, x, 1, w, subtitle, SOFT);
            }
        }
        for (i, (label, desc)) in items.iter().enumerate() {
            let row = start + i as u16 * stride;
            let selected = i == self.focus;
            let rect = Rect::new(x, row, left, stride.min(2));
            self.targets.push(rect);
            paint(f, rect, if selected { ACTIVE } else { FIELD });
            let fg = if selected { FG } else { SOFT };
            if selected {
                for r in row..row + rect.height {
                    line(f, x, r, 1, "▎", MINT);
                }
                right(f, x + left - 1, row, 1, "›", MINT);
            }
            if stride == 1 {
                let text = if i == 0 || self.step == Step::Welcome {
                    label.to_string()
                } else {
                    format!("{label}  {desc}")
                };
                line(f, x + 1, row, left - 2, &text, fg);
            } else {
                line(f, x + 2, row, left - 4, label, fg);
                line(
                    f,
                    x + 2,
                    row + 1,
                    left - 3,
                    desc,
                    if selected { MINT } else { DIM },
                );
            }
        }
        let (heading, body, note) = match (self.step, self.focus) {
            (Step::Welcome, 0) => (
                "On this computer",
                "Start where you are. Dev keeps each terminal in tmux so you can close a tab and come back.",
                "No server needed",
            ),
            (Step::Welcome, 1) => (
                "On another machine",
                "Keep builds and agents on a Linux host. They can keep working while your laptop sleeps.",
                "Add local sessions later",
            ),
            (Step::Welcome, _) => (
                "Try the picker",
                "Search for orbit, or open the Inbox to see an approval and a task ready for review.",
                "No login or setup",
            ),
            (Step::Local, 1) => (
                "Starting folder",
                "New sessions open here. Pick a project you trust. An agent can read other files your account can access.",
                "Enter to edit",
            ),
            (Step::Local, 2) => (
                "Installed terminals",
                "Choose a CLI you already use. Pick Shell to try a session without an agent account.",
                "Enter to see all",
            ),
            (Step::Local, 3) => (
                "Warm sessions",
                "A spare is a real process. Its startup hooks can use memory and contact a provider before you type.",
                "Off by default",
            ),
            (Step::Local, _) if self.launching => (
                "Ready to start",
                "Dev will save these local settings and launch the terminal in your starting folder.",
                "Esc to cancel",
            ),
            (Step::Local, _) => (
                "What opens next",
                "The picker lists your sessions. Select New session to begin. Close the tab and run dev again to reconnect.",
                if self.tour {
                    "Preview with sample data"
                } else if self.warm {
                    "One spare starts now"
                } else if self.existing {
                    "Existing profiles preserved"
                } else {
                    "Starts on demand"
                },
            ),
            (Step::Remote, _) => (
                "Before connecting",
                "Verify the host key with ssh first. Run ./install host on Linux, then sign in to your agent CLIs there.",
                "See docs/ssh.md",
            ),
        };
        if wide {
            let px = x + left + 3;
            let pw = w - left - 3;
            paint(f, Rect::new(px, start, pw, 11), FIELD);
            line(f, px + 2, start + 1, pw - 4, heading, MINT);
            f.render_widget(
                Paragraph::new(body).fg(TEXT).wrap(Wrap { trim: true }),
                Rect::new(px + 2, start + 3, pw - 4, 5),
            );
            line(f, px + 2, start + 9, pw - 4, note, SOFT);
        }
        let end = if full { y + 20 } else { h - 1 };
        let status = if !self.message.is_empty() {
            Some(self.message.as_str())
        } else if self.step == Step::Local {
            self.discovery_error.as_deref()
        } else {
            None
        };
        if let Some(status) = status {
            let n = (end + 1 - (start + items.len() as u16 * stride)).clamp(1, 3);
            let r = Rect::new(x, end + 1 - n, w, n);
            paint(f, r, BG);
            f.render_widget(Paragraph::new(status).fg(GOLD).wrap(Wrap { trim: true }), r);
            return;
        }
        if full {
            let hint = if self.tour {
                "Practice only. Nothing is saved or launched."
            } else if self.set_default && self.step != Step::Welcome {
                "Saving makes this the preferred host for dev."
            } else if !wide {
                note
            } else if self.step == Step::Welcome {
                "You can use both. Change the default with dev --setup."
            } else if self.step == Step::Local {
                &self.folder
            } else {
                "Dev checks the connection before saving."
            };
            line(f, x, end - 2, w, hint, SOFT);
            line(f, x, end - 1, w, &"─".repeat(w as usize), RULE);
        }
        let help = if self.step == Step::Local && self.focus >= 2 {
            "← → Change    Enter Select    Esc Back"
        } else if self.step == Step::Welcome {
            "↑ ↓ Move    Enter Select    Esc Exit"
        } else {
            "↑ ↓ Move    Enter Select    Esc Back"
        };
        line(
            f,
            x,
            end,
            w,
            if w < 36 { "↑↓  Enter  Esc" } else { help },
            DIM,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_keeps_every_action_accessible() {
        let mut setup = Setup::sample();
        for (width, height) in [(20, 8), (29, 12), (48, 18), (72, 21), (78, 22), (140, 38)] {
            let mut term =
                Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            for (step, n) in [(Step::Welcome, 3), (Step::Local, 4), (Step::Remote, 2)] {
                setup.step = step;
                for i in 0..n {
                    setup.focus = i;
                    term.draw(|f| setup.draw(f)).unwrap();
                    assert_eq!(setup.targets.len(), n);
                    for r in &setup.targets {
                        assert!(r.right() <= width && r.bottom() < height);
                    }
                }
            }
        }
    }
}
