use std::{borrow::Cow, time::SystemTime};

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{App, Installed, Screen};
use crate::campaign::Campaign;

const ACCENT: Style = Style::new().fg(Color::Cyan);
const MUTED: Style = Style::new().add_modifier(Modifier::DIM);
const ACTIVE: Style = Style::new().fg(Color::Green);

pub(super) fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let mut lines = Vec::new();
    if let Some(input) = &app.path_input {
        lines.push(Line::from(Span::styled("StarCraft II folder", MUTED)));
        lines.push(Line::from(format!("{}█", clean(input))));
        lines.push(Line::from(Span::styled("Enter  Save    Esc  Back", MUTED)));
    } else {
        match app.screen {
            Screen::Campaigns => campaigns(&mut lines, app, area),
            Screen::Mods => mods(&mut lines, app, area),
        }
    }
    for message in [&app.notice, &app.library_issue] {
        if !message.trim().is_empty() {
            lines.push(Line::default());
            lines.extend(message.trim().lines().map(|line| Line::from(clean(line))));
        }
    }

    // List rows stay on one line like gitin. Descriptions and notices can wrap.
    let list_len = lines
        .iter()
        .position(|line| line.spans.is_empty())
        .unwrap_or(lines.len());
    let details = lines.split_off(list_len);
    let list_height = (list_len as u16).min(area.height);
    frame.render_widget(
        Paragraph::new(lines),
        Rect::new(area.x, area.y, area.width, list_height),
    );
    frame.render_widget(
        Paragraph::new(details).wrap(Wrap { trim: true }),
        Rect::new(
            area.x,
            area.y + list_height,
            area.width,
            area.height - list_height,
        ),
    );
}

fn campaigns<'a>(lines: &mut Vec<Line<'a>>, app: &'a App, area: Rect) {
    lines.push(Line::from(Span::styled("Campaigns", MUTED)));
    let visible = usize::from(area.height.saturating_sub(4)).clamp(1, Campaign::ALL.len());
    let start = app.campaign.saturating_sub(visible - 1);
    for (index, campaign) in Campaign::ALL
        .into_iter()
        .enumerate()
        .skip(start)
        .take(visible)
    {
        let comment = match &app.active[index] {
            Some(Installed::Custom { metadata, .. }) => {
                let title = clean(metadata.title());
                match metadata
                    .get("version")
                    .filter(|version| !version.is_empty())
                {
                    Some(version) => Cow::Owned(format!("{title} {}", clean(version))),
                    None => title,
                }
            }
            _ => Cow::Borrowed(""),
        };
        let mut line = row(index == app.campaign, campaign.name());
        if !comment.is_empty() {
            line.push_span(Span::raw(" "));
            line.push_span(Span::raw(comment));
        }
        lines.push(line);
    }
    let (author, added_at) = match &app.active[app.campaign] {
        Some(Installed::Default) => ("Blizzard Entertainment", None),
        Some(Installed::Custom {
            metadata, added_at, ..
        }) => (metadata.get("author").unwrap_or_default(), *added_at),
        None => ("", None),
    };
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled("Author ", MUTED),
        Span::raw(clean(author)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("When   ", MUTED),
        Span::raw(added_at.map(age).unwrap_or_default()),
    ]));
}

fn mods<'a>(lines: &mut Vec<Line<'a>>, app: &'a App, area: Rect) {
    lines.push(Line::from(Span::styled("Mods", MUTED)));
    let visible = usize::from(area.height.saturating_sub(4)).clamp(1, 5);
    let start = app.selection.saturating_sub(visible - 1);
    let marker = app.campaign().marker();
    let installed = &app.active[app.campaign];
    for (index, package) in std::iter::once(None)
        .chain(app.mods().map(Some))
        .enumerate()
        .skip(start)
        .take(visible)
    {
        let mut line = row(index == app.selection, marker);
        line.push_span(Span::raw(" "));
        line.push_span(Span::raw(clean(
            package.map_or("Default", |item| item.metadata.title()),
        )));
        let active = match (package, installed) {
            (None, Some(Installed::Default)) => true,
            (
                Some(item),
                Some(Installed::Custom {
                    package: Some(path),
                    ..
                }),
            ) => item.path == *path,
            _ => false,
        };
        if active {
            line.push_span(Span::styled(" *", ACTIVE));
        }
        lines.push(line);
    }
    lines.push(Line::default());
    if let Some(package) = app.selected_mod() {
        let version = package.metadata.get("version").unwrap_or_default();
        let desc = package.metadata.get("desc").unwrap_or_default();
        lines.push(Line::from(Span::styled(clean(version), MUTED)));
        lines.push(Line::from(clean(desc)));
    }
}

fn row(selected: bool, tag: &'static str) -> Line<'static> {
    Line::from(vec![
        Span::styled(if selected { "> " } else { "  " }, ACCENT),
        Span::raw("["),
        Span::styled(tag, ACCENT),
        Span::raw("]"),
    ])
}

fn clean(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_control) {
        Cow::Owned(text.chars().filter(|ch| !ch.is_control()).collect())
    } else {
        Cow::Borrowed(text)
    }
}

fn age(added_at: SystemTime) -> String {
    let seconds = added_at.elapsed().unwrap_or_default().as_secs();
    for (unit, length) in [("day", 86_400), ("hour", 3600), ("minute", 60)] {
        let count = seconds / length;
        if count > 0 {
            let suffix = if count == 1 { "" } else { "s" };
            return format!("{count} {unit}{suffix} ago");
        }
    }
    "less than a minute ago".into()
}
