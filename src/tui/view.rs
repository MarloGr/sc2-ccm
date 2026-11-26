use std::path::Path;

use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, List, ListState, Paragraph, Wrap},
};

use crate::campaign::{Campaign, Metadata};

use super::{
    App, Focus, Overlay,
    browser::{Browser, Purpose},
};

const CYAN: Color = Color::LightCyan;
const BLUE: Color = Color::LightBlue;
const MUTED: Color = Color::DarkGray;
const HIGHLIGHT: Style = Style::new()
    .fg(Color::Black)
    .bg(CYAN)
    .add_modifier(Modifier::BOLD);
const INACTIVE: Style = Style::new().fg(CYAN).add_modifier(Modifier::BOLD);

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if area.height < 6 || area.width < 25 {
        frame.render_widget(Paragraph::new("Enlarge the terminal"), area);
        return;
    }
    let [header, main, status, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    let mut top = vec![Span::styled(" sc2ccm ", HIGHLIGHT)];
    if let Some(browser) = &app.browser {
        top.push(Span::styled(
            if browser.purpose == Purpose::Import {
                "  Import  "
            } else {
                "  SC2 installation  "
            },
            Style::new().fg(CYAN),
        ));
        top.push(Span::styled(
            path_label(&browser.cwd),
            Style::new().fg(BLUE),
        ));
        draw_browser(frame, main, browser);
    } else {
        let root = app
            .install
            .as_deref()
            .map(path_label)
            .unwrap_or_else(|| "Select an installation with s".to_owned());
        top.push(Span::styled(format!("  {root}"), Style::new().fg(BLUE)));
        draw_library(frame, main, app);
    }
    frame.render_widget(Paragraph::new(Line::from(top)), header);

    let status_text = if app.job.is_some() {
        app.status.clone()
    } else if let Some(browser) = &app.browser {
        let marked = if browser.purpose == Purpose::Import {
            format!(" · {} marked", browser.marked.len())
        } else {
            String::new()
        };
        format!(
            "{}/{}{}  {}",
            browser.current().map_or(0, |_| browser.selected + 1),
            browser.paths.len(),
            marked,
            clean(&app.status)
        )
    } else {
        let issues = if app.issues.is_empty() {
            String::new()
        } else {
            format!(" · ! {} library issues", app.issues.len())
        };
        let filter = if app.filter.is_empty() {
            String::new()
        } else {
            format!(" · filter {}", clean(&app.filter))
        };
        format!(
            "{} · {} packages{filter}{issues}  {}",
            app.campaign().name(),
            app.filtered().count(),
            clean(&app.status)
        )
    };
    frame.render_widget(
        Paragraph::new(format!(" {status_text}")).style(Style::new().fg(Color::Black).bg(BLUE)),
        status,
    );

    let hints: &[(&str, &str)] = match app.browser.as_ref().map(|browser| browser.purpose) {
        Some(Purpose::Import) => &[
            ("i", "import"),
            ("Space", "mark"),
            ("I", "this folder"),
            (":", "path"),
            ("Esc", "back"),
            ("?", "keys"),
        ],
        Some(Purpose::Install) => &[
            ("i", "use this folder"),
            ("Tab", "discovered"),
            (":", "path"),
            ("Esc", "back"),
            ("?", "keys"),
        ],
        None => &[
            ("i", "import"),
            ("Enter", "activate"),
            ("/", "filter"),
            ("d", "remove"),
            ("p", "preview"),
            ("s", "setup"),
            ("?", "keys"),
            ("q", "quit"),
        ],
    };
    let footer = hints
        .iter()
        .flat_map(|(key, label)| {
            [
                Span::styled(
                    format!(" {key}"),
                    Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!(" {label}  ")),
            ]
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(Line::from(footer)), keys);

    if let Some(overlay) = &app.overlay {
        draw_overlay(
            frame,
            area,
            overlay,
            app.browser.as_ref().map(|browser| browser.purpose),
            &app.status,
        );
    }
}

fn panes(area: Rect, show_left: bool) -> (Option<Rect>, Rect, Option<Rect>) {
    if area.width >= 92 {
        let [left, center, right] = Layout::horizontal([
            Constraint::Ratio(2, 8),
            Constraint::Ratio(3, 8),
            Constraint::Ratio(3, 8),
        ])
        .areas(area);
        (Some(left), center, Some(right))
    } else if area.width >= 60 {
        if show_left {
            let [left, center] =
                Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)])
                    .areas(area);
            (Some(left), center, None)
        } else {
            let [center, right] =
                Layout::horizontal([Constraint::Percentage(49), Constraint::Percentage(51)])
                    .areas(area);
            (None, center, Some(right))
        }
    } else {
        (None, area, None)
    }
}

fn column(title: &str, selected: bool, divided: bool) -> Block<'_> {
    let title_style = if selected {
        Style::new().fg(CYAN).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(MUTED)
    };
    let borders = if divided {
        Borders::TOP | Borders::LEFT
    } else {
        Borders::TOP
    };
    Block::new()
        .borders(borders)
        .border_style(Style::new().fg(MUTED))
        .title(Span::styled(format!(" {title} "), title_style))
}

fn list(
    frame: &mut Frame,
    area: Rect,
    block: Block<'_>,
    lines: Vec<Line<'_>>,
    selected: Option<usize>,
    focused: bool,
) {
    let height = usize::from(block.inner(area).height).max(1);
    let start = selected.map_or(0, |index| index.saturating_sub(height - 1));
    let mut state = ListState::default()
        .with_selected(selected)
        .with_offset(start);
    let list =
        List::new(lines)
            .block(block)
            .highlight_style(if focused { HIGHLIGHT } else { INACTIVE });
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_library(frame: &mut Frame, area: Rect, app: &App) {
    let campaigns_focused = app.focus == Focus::Campaigns;
    let (left, center, right) = panes(area, campaigns_focused);
    if let Some(left) = left.or_else(|| (area.width < 60 && campaigns_focused).then_some(center)) {
        let rows = Campaign::ALL
            .into_iter()
            .enumerate()
            .map(|(index, campaign)| {
                let active = app.active_title(index);
                Line::from(vec![
                    Span::raw(format!(" {} ", campaign.name())),
                    Span::styled(
                        if active.is_empty() {
                            String::new()
                        } else {
                            format!("· {}", clean(active))
                        },
                        Style::new().fg(MUTED),
                    ),
                ])
            })
            .collect();
        list(
            frame,
            left,
            column("Campaigns", campaigns_focused, false),
            rows,
            Some(app.campaign),
            campaigns_focused,
        );
        if area.width < 60 {
            return;
        }
    }

    let mut rows = vec![Line::styled("  Default", Style::new().fg(BLUE))];
    rows.extend(app.filtered().map(|package| {
        let version = package
            .metadata
            .get("version")
            .filter(|version| !version.is_empty());
        let title = clean(package.metadata.title());
        Line::from(vec![
            Span::raw(format!("  {title}")),
            Span::styled(
                version.map_or_else(String::new, |version| format!("  {}", clean(version))),
                Style::new().fg(MUTED),
            ),
        ])
    }));
    list(
        frame,
        center,
        column("Library", !campaigns_focused, left.is_some()),
        rows,
        Some(app.selection),
        !campaigns_focused,
    );

    if let Some(right) = right {
        let mut lines = vec![
            Line::styled(
                "Active campaign",
                Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
            Line::raw(clean(app.active_title(app.campaign))),
            Line::from(""),
        ];
        if let Some(package) = app.selected() {
            lines.push(Line::styled(
                clean(package.metadata.title()),
                Style::new().fg(BLUE).add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::styled(
                path_label(&package.path),
                Style::new().fg(MUTED),
            ));
            lines.push(Line::from(""));
            append_metadata(&mut lines, &package.metadata);
        } else if let Some(info) = &app.active[app.campaign] {
            match info {
                Ok(info) => append_metadata(&mut lines, info),
                Err(error) => lines.push(Line::raw(clean(&format!("{error:#}")))),
            }
        }
        frame.render_widget(
            Paragraph::new(Text::from(lines))
                .block(column("Preview", false, true))
                .wrap(Wrap { trim: false })
                .scroll((app.preview_scroll, 0)),
            right,
        );
    }
}

fn append_metadata(lines: &mut Vec<Line<'static>>, metadata: &Metadata) {
    for (key, value) in metadata.fields() {
        match key.as_str() {
            "title" => (),
            "desc" | "description" => {
                lines.push(Line::from(""));
                lines.push(Line::raw(clean(value)));
            }
            key => lines.push(Line::from(vec![
                Span::styled(format!("{}  ", clean(key)), Style::new().fg(CYAN)),
                Span::raw(clean(value)),
            ])),
        }
    }
}

fn draw_browser(frame: &mut Frame, area: Rect, browser: &Browser) {
    let (left, center, right) = panes(area, false);
    if let Some(left) = left {
        let parent_title = browser.cwd.parent().map_or_else(|| "/".to_owned(), label);
        let index = browser.parent.iter().position(|path| *path == browser.cwd);
        let parent_rows = browser
            .parent
            .iter()
            .map(|path| file_line(path, false))
            .collect();
        list(
            frame,
            left,
            column(&parent_title, false, false),
            parent_rows,
            index,
            false,
        );
    }
    let rows = browser
        .paths
        .iter()
        .map(|path| file_line(path, browser.marked.contains(path)))
        .collect();
    list(
        frame,
        center,
        column(&label(&browser.cwd), true, left.is_some()),
        rows,
        browser.current().map(|_| browser.selected),
        true,
    );

    if let Some(right) = right {
        let block = column("Preview", false, true);
        if let Some(path) = browser.current() {
            if path.is_dir() {
                let rows = browser
                    .preview
                    .iter()
                    .map(|path| file_line(path, false))
                    .collect();
                list(frame, right, block, rows, None, false);
            } else {
                let mut lines = vec![Line::styled(
                    label(path),
                    Style::new().fg(Color::LightYellow),
                )];
                if let Ok(info) = path.metadata() {
                    lines.push(Line::raw(format!(
                        "{:.1} MiB",
                        info.len() as f64 / 1_048_576.0
                    )));
                }
                frame.render_widget(Paragraph::new(lines).block(block), right);
            }
        } else {
            frame.render_widget(Paragraph::new("No matching entries").block(block), right);
        }
    }
}

fn file_line(path: &Path, marked: bool) -> Line<'static> {
    let icon = if marked { "● " } else { "  " };
    let mut name = label(path);
    let style = if path.is_dir() {
        name.push('/');
        Style::new().fg(BLUE)
    } else if crate::files::has_ext(path, "zip") {
        Style::new().fg(Color::LightYellow)
    } else {
        Style::default()
    };
    Line::styled(format!("{icon}{name}"), style)
}

fn draw_overlay(
    frame: &mut Frame,
    area: Rect,
    overlay: &Overlay,
    browser: Option<Purpose>,
    status: &str,
) {
    let scroll = match overlay {
        Overlay::Message { scroll, .. } => *scroll,
        _ => 0,
    };
    let (title, message) = match overlay {
        Overlay::Help => ("Keys", help(browser).to_owned()),
        Overlay::Message { text: message, .. } => (
            "Details",
            format!(
                "{}\n\nEsc close",
                message.lines().map(clean).collect::<Vec<_>>().join("\n")
            ),
        ),
        Overlay::Confirm(prompt, _) => (
            "Confirm",
            format!(
                "{}\n\nEnter / y   confirm     Esc / n   cancel",
                prompt.lines().map(clean).collect::<Vec<_>>().join("\n")
            ),
        ),
        Overlay::Path(text) => (
            "Go to path",
            format!(
                "{}▏\n\nEnter   open     Esc   cancel\n{}",
                clean(text),
                clean(status)
            ),
        ),
        Overlay::Filter(text) => (
            "Filter by title or folder",
            format!("{}▏\n\nEnter   filter     Esc   cancel", clean(text)),
        ),
    };

    let width = area.width.saturating_sub(4).min(74);
    let columns = usize::from(width.saturating_sub(4).max(1));
    let lines = message
        .lines()
        .map(|line| line.chars().count().max(1).div_ceil(columns))
        .sum::<usize>();
    let height = u16::try_from(lines.saturating_add(4))
        .unwrap_or(u16::MAX)
        .min(area.height - 2);
    let [horizontal] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(area);
    let [popup] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(horizontal);
    let block = Block::bordered()
        .border_style(Style::new().fg(CYAN))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
        ))
        .padding(ratatui::widgets::Padding::horizontal(1));
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(message)
            .block(block)
            .wrap(Wrap { trim: false })
            .scroll((
                scroll.min(
                    u16::try_from(lines.saturating_sub(usize::from(height.saturating_sub(2))))
                        .unwrap_or(u16::MAX),
                ),
                0,
            )),
        popup,
    );
}

fn help(browser: Option<Purpose>) -> &'static str {
    match browser {
        Some(Purpose::Import) => {
            "j / k      move down / up\nh / l      go up / open folder\nEnter      open folder or import a ZIP\nSpace      mark or unmark a ZIP or folder\ni / I      import selection / current folder\n:          open a path\n. / ~      hidden entries / home\nEsc        return to library"
        }
        Some(Purpose::Install) => {
            "j / k      move down / up\nh / l      go up / open folder\ni          select the folder containing StarCraft II.exe\nTab        cycle discovered installations\n:          open a path\n. / ~      hidden entries / home\nEsc        return to library"
        }
        None => {
            "j / k      move down / up\nh / l      focus campaigns / library\ng / G      first / last row\np          open metadata preview\nPgUp/Down  scroll preview\nEnter      focus library or activate selection\ni / d      import / remove package\n/          filter packages (Esc clears)\ns / r      select installation / refresh\n!          show library issues\nq          quit"
        }
    }
}

fn label(path: &Path) -> String {
    clean(
        &path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy(),
    )
}

fn path_label(path: &Path) -> String {
    clean(&path.to_string_lossy())
}

fn clean(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { '�' } else { ch })
        .collect()
}
