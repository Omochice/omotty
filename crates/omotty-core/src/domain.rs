//! The rules of the strip, its panes and what sessions report, free of any engine or UI toolkit.
//!
//! Nothing here may use egui, winit, felis, tokio or the OS, so every rule can be tested with plain values.

pub mod action_name;
pub mod ad_hosts;
pub mod address;
pub mod attention;
pub mod axis;
pub mod bindings;
pub mod cell_grid;
pub mod click_streak;
pub mod copy_mode;
pub mod copy_mode_keys;
pub mod display_text;
pub mod focus_trail;
pub mod font_size;
pub mod geometry;
pub mod hints;
pub mod key_input;
pub mod key_notation;
pub mod key_stroke;
pub mod links;
pub mod logical_line;
pub mod mouse_report;
pub mod page_keys;
pub mod pane_id;
pub mod parked_sessions;
pub mod pointer;
pub mod program_notification;
pub mod program_status;
pub mod row_selection;
pub mod screen_text;
pub mod scroll;
pub mod sequences;
pub mod settings;
pub mod shade;
pub mod shell_word;
pub mod strip;
pub mod strip_keys;
pub mod strip_offset;
pub mod terminal_keys;
pub mod text_search;
pub mod wheel;
pub mod working_dir;
