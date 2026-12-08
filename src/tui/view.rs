use std::path::Path;

use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListState, Paragraph, Wrap},
};

use crate::{campaign::Campaign, manager::Active};

use super::{
    App, Overlay,
    browser::{Browser, Purpose},
};

const CYAN: Color = Color::LightCyan;
const BLUE: Color = Color::LightBlue;
const MUTED: Color = Color::DarkGray;
const OPEN_CAMPAIGN_WIDTH: u16 = 24;
const FOCUSED_CAMPAIGN_WIDTH: u16 = 32;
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
    } else {
        let root = app
            .install
            .as_deref()
            .map(path_label)
            .unwrap_or_else(|| "Select an installation with s".to_owned());
        top.push(Span::styled(format!("  {root}"), Style::new().fg(BLUE)));
    }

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
            app.packages_for(app.campaign()).count(),
            clean(&app.status)
        )
    };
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
            ("h/l", "campaign"),
            ("j/k", "mod"),
            ("i", "import"),
            ("Enter", "activate"),
            ("/", "filter"),
            ("d", "remove"),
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
    let wrap = Wrap { trim: true };
    let heading = Paragraph::new(Line::from(top)).wrap(wrap);
    let status_bar = Paragraph::new(format!(" {status_text}"))
        .style(Style::new().fg(Color::Black).bg(BLUE))
        .wrap(wrap);
    let key_bar = Paragraph::new(Line::from(footer)).wrap(wrap);
    let chrome_height = |bar: &Paragraph<'_>| {
        bar.line_count(area.width)
            .min(usize::from((area.height / 6).max(1))) as u16
    };
    let [header, main, status, keys] = Layout::vertical([
        Constraint::Length(chrome_height(&heading)),
        Constraint::Min(1),
        Constraint::Length(chrome_height(&status_bar)),
        Constraint::Length(chrome_height(&key_bar)),
    ])
    .areas(area);
    frame.render_widget(heading, header);
    frame.render_widget(status_bar, status);
    frame.render_widget(key_bar, keys);
    if let Some(browser) = &app.browser {
        draw_browser(frame, main, browser);
    } else {
        draw_library(frame, main, app);
    }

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

fn browser_panes(area: Rect) -> (Option<Rect>, Rect, Option<Rect>) {
    if area.width >= 92 {
        let [left, center, right] = Layout::horizontal([
            Constraint::Ratio(2, 8),
            Constraint::Ratio(3, 8),
            Constraint::Ratio(3, 8),
        ])
        .areas(area);
        (Some(left), center, Some(right))
    } else if area.width >= 60 {
        let [center, right] =
            Layout::horizontal([Constraint::Percentage(49), Constraint::Percentage(51)])
                .areas(area);
        (None, center, Some(right))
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

fn campaign_widths(width: u16, selected: usize) -> [u16; 4] {
    let collapsed = (width / 7 + 1).clamp(5, 13);
    let mut widths = [collapsed; 4];
    widths[selected] += width - 4 * collapsed;

    // Give the selected campaign room before expanding its nearest neighbors.
    let mut neighbors = [0_usize, 1, 2, 3];
    neighbors.sort_by_key(|index| index.abs_diff(selected));
    for index in neighbors.into_iter().skip(1) {
        let cost = OPEN_CAMPAIGN_WIDTH - collapsed;
        if widths[selected] < FOCUSED_CAMPAIGN_WIDTH + cost {
            break;
        }
        widths[selected] -= cost;
        widths[index] = OPEN_CAMPAIGN_WIDTH;
    }
    if widths.iter().all(|&width| width >= OPEN_CAMPAIGN_WIDTH) {
        // Distribute extra room once all four libraries are visible.
        let extra = (widths[selected] - FOCUSED_CAMPAIGN_WIDTH) / 4;
        widths = widths.map(|width| width + extra);
        widths[selected] -= 4 * extra;
    }
    widths
}

fn draw_library(frame: &mut Frame, area: Rect, app: &App) {
    let widths = campaign_widths(area.width, app.campaign);
    let columns = Layout::horizontal(widths.map(Constraint::Length)).areas::<4>(area);
    for (index, (campaign, column)) in Campaign::ALL.into_iter().zip(columns).enumerate() {
        let borders = if index == 0 {
            Borders::NONE
        } else {
            Borders::LEFT
        };
        let block = Block::new()
            .borders(borders)
            .border_style(Style::new().fg(MUTED))
            .padding(ratatui::widgets::Padding::horizontal(1));
        let inner = block.inner(column);
        frame.render_widget(block, column);

        let focused = index == app.campaign;
        let expanded = focused || widths[index] >= OPEN_CAMPAIGN_WIDTH;
        let heading = Paragraph::new(campaign.name())
            .style(if focused { HIGHLIGHT } else { INACTIVE })
            .wrap(Wrap { trim: true });
        let header_height = heading.line_count(inner.width) as u16;
        let [header, body] = Layout::vertical([
            Constraint::Length(header_height.min(inner.height)),
            Constraint::Min(0),
        ])
        .areas(inner);
        frame.render_widget(heading, header);

        if expanded && body.height > 0 {
            let active = &app.active[index];
            let mut rows = vec![("Default", matches!(active, Some(Active::Default)))];
            rows.extend(app.packages_for(campaign).map(|package| {
                let applied =
                    matches!(active, Some(Active::Package(path)) if *path == package.path);
                (package.metadata.title(), applied)
            }));
            draw_mods(frame, body, &rows, focused.then_some(app.selection));
        }
    }
}

fn draw_mods(frame: &mut Frame, area: Rect, rows: &[(&str, bool)], selection: Option<usize>) {
    let wrap = Wrap { trim: true };
    let mut remaining = usize::from(area.height);
    let mut start = selection.unwrap_or(0);
    // Keep the selected entry in view even when the entries above it wrap.
    if selection.is_some() {
        for (index, (title, active)) in rows[..=start].iter().enumerate().rev() {
            let row = mod_row(title, *active, false);
            let height = Paragraph::new(row).wrap(wrap).line_count(area.width);
            if height > remaining {
                break;
            }
            start = index;
            remaining -= height;
        }
    }
    let lines: Vec<_> = rows
        .iter()
        .enumerate()
        .skip(start)
        .take(usize::from(area.height))
        .map(|(index, (title, applied))| mod_row(title, *applied, selection == Some(index)))
        .collect();
    frame.render_widget(Paragraph::new(lines).wrap(wrap), area);
}

fn mod_row(title: &str, applied: bool, selected: bool) -> Line<'static> {
    let mut title = clean(title);
    if applied {
        title.push_str(" *");
    }
    let mut style = Style::new();
    if selected {
        style = style
            .bg(Color::Indexed(236))
            .add_modifier(Modifier::BOLD)
            .fg(CYAN);
    }
    if applied {
        style = style.fg(Color::LightGreen);
    }
    Line::styled(title, style)
}

fn draw_browser(frame: &mut Frame, area: Rect, browser: &Browser) {
    let (left, center, right) = browser_panes(area);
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
            "j / k      move down / up\nh / l      previous / next campaign\nTab        cycle campaigns (Shift+Tab reverses)\ng / G      first / last mod\nPgUp/Down  move by ten mods\nEnter      activate selection\ni / d      import / remove package\n/          filter packages (Esc clears)\ns / r      select installation / refresh\n!          show library issues\nq          quit"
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

#[cfg(test)]
mod tests {
    use super::{Color, OPEN_CAMPAIGN_WIDTH, campaign_widths, draw_mods};
    use ratatui::{Terminal, backend::TestBackend, layout::Position};

    #[test]
    fn narrow_layout_reserves_room_for_the_selected_campaign() {
        for selected in 0..4 {
            let wide = campaign_widths(120, selected);
            assert_eq!(wide.iter().sum::<u16>(), 120);
            assert!(wide.iter().all(|&width| width >= OPEN_CAMPAIGN_WIDTH));

            let narrow = campaign_widths(50, selected);
            assert_eq!(narrow.iter().sum::<u16>(), 50);
            assert!(narrow[selected] >= OPEN_CAMPAIGN_WIDTH);
            assert!(
                narrow
                    .iter()
                    .enumerate()
                    .all(|(index, &width)| { index == selected || width < OPEN_CAMPAIGN_WIDTH })
            );
        }
    }

    #[test]
    fn focused_mod_wraps_without_losing_its_green_active_marker() {
        let mut terminal = Terminal::new(TestBackend::new(12, 3)).unwrap();
        terminal
            .draw(|frame| {
                draw_mods(
                    frame,
                    frame.area(),
                    &[("Default", false), ("ABCDEFGHIJKLMN last", true)],
                    Some(1),
                );
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let line = |y| {
            (0..12)
                .map(|x| buffer[Position::new(x, y)].symbol())
                .collect::<String>()
        };
        assert_eq!(line(0).trim_end(), "Default");
        assert_eq!(line(1), "ABCDEFGHIJKL");
        assert_eq!(line(2).trim_end(), "MN last *");
        assert_eq!(buffer[Position::new(8, 2)].fg, Color::LightGreen);
    }
}
