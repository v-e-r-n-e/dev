use super::*;
use std::sync::mpsc;

impl Picker {
    pub(super) fn hosts(demo: bool) -> [String; 2] {
        if demo {
            ["workbox".into(), "laptop".into()]
        } else {
            [native::machine(false), native::machine(true)]
        }
    }
    pub fn connect_other(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let local = !native::active();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(native::at(local, client::dashboard));
        });
    }
    pub(super) fn poll_other(&mut self) -> bool {
        if let Some(rx) = &self.pending
            && let Ok(result) = rx.try_recv()
        {
            self.pending = None;
            if let Ok((s, rx)) = result {
                self.receive(!native::active(), s);
                self.other_feed = Some(rx);
                return true;
            } else {
                self.monitors[usize::from(!native::active())].lost = true;
            }
        }
        let mut changed = false;
        while let Some(update) = self.other_feed.as_ref().and_then(|r| r.try_recv().ok()) {
            match update {
                Update::List(s) => {
                    self.receive(!native::active(), *s);
                    changed = true;
                }
                Update::Offline => {
                    self.other_feed = None;
                    self.monitors[usize::from(!native::active())].lost = true;
                    changed = true;
                }
                Update::Meter(m) => self.monitors[usize::from(!native::active())].push(m),
            }
        }
        changed
    }
    pub(super) fn catalog(&self, local: bool) -> &Snapshot {
        if local == native::active() {
            &self.data
        } else {
            &self.other
        }
    }
    pub(super) fn all(&self) -> impl Iterator<Item = &Tab> {
        self.data.tabs.iter().chain(&self.other.tabs)
    }
    pub(super) fn receive(&mut self, local: bool, mut data: Snapshot) {
        if data.stamp < self.catalog(local).stamp {
            return;
        }
        let current = self.rows().get(self.pos).cloned();
        if !self.demo {
            client::apply_visits(&mut data.tabs, local);
        }
        for t in &mut data.tabs {
            t.local = local;
            t.host = self.names[local as usize].clone();
        }
        let old = if local == native::active() {
            &mut self.data
        } else {
            &mut self.other
        };
        data.tabs.sort_by_key(|t| {
            old.tabs
                .iter()
                .position(|v| v.target == t.target)
                .unwrap_or(usize::MAX)
        });
        *old = data;
        if local != native::active() && self.other_preference_pending {
            let choice = self.preferred_for(local);
            if self.new_local == local {
                self.chosen = choice;
            } else {
                self.other_choice = choice;
            }
            self.other_preference_pending = false;
        }
        if let Some(old) = current
            && let Some(i) = self.rows().iter().position(|r| r == &old)
        {
            self.pos = i;
        }
    }
    fn preferred_for(&self, local: bool) -> String {
        let pref = if self.demo {
            String::new()
        } else {
            native::at(local, || {
                fs::read_to_string(state().join("agent")).unwrap_or_default()
            })
        };
        let agents = &self.catalog(local).agents;
        agents
            .iter()
            .find(|a| a.id == pref.trim() && a.installed)
            .or_else(|| agents.iter().find(|a| a.id == self.chosen && a.installed))
            .or_else(|| agents.iter().find(|a| a.installed))
            .map_or_else(|| self.chosen.clone(), |a| a.id.clone())
    }
    pub(super) fn flip_host(&mut self) {
        if !self.combined {
            return;
        }
        self.new_local = !self.new_local;
        if self.other_choice.is_empty() {
            self.other_preference_pending = self.new_local != native::active()
                && self.catalog(self.new_local).agents.is_empty();
            self.other_choice = self.preferred_for(self.new_local);
        }
        std::mem::swap(&mut self.chosen, &mut self.other_choice);
        self.reset();
    }
    pub(super) fn ensure_connected(&mut self, local: bool) -> Result<()> {
        if local != native::active() && self.other_feed.is_none() {
            if self.pending.is_none() {
                self.connect_other();
            }
            let result = self
                .pending
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(2));
            if matches!(result, Err(mpsc::RecvTimeoutError::Timeout)) {
                bail!("Still connecting. Try again when this host is ready.");
            }
            self.pending = None;
            let (s, rx) = result.context("Connection stopped")?.inspect_err(|_| {
                self.monitors[usize::from(local)].lost = true;
            })?;
            self.receive(local, s);
            self.other_feed = Some(rx);
        }
        Ok(())
    }
    pub(super) fn launch(
        &mut self,
        t: &mut Screen,
        key: String,
        local: bool,
    ) -> Result<Option<Value>> {
        if local && !native::ready() {
            self.change_location = true;
            self.after_setup = Some(key);
            return Ok(None);
        }
        let new_row = matches!(self.rows().get(self.pos), Some(Row::New));
        self.ensure_connected(local)?;
        let key = if new_row { self.chosen.clone() } else { key };
        let agents = &self.catalog(local).agents;
        let key = if agents.iter().any(|a| a.id == key && a.installed) {
            key
        } else {
            let available = agents.iter().filter(|a| a.installed).collect::<Vec<_>>();
            ensure!(!available.is_empty(), "No agents installed on this host.");
            let options = available
                .iter()
                .map(|a| (a.name.clone(), rgb(&a.color)))
                .collect::<Vec<_>>();
            available[choose(
                self,
                t,
                &format!("Choose an agent on {}", self.names[local as usize]),
                &options,
                0,
            )?]
            .id
            .clone()
        };
        let mut data = native::at(local, || -> Result<Value> {
            let reply = client::rpc(json!({"action":"open","agent":key}))?;
            let _ = private(&state().join("agent"), key.as_bytes());
            Ok(reply)
        })?;
        data["local"] = local.into();
        Ok(Some(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_catalog_resolves_choice_even_after_switching_back() {
        for switch_back in [true, false] {
            let mut picker = Picker::new(fixture(), true, false);
            picker.combined = true;
            picker.chosen = "codex".into();
            picker.flip_host();
            if switch_back {
                picker.flip_host();
            }
            let mut secondary = fixture();
            secondary.agents.retain(|a| a.id == "pi");
            picker.receive(true, secondary);
            if switch_back {
                assert_eq!(picker.chosen, "codex");
                picker.flip_host();
            }
            assert_eq!(picker.chosen, "pi");
            picker.flip_host();
            assert_eq!(picker.chosen, "codex");
        }
    }
}
