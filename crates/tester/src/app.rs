mod tui;
mod widget_impl;

use super::log_collector::{LOG_COLLECTOR, LogCollector};

use color_eyre::eyre::Result;
use crossterm::event::KeyCode;
use diavolo_player::{Direction, EndReason, Input, Player, PlayerEvent, RestartArgs, Session};
use ratatui::Frame;
use ratatui::widgets::ListState;
use std::time::{Duration, Instant};

pub struct App {
    player: Player,
    session: Session,
    log_collector: LogCollector,
    prev_log_count: usize,
    log_auto_scroll: bool,
    log_scroll_offset: usize,
    /// ratatui-side list state, synced from the player's selection on every render
    /// so that the scroll offset is kept between frames.
    list_state: ListState,
    /// When the last frame was rendered, to tick the player by the time between frames.
    last_render: Option<Instant>,
    /// While paused, the player gets no ticks (its time stops) and no inputs.
    paused: bool,
    should_quit: bool,
}

impl App {
    /// Creates an app driving the given player, whose dialogue has been started with
    /// [`Player::play`]. `session` is the player's session from [`Player::new`].
    pub fn new(player: Player, session: Session) -> Self {
        Self {
            player,
            session,

            log_collector: LOG_COLLECTOR.clone(),
            prev_log_count: 0,
            log_scroll_offset: 0,
            log_auto_scroll: true,

            list_state: ListState::default(),
            last_render: None,
            paused: false,

            should_quit: false,
        }
    }

    fn log_session_events(&self) {
        while let Some(event) = self.session.try_recv() {
            match event {
                PlayerEvent::Started { id } => tracing::info!("Dialogue {id:?} started"),
                PlayerEvent::ChoiceTimedOut { key } => {
                    tracing::info!("Choice timed out, selected '{}'", *key)
                }
                PlayerEvent::ArgsChanged(changes) => {
                    for change in changes {
                        tracing::info!(
                            "Arg '{}' changed: {} -> {}",
                            change.key,
                            change.old,
                            change.new
                        );
                    }
                }
                // The TUI redraws every frame anyway (the log panel changes on its own), and
                // logging this would flood the log while a message is being typed.
                PlayerEvent::ViewChanged => {}
                PlayerEvent::Ended {
                    id,
                    reason: EndReason::Finished { exit_code },
                } => tracing::info!("Dialogue {id:?} finished with exit code {exit_code}"),
                PlayerEvent::Ended { id, reason } => {
                    tracing::info!("Dialogue {id:?} ended: {reason:?}")
                }
            }
        }
    }

    fn update_log_scroll(&mut self) {
        let log_count = self.log_collector.len();
        if log_count > 0 {
            self.log_scroll_offset = log_count - 1;
        }
    }

    fn ui(&mut self, f: &mut Frame) {
        f.render_widget(self, f.area());
    }

    fn handle_event(&mut self, event: tui::Event) -> Option<AppEvent> {
        let has_selectable = self.player.selectable_list().is_some();
        let input = match event {
            tui::Event::Render => {
                let now = Instant::now();
                let delta = self.last_render.map_or(Duration::ZERO, |last| now - last);
                self.last_render = Some(now);
                if self.paused {
                    return None;
                }
                Input::Tick(delta)
            }
            tui::Event::Key(key_event) => match key_event.code {
                KeyCode::Char('q') => return Some(AppEvent::Quit),
                KeyCode::Char('r') => return Some(AppEvent::Restart),
                KeyCode::Char('f') => Input::ToggleFastForward,
                KeyCode::Char('p') => {
                    self.paused = !self.paused;
                    return None;
                }
                _ if self.paused => return None,
                KeyCode::Tab => Input::Skip,
                KeyCode::Enter if has_selectable => Input::Confirm,
                KeyCode::Enter => Input::Advance,
                KeyCode::Up if has_selectable => Input::MoveCursor(Direction::Previous),
                KeyCode::Down if has_selectable => Input::MoveCursor(Direction::Next),
                _ => return None,
            },
            _ => return None,
        };
        Some(AppEvent::Player(input))
    }

    pub async fn run(&mut self) -> Result<()> {
        let mut tui = tui::Tui::new()?.tick_rate(4.0).frame_rate(60.0);

        tui.enter()?;

        loop {
            tui.draw(|f| {
                // Deref allows calling `tui.terminal.draw`
                self.ui(f);
            })?;

            if let Some(evt) = tui.next().await {
                match self.handle_event(evt) {
                    Some(AppEvent::Quit) => self.should_quit = true,
                    Some(AppEvent::Restart) => {
                        if let Err(e) = self.player.restart(RestartArgs::Original) {
                            tracing::warn!("Failed to restart the dialogue: {e}");
                        }
                    }
                    Some(AppEvent::Player(input)) => self.player.dispatch(input),
                    None => {}
                }
            };

            self.log_session_events();

            if self.should_quit {
                break;
            }
        }

        tui.exit()?; // stops event handler, exits raw mode, exits alternate screen

        Ok(())
    }
}

enum AppEvent {
    Quit,
    /// Restarts the dialogue with its original args.
    Restart,
    Player(Input),
}
