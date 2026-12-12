//! Terminals and the dashboard in columns side by side that scroll horizontally to keep the focused one in view.

use egui::{Color32, Rect, Stroke, StrokeKind, pos2, vec2};
use omotty_core::app::workspace::{CloseRequest, Facts, Workspace};
use omotty_core::domain::pane_id::{PaneId, PaneIds};
use omotty_core::domain::program_status::StatusEvent;
use omotty_core::domain::strip::{Closed, GAP};
use omotty_core::domain::strip_keys::{StripAction, strip_action};
use omotty_core::domain::working_dir::{CwdChange, Locality};
use omotty_core::port::terminals::Start;
use winit::event::KeyEvent;
use winit::keyboard::ModifiersState;
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement as _;

use crate::chord::chord;
use crate::dashboard::{DashboardPane, Row};
use crate::locality;
use crate::terminal::{TerminalPane, TerminalSpawner};

const BORDER: f32 = 2.0;
const FOCUSED_BORDER: Color32 = Color32::from_rgb(0x4c, 0x8b, 0xf5);
const BORDER_COLOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);

/// Whether the app goes on after something happened to the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// The app goes on.
    Continue,
    /// The app ends.
    Quit,
}

impl From<Closed> for Flow {
    fn from(closed: Closed) -> Self {
        match closed {
            Closed::Remaining => Flow::Continue,
            Closed::Empty => Flow::Quit,
        }
    }
}

/// What one column shows.
enum Pane {
    Terminal {
        id: PaneId,
        // Boxed because a terminal outweighs the dashboard marker many times over, and columns move on every insert and swap.
        view: Box<TerminalPane>,
    },
    // The dashboard's state lives in `StripView::dashboard`, so that the column only marks where it sits.
    Dashboard,
}

impl Pane {
    fn facts(&self) -> Facts {
        match self {
            Self::Terminal { view, .. } => Facts::Terminal {
                session: view.session_id(),
            },
            Self::Dashboard => Facts::Dashboard,
        }
    }

    fn terminal_id(&self) -> Option<PaneId> {
        match self {
            Self::Terminal { id, .. } => Some(*id),
            Self::Dashboard => None,
        }
    }
}

/// The workspace of one window, with the terminals it spawns and the dashboard listing them.
pub struct StripView {
    workspace: Workspace<Pane>,
    dashboard: DashboardPane,
    spawner: TerminalSpawner,
    ids: PaneIds,
    here: Locality,
    offset: f32,
    destroying: Destroying,
}

/// Destroy requests of closed columns, kept so that quitting waits for them rather than dropping them with the runtime.
#[derive(Default)]
struct Destroying(Vec<tokio::task::JoinHandle<()>>);

impl Destroying {
    fn start(&mut self, pane: &Pane) {
        if let Pane::Terminal { view, .. } = pane {
            self.0.retain(|task| !task.is_finished());
            self.0.extend(view.destroy());
        }
    }
}

impl StripView {
    /// Opens a strip holding the dashboard and, right of it, a column for each of the `parked` sessions, or one new terminal when there are none.
    ///
    /// # Errors
    /// Fails when a terminal cannot be started.
    pub fn with_terminals(spawner: TerminalSpawner, parked: &[u128]) -> anyhow::Result<Self> {
        let mut view = Self {
            workspace: Workspace::new(Pane::Dashboard),
            dashboard: DashboardPane::default(),
            spawner,
            ids: PaneIds::default(),
            here: locality::current(),
            offset: 0.0,
            destroying: Destroying::default(),
        };
        if parked.is_empty() {
            view.open_terminal(Start::Create)?;
        }
        for &session in parked {
            view.open_terminal(Start::Attach(session))?;
        }
        Ok(view)
    }

    /// Hands a key press to the strip when it is a strip chord, and to the focused pane otherwise.
    pub fn key(&mut self, event: &KeyEvent, modifiers: ModifiersState) -> Flow {
        if !event.state.is_pressed() {
            return Flow::Continue;
        }
        let key = event.key_without_modifiers();
        let chord = chord(&key, modifiers);
        if let Some(action) = chord.and_then(strip_action) {
            return self.apply(action);
        }
        let picked = match self.workspace.strip().focused() {
            Some(Pane::Terminal { view, .. }) => {
                view.key(event, modifiers);
                None
            }
            Some(Pane::Dashboard) => chord.and_then(|chord| self.dashboard.key(chord)),
            None => None,
        };
        if let Some(picked) = picked {
            self.workspace
                .focus_where(|pane| pane.terminal_id() == Some(picked));
        }
        Flow::Continue
    }

    /// Closes the column of the terminal named `pane`, whose session has ended.
    ///
    /// A pane no longer in the strip, such as one already closed by the user, is ignored.
    pub fn session_closed(&mut self, pane: PaneId) -> Flow {
        let Some((index, item)) = self
            .workspace
            .strip()
            .items()
            .enumerate()
            .find(|(_, item)| item.terminal_id() == Some(pane))
        else {
            return Flow::Continue;
        };
        // The daemon keeps a session whose shell has exited, listed as exited, until it is destroyed.
        self.destroying.start(item);
        self.workspace.strip_mut().close(index).into()
    }

    /// Keeps what the status feed reported.
    pub fn record_status(&mut self, event: StatusEvent) {
        match event {
            StatusEvent::Changed { session, records } => {
                self.workspace.record_status(session, records);
            }
            StatusEvent::Unavailable(reason) => self.dashboard.set_unavailable(reason),
        }
    }

    /// Keeps the directory the cwd feed reported.
    pub fn record_cwd(&mut self, change: CwdChange) {
        self.workspace.record_cwd(change, &self.here);
    }

    /// The window title for the focused pane.
    pub fn title(&self) -> String {
        self.workspace.title(Pane::facts)
    }

    /// Lays the columns out across `ui`'s whole area and paints every one in view.
    pub fn paint(&mut self, ui: &egui::Ui) {
        self.list_columns_on_the_dashboard();
        let area = ui.max_rect();
        let painter = ui.painter().with_clip_rect(area);
        let pixels_per_point = ui.ctx().pixels_per_point();
        let strip = self.workspace.strip();
        self.offset = strip.view_offset(self.offset, area.width());
        let layout = strip.layout(area.width());
        let focused = strip.focused_index();
        let height = (area.height() - 2.0 * GAP).max(0.0);
        let columns = layout
            .columns
            .iter()
            .zip(self.workspace.strip_mut().items_mut());
        for (index, (placement, pane)) in columns.enumerate() {
            let outer = Rect::from_min_size(
                pos2(area.left() + placement.x - self.offset, area.top() + GAP),
                vec2(placement.width, height),
            );
            if !outer.intersects(area) {
                continue;
            }
            let is_focused = index == focused;
            let color = if is_focused {
                FOCUSED_BORDER
            } else {
                BORDER_COLOR
            };
            painter.rect_stroke(outer, 0.0, Stroke::new(BORDER, color), StrokeKind::Inside);
            let inner = outer.shrink(BORDER);
            match pane {
                Pane::Terminal { view, .. } => {
                    view.paint(&painter, inner, pixels_per_point, is_focused);
                }
                Pane::Dashboard => self.dashboard.paint(&painter, inner),
            }
        }
    }

    /// Leaves the sessions of open columns in the daemon, returning the destroy requests of closed columns to wait on before the runtime goes away.
    pub fn shut_down(self) -> Vec<tokio::task::JoinHandle<()>> {
        // Open sessions are not destroyed, so that quitting the app keeps them for a later attach, as closing a felis window does.
        self.destroying.0
    }

    fn list_columns_on_the_dashboard(&mut self) {
        let rows = self
            .workspace
            .rows(Pane::facts)
            .into_iter()
            .filter_map(|(pane, content)| {
                Some(Row {
                    key: pane.terminal_id()?,
                    content,
                })
            })
            .collect();
        self.dashboard.set_rows(rows);
    }

    fn apply(&mut self, action: StripAction) -> Flow {
        match action {
            StripAction::FocusLeft => self.workspace.strip_mut().focus_left(),
            StripAction::FocusRight => self.workspace.strip_mut().focus_right(),
            StripAction::MoveLeft => self.workspace.strip_mut().move_left(),
            StripAction::MoveRight => self.workspace.strip_mut().move_right(),
            StripAction::CycleWidth => self.workspace.strip_mut().cycle_width(),
            StripAction::Open => {
                if let Err(err) = self.open_terminal(Start::Create) {
                    eprintln!("omotty: open a terminal: {err:#}");
                }
            }
            StripAction::Close => return self.close_focused(),
        }
        Flow::Continue
    }

    fn open_terminal(&mut self, start: Start) -> anyhow::Result<()> {
        let id = self.ids.allocate();
        let view = Box::new(self.spawner.spawn(id, start)?);
        self.workspace.strip_mut().open(Pane::Terminal { id, view });
        Ok(())
    }

    fn close_focused(&mut self) -> Flow {
        match self.workspace.close_request(Pane::facts) {
            CloseRequest::Quit => Flow::Quit,
            CloseRequest::Keep => Flow::Continue,
            CloseRequest::Close => {
                if let Some(pane) = self.workspace.strip().focused() {
                    self.destroying.start(pane);
                }
                self.workspace.strip_mut().close_focused().into()
            }
        }
    }
}
