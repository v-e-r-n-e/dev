//! Optional client-only integrations. The session feed never carries question
//! text, account names, project spend, provider credentials or transcripts.
use super::*;
use std::{collections::BTreeMap, sync::mpsc, thread};

#[derive(Default)]
pub(super) struct Reading {
    pub questions: Option<BTreeMap<String, Question>>,
    availability: usage::Availability,
    stale: bool,
}
pub(super) fn adapter() -> PathBuf {
    home().join(".local/libexec/dev-q")
}
// Keep the picker lightweight. Context, choices and answers are fetched only
// after opening a specific decision or the archive.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Question {
    pub id: String,
    pub title: String,
    pub sender: String,
    pub topic: String,
    pub asked: u64,
    pub blocking: bool,
}
impl Question {
    pub fn key(&self, col: Column) -> (u64, String) {
        match col {
            Column::Original | Column::Host => (0, String::new()),
            Column::Session => (0, self.title.to_lowercase()),
            Column::Agent => (0, self.sender.to_lowercase()),
            Column::Project => (0, self.topic.to_lowercase()),
            Column::Activity | Column::Visited => (self.asked, String::new()),
            Column::Status => (if self.blocking { 0 } else { 1 }, "question".into()),
        }
    }
}
fn summaries(items: &[Value]) -> BTreeMap<String, Question> {
    items
        .iter()
        .filter_map(|q| {
            let id = text(q, "id");
            if q["status"] != "open" || !desk::valid_question_id(&id) {
                return None;
            }
            let title = markdown::summary(&text(q, "question"));
            let asked = q["asked"]
                .as_str()
                .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
                .and_then(|v| v.timestamp().try_into().ok())
                .unwrap_or(0);
            Some((
                id.clone(),
                Question {
                    id,
                    title: if title.is_empty() {
                        "Open question".into()
                    } else {
                        title
                    },
                    sender: clean(&text(q, "from")),
                    topic: clean(&text(q, "topic")),
                    asked,
                    blocking: q["blocking"] == true,
                },
            ))
        })
        .collect()
}
#[derive(Default)]
pub(super) struct Tools {
    pub queue: bool,
    pub meter: bool,
    pub reading: Reading,
    updates: Option<Receiver<Reading>>,
    wake: Option<mpsc::SyncSender<()>>,
}
impl Tools {
    pub fn start(demo: bool, disabled: bool) -> Self {
        if demo && !disabled {
            return Self {
                queue: true,
                reading: Reading {
                    questions: Some(summaries(&[desk::sample_question()])),
                    ..Default::default()
                },
                ..Default::default()
            };
        }
        if disabled || demo {
            return Self::default();
        }
        let queue = adapter().is_file();
        let meter = usage::path().is_some_and(|p| p.is_file());
        if !queue && !meter {
            return Self::default();
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (wake, refresh) = mpsc::sync_channel(1);
        thread::spawn(move || {
            loop {
                let mut reading = Reading::default();
                if meter && let Ok(Some(report)) = usage::report(false) {
                    reading.load(&report);
                }
                if queue {
                    reading.questions = desk::queue(&["list", "--open", "--json"])
                        .ok()
                        .and_then(|v| v.as_array().map(|items| summaries(items)));
                }
                if tx.send(reading).is_err() {
                    break;
                }
                if let Err(mpsc::RecvTimeoutError::Disconnected) =
                    refresh.recv_timeout(Duration::from_secs(4))
                {
                    break;
                }
            }
        });
        Self {
            queue,
            meter,
            reading: Reading::default(),
            updates: Some(rx),
            wake: Some(wake),
        }
    }
    pub fn request_refresh(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.try_send(());
        }
    }
    pub fn latest(&self) -> Option<Reading> {
        self.updates.as_ref()?.try_iter().last()
    }
    pub fn questions(&self) -> impl Iterator<Item = &Question> {
        self.reading.questions.iter().flat_map(|qs| qs.values())
    }
    pub fn question(&self, id: &str) -> Option<&Question> {
        self.reading.questions.as_ref()?.get(id)
    }
}
impl Reading {
    pub(super) fn load(&mut self, report: &usage::Report) {
        self.stale = report.stale;
        self.availability = usage::Availability::read(&report.data);
    }
    pub fn label(&self) -> String {
        if self.stale {
            return "Drawdown old".into();
        }
        format!("Drawdown {:>3}", self.availability.label())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summaries_are_unique_open_and_safe_for_the_picker() {
        let q = json!({"id":"one","question":"**Which** build?","status":"open","asked":"2026-01-01T00:00:00Z"});
        let items = summaries(&[
            q.clone(),
            q,
            json!({"id":"other","status":"answered"}),
            json!({"id":"bad/id","status":"open"}),
        ]);
        assert_eq!(items.len(), 1);
        assert_eq!(items["one"].title, "Which build?");
        assert!(items["one"].asked > 0);
    }
    #[test]
    fn availability_uses_ranked_enabled_accounts_only() {
        let mut report = usage::report(true).unwrap().unwrap();
        let mut r = Reading::default();
        report.data = json!({
            "accounts":[
                {"account":{"id":"a"},"buckets":[{"remaining_percent":0},{"remaining_percent":42}]},
                {"account":{"id":"b"},"buckets":[{"remaining_percent":70}]},
                {"account":{"id":"c","enabled":false}},
                {"account":{"id":"d"}}
            ],
            "routing":{"ranked":[
                {"account_id":"a","usable":false},
                {"account_id":"b","usable":true},
                {"account_id":"b","usable":true},
                {"account_id":"c","usable":true},
                {"account_id":"missing","usable":true}
            ]}
        });
        r.load(&report);
        assert_eq!(r.label(), "Drawdown 1/2");
        report.data["routing"]["ranked"][0]["usable"] = true.into();
        r.load(&report);
        assert_eq!(r.label(), "Drawdown 2/2");
        report.stale = true;
        r.load(&report);
        assert_eq!(r.label(), "Drawdown old");
        report.stale = false;
        report.data = json!({});
        r.load(&report);
        assert_eq!(r.label(), "Drawdown   —");
    }
}
