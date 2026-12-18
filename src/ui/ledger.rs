//! Time-window drilldowns over a client-side usage ledger.
use super::*;
use rusqlite::{Connection, OpenFlags};

fn rollup(db: &Connection, days: u32, session: bool) -> Result<Vec<Entry>> {
    let key = if session {
        "t.root_id,t.session_id,t.folder_id"
    } else {
        "t.folder_id"
    };
    let sql=format!("SELECT coalesce(f.project,'Other'),coalesce(f.path,''),{},group_concat(distinct r.provider),
 count(*), sum(t.input),sum(t.output),sum(t.cache_read),sum(t.cache_write),sum(t.reasoning),
 min(t.ts),max(t.ts),group_concat(distinct m.name),sum(t.cost),count(t.cost)
 FROM turns t LEFT JOIN folders f ON f.id=t.folder_id LEFT JOIN roots r ON r.id=t.root_id
 LEFT JOIN sessions s ON s.id=t.session_id LEFT JOIN models m ON m.id=t.model_id
 WHERE t.ts>=?1 GROUP BY {key} ORDER BY sum(t.input+t.output+t.cache_read+t.cache_write) DESC LIMIT 500",
 if session{"coalesce(s.name,'')"}else{"''"});
    let mut statement = db.prepare(&sql)?;
    let cutoff = (Utc::now() - chrono::Duration::days(days as i64)).timestamp_micros();
    let mut rows = statement.query([cutoff])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let s = |i: usize| {
            row.get::<_, Option<String>>(i)
                .map(|v| v.unwrap_or_default())
        };
        let n = |i: usize| row.get::<_, Option<i64>>(i).map(|v| v.unwrap_or_default());
        let (project, path, id, tools) = (s(0)?, s(1)?, s(2)?, s(3)?);
        let sum = n(5)? + n(6)? + n(7)? + n(8)?;
        let mut e = Entry::new(
            &format!("{path}/{tools}/{id}"),
            &project,
            &format!("{} tokens   ·   {tools}", num(&json!(sum))),
        );
        e.row(&path, DIM);
        if session {
            e.row(&id, SOFT)
        }
        e.row(&s(12)?, MINT);
        for (i, name) in [
            "Turns",
            "Input",
            "Output",
            "Cache read",
            "Cache write",
            "Reasoning",
        ]
        .iter()
        .enumerate()
        {
            e.row(&format!("{name:<20}  {}", n(i + 4)?), TEXT)
        }
        for (i, title) in [(10, "First"), (11, "Last")] {
            if let Some(t) = DateTime::from_timestamp_micros(n(i)?) {
                e.row(&format!("{title:<20}  {}", date(&t.to_rfc3339())), SOFT)
            }
        }
        if let Some(cost) = row.get::<_, Option<f64>>(13)? {
            e.row(
                &format!(
                    "Reported cost   {}   ({} of {} turns)",
                    money(&json!(cost)),
                    n(14)?,
                    n(4)?
                ),
                SOFT,
            )
        }
        out.push(e)
    }
    Ok(out)
}
pub(super) fn drill(days: u32) -> Result<(Vec<Entry>, Vec<Entry>)> {
    ensure!((1..=3650).contains(&days), "Choose 1 to 3650 days");
    let file = path()
        .context("Configure a report first")?
        .with_file_name("ledger.db");
    let db = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(250))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN")?;
    Ok((rollup(&db, days, false)?, rollup(&db, days, true)?))
}
