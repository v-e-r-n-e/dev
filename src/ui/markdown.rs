//! Markdown is untrusted question data. Never execute raw HTML, escapes,
//! remote images or link targets supplied by an agent.
use super::*;
use pulldown_cmark::{Event as E, Options, Parser, Tag, TagEnd};
fn parser(s: &str) -> Parser<'_> {
    Parser::new_ext(
        s,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES,
    )
}
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    for ev in parser(s) {
        match ev {
            E::Text(t) | E::Code(t) => out.push_str(&t),
            E::SoftBreak
            | E::HardBreak
            | E::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => out.push(' '),
            _ => {}
        }
    }
    clean(&out)
}
pub fn summary(s: &str) -> String {
    let text = plain(s);
    let ask = text
        .split_inclusive('?')
        .find(|v| v.ends_with('?'))
        .unwrap_or(&text);
    let ask = ask.rsplit_once(". ").map_or(ask, |(_, q)| q).trim();
    let clipped = ask.chars().take(78).collect::<String>();
    if clipped == ask {
        return clipped;
    }
    let base = clipped
        .rsplit_once(' ')
        .filter(|(v, _)| v.chars().count() > 48)
        .map_or(clipped.as_str(), |(v, _)| v);
    format!("{base}…")
}
pub fn rich(s: &str) -> Vec<Line<'static>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut levels = vec![Style::new().fg(TEXT)];
    let mut lists = Vec::<Option<u64>>::new();
    let mut table = false;
    fn flush(rows: &mut Vec<Line<'static>>, line: &mut Vec<Span<'static>>) {
        if !line.is_empty() {
            rows.push(Line::from(std::mem::take(line)))
        }
    }
    for ev in parser(s) {
        let style = *levels.last().unwrap();
        match ev {
            E::Start(tag) => {
                let st = match tag {
                    Tag::Heading { .. } => style.fg(MINT).bold(),
                    Tag::Strong => style.bold().fg(FG),
                    Tag::Emphasis => style.italic(),
                    Tag::Strikethrough => style.crossed_out(),
                    Tag::Link { .. } => style.fg(MINT).underlined(),
                    Tag::CodeBlock(_) => style.bg(PANEL).fg(GOLD),
                    Tag::BlockQuote(_) => {
                        row.push(Span::styled("▎ ", MINT));
                        style.fg(SOFT)
                    }
                    Tag::List(start) => {
                        flush(&mut rows, &mut row);
                        lists.push(start);
                        style
                    }
                    Tag::Item => {
                        flush(&mut rows, &mut row);
                        let marker = if let Some(Some(i)) = lists.last_mut() {
                            let marker = format!("{i}. ");
                            *i += 1;
                            marker
                        } else {
                            "• ".into()
                        };
                        row.push(Span::styled(
                            format!("{}{marker}", "  ".repeat(lists.len().saturating_sub(1))),
                            MINT,
                        ));
                        style
                    }
                    Tag::Table(_) => {
                        table = true;
                        style
                    }
                    Tag::TableHead => style.fg(MINT).bold(),
                    Tag::TableCell => {
                        if !row.is_empty() {
                            row.push(Span::styled("   │   ", FAINT))
                        }
                        style
                    }
                    _ => style,
                };
                levels.push(st);
            }
            E::End(tag) => {
                levels.pop();
                match tag {
                    TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock => {
                        flush(&mut rows, &mut row);
                        if lists.is_empty() && !table {
                            rows.push(Line::default());
                        }
                    }
                    TagEnd::Item | TagEnd::TableRow | TagEnd::TableHead => {
                        flush(&mut rows, &mut row)
                    }
                    TagEnd::Table => {
                        table = false;
                        rows.push(Line::default());
                    }
                    TagEnd::List(_) => {
                        lists.pop();
                        if lists.is_empty() {
                            rows.push(Line::default());
                        }
                    }
                    _ => {}
                }
            }
            E::Text(v) => {
                for (i, part) in v.split('\n').enumerate() {
                    if i > 0 {
                        flush(&mut rows, &mut row)
                    }
                    if !part.is_empty() {
                        row.push(Span::styled(clean_line(&part.replace('\t', "    ")), style));
                    }
                }
            }
            E::Code(c) => row.push(Span::styled(
                format!(" {} ", clean_line(&c)),
                style.bg(PANEL).fg(GOLD),
            )),
            E::SoftBreak => row.push(Span::raw(" ")),
            E::HardBreak => flush(&mut rows, &mut row),
            E::Rule => rows.push(Line::styled("────────────", RULE)),
            E::TaskListMarker(done) => row.push(Span::styled(if done { "☑ " } else { "☐ " }, MINT)),
            _ => {}
        }
    }
    flush(&mut rows, &mut row);
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headlines_are_short_and_details_are_styled() {
        assert_eq!(
            summary("Background. **Use** `png`? Extra notes."),
            "Use png?"
        );
        assert!(summary(&"界".repeat(200)).chars().count() <= 79);
        let r = rich(
            "**Bold** and `code`\n\n- first\n- second\n\n```rs\n  let i = 1;\n```\n\n<img src=x>",
        );
        assert!(r[0].spans[0].style.add_modifier.contains(Modifier::BOLD));
        let all = r
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(all.contains("• first") && all.contains("  let i = 1;") && !all.contains("src=x"));
    }
}
