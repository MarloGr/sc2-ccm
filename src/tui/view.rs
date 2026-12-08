use std::borrow::Cow;

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{App, Installed, Screen};
use crate::campaign::Campaign;

// gitin uses the normal ANSI palette, leaving brackets and faint labels at the default foreground.
const ACCENT: Style = Style::new().fg(Color::Indexed(6));
const TEXT: Style = Style::new().fg(Color::Indexed(7));
const MUTED: Style = Style::new().add_modifier(Modifier::DIM);
const KEY: Style = Style::new().fg(Color::Indexed(3));
const ACTIVE: Style = Style::new().fg(Color::Indexed(2));
const ON_ERROR: Style = Style::new().fg(Color::Indexed(1));

pub(super) fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if app.show_help {
        draw_help(frame, area);
        return;
    }
    let mut lines = Vec::new();
    if let Some(input) = &app.path_input {
        lines.push(Line::from(Span::styled("StarCraft II folder", MUTED)));
        lines.push(Line::from(vec![
            Span::styled(clean(input), TEXT),
            Span::styled("█", MUTED),
        ]));
        lines.push(Line::from(Span::styled("Enter  Save    Esc  Back", MUTED)));
    } else {
        match app.screen {
            Screen::Campaigns => campaigns(&mut lines, app, area),
            Screen::Mods => mods(&mut lines, app, area),
        }
    }
    for (message, style) in [(&app.notice, TEXT), (&app.library_issue, ON_ERROR)] {
        if !message.trim().is_empty() {
            lines.push(Line::default());
            lines.extend(
                message
                    .trim()
                    .lines()
                    .map(|line| Line::from(Span::styled(clean(line), style))),
            );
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

fn draw_help(frame: &mut Frame, area: Rect) {
    let mut lines: Vec<_> = [
        ("back", "←, Esc"),
        ("change game folder", "s"),
        ("delete mod", "d, Del"),
        ("navigation", "↓ ↑ (j, k)"),
        ("open campaign", "→ (l)"),
        ("quit", "q, Q"),
        ("reload library", "r"),
        ("select", "Enter, Space"),
    ]
    .into_iter()
    .map(|(action, keys)| {
        Line::from(vec![
            Span::styled(format!("{action}: "), MUTED),
            Span::styled(keys, KEY),
        ])
    })
    .collect();
    lines.truncate(usize::from(area.height.saturating_sub(2)));
    if area.height > 1 {
        lines.push(Line::default());
    }
    lines.push(Line::from(Span::styled("press any key to return.", MUTED)));
    frame.render_widget(Paragraph::new(lines), area);
}

fn campaigns<'a>(lines: &mut Vec<Line<'a>>, app: &'a App, area: Rect) {
    lines.push(Line::from(Span::styled("Campaigns", MUTED)));
    let visible = usize::from(area.height.saturating_sub(4)).clamp(1, Campaign::ALL.len());
    let start = app.campaign.saturating_sub(visible - 1);
    let width = Campaign::ALL
        .iter()
        .map(|campaign| campaign.name().len())
        .max()
        .unwrap_or_default();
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
        let mut line = row(
            index == app.campaign,
            format!("{:<width$}", campaign.name()),
        );
        if !comment.is_empty() {
            line.push_span(Span::raw(" "));
            line.push_span(Span::styled(comment, TEXT));
        }
        lines.push(line);
    }
    let author = match &app.active[app.campaign] {
        Some(Installed::Default) => "Blizzard Entertainment",
        Some(Installed::Custom { metadata, .. }) => metadata.get("author").unwrap_or_default(),
        None => "",
    };
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled("Author ", MUTED),
        Span::styled(clean(author), TEXT),
    ]));
    lines.push(Line::from(Span::styled(
        format!("{} Mods", app.mods().count()),
        MUTED,
    )));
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
        line.push_span(Span::styled(
            clean(package.map_or("Default", |item| item.metadata.title())),
            TEXT,
        ));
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
        if index == app.selection && app.delete_staged {
            line.spans.insert(0, Span::raw("  "));
            for span in &mut line.spans {
                span.style = ON_ERROR;
            }
        }
        lines.push(line);
    }
    lines.push(Line::default());
    if let Some(package) = app.selected_mod() {
        let version = package.metadata.get("version").unwrap_or_default();
        lines.push(Line::from(Span::styled(clean(version), MUTED)));
        let description = if app.delete_staged {
            Span::styled("Confirm deletion?", ON_ERROR)
        } else {
            let desc = package.metadata.get("desc").unwrap_or_default();
            Span::styled(clean(desc), TEXT)
        };
        lines.push(Line::from(description));
    }
}

fn row(selected: bool, tag: impl Into<Cow<'static, str>>) -> Line<'static> {
    Line::from(vec![
        if selected {
            Span::styled("> ", ACCENT)
        } else {
            Span::styled("  ", TEXT)
        },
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
