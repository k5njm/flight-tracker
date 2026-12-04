pub mod map;
pub mod widgets;

use crate::config::{AppConfig, HistoryEntry};
use crate::models::FlightSnapshot;
use crate::sources::SourceSelection;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    Search,
    Sources,
    History,
    Help,
}

pub struct UiState<'a> {
    pub snapshot: &'a FlightSnapshot,
    pub cfg: &'a AppConfig,
    pub source_sel: &'a SourceSelection,
    pub is_loading: bool,
    pub next_refresh_secs: u64,
    pub focus_inbound: bool,
    pub modal: &'a ActiveModal,
    pub search_flight: &'a str,
    pub search_date: &'a str,
    pub search_from: &'a str,
    pub search_to: &'a str,
    pub search_inbound_or_reg: &'a str,
    pub search_field: usize,
    pub history: &'a [HistoryEntry],
    pub history_selected: usize,
    pub toast: Option<&'a str>,
}

pub fn render(frame: &mut Frame, ui: &UiState<'_>) {
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Header bar
            Constraint::Length(5), // Route & progress hero card
            Constraint::Min(12),   // Main cockpit split
            Constraint::Length(1), // Footer keybindings & source status pills
        ])
        .split(frame.area());

    widgets::render_header(
        frame,
        root[0],
        ui.snapshot,
        ui.is_loading,
        ui.next_refresh_secs,
    );
    widgets::render_route_hero(frame, root[1], ui.snapshot);

    let main_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
        .split(root[2]);

    map::render_map(frame, main_split[0], ui.snapshot, ui.focus_inbound);

    let right_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
        .split(main_split[1]);

    widgets::render_telemetry(frame, right_split[0], ui.snapshot, ui.focus_inbound);
    widgets::render_inbound_panel(frame, right_split[1], ui.snapshot);

    widgets::render_footer(frame, root[3], ui.snapshot, ui.source_sel, ui.toast);

    match ui.modal {
        ActiveModal::None => {}
        ActiveModal::Search => {
            widgets::render_search_modal(
                frame,
                ui.search_flight,
                ui.search_date,
                ui.search_from,
                ui.search_to,
                ui.search_inbound_or_reg,
                ui.search_field,
            );
        }
        ActiveModal::Sources => {
            widgets::render_sources_modal(frame, ui.source_sel, &ui.snapshot.source_statuses);
        }
        ActiveModal::History => {
            widgets::render_history_modal(frame, ui.history, ui.history_selected);
        }
        ActiveModal::Help => {
            widgets::render_help_modal(frame, ui.cfg);
        }
    }
}
