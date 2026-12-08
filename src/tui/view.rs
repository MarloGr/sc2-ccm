use std::borrow::Cow;

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{App, Installed, Screen};
use crate::campaign::{Campaign, Metadata};

// gitin uses the normal ANSI palette, leaving brackets and faint labels at the default foreground.
const ACCENT: Style = Style::new().fg(Color::Indexed(6));
const TEXT: Style = Style::new().fg(Color::Indexed(7));
const MUTED: Style = Style::new().add_modifier(Modifier::DIM);
const KEY: Style = Style::new().fg(Color::Indexed(3));
const ACTIVE: Style = Style::new().fg(Color::Indexed(2));
const ON_ERROR: Style = Style::new().fg(Color::Indexed(1));
const BLIZZARD: &str = "Blizzard Entertainment";

pub(super) fn draw(frame: &mut Frame, app: &App) {
    let mut area = frame.area();
    let errors: Vec<_> = app
        .last_error
        .iter()
        .flat_map(|message| message.lines())
        .filter(|message| !message.trim().is_empty())
        .map(|message| Line::from(Span::styled(clean(message), ON_ERROR)))
        .collect();
    let width = usize::from(area.width.max(1));
    let error_height = errors
        .iter()
        .map(|line| line.width().div_ceil(width))
        .sum::<usize>()
        .min(3)
        .min(usize::from(area.height.saturating_sub(2))) as u16;
    if error_height > 0 {
        area.height -= error_height;
        frame.render_widget(
            Paragraph::new(errors).wrap(Wrap { trim: true }),
            Rect::new(area.x, area.y + area.height, area.width, error_height),
        );
    }
    if app.show_help {
        draw_help(frame, area);
        return;
    }
    let mut lines = Vec::new();
    match app.screen {
        Screen::Campaigns => campaigns(&mut lines, app, area),
        Screen::Mods => mods(&mut lines, app, area),
    }
    // List rows stay on one line like gitin. Descriptions can wrap.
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
        ("back", "← (h), Esc"),
        ("change game folder", "s"),
        ("delete mod", "d, Del"),
        ("import mod", "i"),
        ("navigation", "↓ ↑ (j, k)"),
        ("open campaign", "→ (l)"),
        ("quit", "q, Q"),
        ("refresh library", "r"),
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

fn menu_title(title: &'static str, app: &App) -> Line<'static> {
    let mut line = Line::from(Span::styled(title, MUTED));
    if app.refresh_flash_until.is_some() {
        line.push_span(Span::styled(" ↻", TEXT));
    }
    line
}

fn campaigns<'a>(lines: &mut Vec<Line<'a>>, app: &'a App, area: Rect) {
    lines.push(menu_title("Campaigns", app));
    let visible = usize::from(area.height.saturating_sub(5)).clamp(1, Campaign::ALL.len());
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
        let mut line = row(
            index == app.campaign,
            Span::styled(format!("{:<4}", campaign.abbreviation()), ACCENT),
        );
        if !comment.is_empty() {
            line.push_span(Span::raw(" "));
            line.push_span(Span::styled(comment, TEXT));
        }
        lines.push(line);
    }
    lines.push(Line::default());
    lines.extend(match &app.active[app.campaign] {
        Some(Installed::Default) => metadata_lines(None, BLIZZARD),
        Some(Installed::Custom { metadata, .. }) => metadata_lines(Some(metadata), ""),
        None => metadata_lines(None, ""),
    });
    lines.push(Line::from(Span::styled(
        format!("{} Mods", app.mods().count()),
        MUTED,
    )));
}

fn mods<'a>(lines: &mut Vec<Line<'a>>, app: &'a App, area: Rect) {
    lines.push(menu_title("Mods", app));
    let visible = usize::from(area.height.saturating_sub(5)).clamp(1, 5);
    let start = app.selection.saturating_sub(visible - 1);
    let installed = &app.active[app.campaign];
    for (index, package) in std::iter::once(None)
        .chain(app.mods().map(Some))
        .enumerate()
        .skip(start)
        .take(visible)
    {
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
        let marker = if active {
            Span::styled("*", ACTIVE)
        } else {
            Span::raw(" ")
        };
        let mut line = row(index == app.selection, marker);
        line.push_span(Span::raw(" "));
        line.push_span(Span::styled(
            clean(package.map_or("Default", |item| item.metadata.title())),
            TEXT,
        ));
        if index == app.selection && app.delete_staged {
            line.spans.insert(0, Span::raw("  "));
            for span in &mut line.spans {
                span.style = ON_ERROR;
            }
        }
        lines.push(line);
    }
    lines.push(Line::default());
    let selected = app.selected_mod();
    lines.extend(metadata_lines(
        selected.map(|package| &package.metadata),
        BLIZZARD,
    ));
    if let Some(package) = selected {
        let description = if app.delete_staged {
            Span::styled("Confirm deletion?", ON_ERROR)
        } else {
            let desc = package.metadata.get("desc").unwrap_or_default();
            Span::styled(clean(desc), TEXT)
        };
        lines.push(Line::from(description));
    }
}

fn metadata_lines<'a>(
    metadata: Option<&'a Metadata>,
    fallback_author: &'a str,
) -> impl Iterator<Item = Line<'a>> {
    let author = metadata.map_or(fallback_author, |info| {
        info.get("author").unwrap_or_default()
    });
    let version = metadata
        .and_then(|info| info.get("version"))
        .filter(|value| !value.is_empty());
    [
        Some(("Author ", author)),
        version.map(|value| ("Version ", value)),
    ]
    .into_iter()
    .flatten()
    .map(|(label, value)| {
        Line::from(vec![
            Span::styled(label, MUTED),
            Span::styled(clean(value), TEXT),
        ])
    })
}

fn row(selected: bool, tag: Span<'static>) -> Line<'static> {
    Line::from(vec![
        if selected {
            Span::styled("> ", ACCENT)
        } else {
            Span::styled("  ", TEXT)
        },
        Span::raw("["),
        tag,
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
