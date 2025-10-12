pub mod selectable_list;
mod session;

// The types of `diavolo` that appear in the player's API (or that a host needs to use the
// dialogues it plays, e.g. `Dialogue` to check a dialogue file), so that a host can depend on
// this crate alone.
pub use diavolo::dialogue::ChoiceKey;
pub use diavolo::dialogue::Error as ParseError;
pub use diavolo::{ArgChange, Config, Dialogue, Engine, View};

use diavolo::{DialogueCtx, Runner, Store};
pub use selectable_list::{ListType, SelectableList};
pub use session::{EndReason, PlayId, PlayerEvent, Session};

use session::EventSender;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid dialogue context: {0}")]
    Ctx(String),
    #[error("failed to parse dialogue: {0}")]
    Parse(#[from] ParseError),
    #[error("failed to instantiate runner: {0}")]
    Instantiate(String),
    #[error("invalid args: {0}")]
    Args(String),
    #[error("no dialogue is playing")]
    NotPlaying,
}

/// Plays one dialogue at a time.
///
/// Drive it from the host's loop (e.g. a UI frame or a game system): start a dialogue with
/// [`Player::play`], feed inputs with [`Player::dispatch`] (including [`Input::Tick`] with
/// the time since the last frame, every frame), and read [`Player::view`] and
/// [`Player::selectable_list`] to render it.
///
/// Every dialogue the player plays reports when it starts, its arg and view changes, and
/// how it ended through the player's one [`Session`], given by [`Player::new`]. The host
/// can keep that session across dialogues, and redraw only on
/// [`PlayerEvent::ViewChanged`].
///
/// `Player` is `!Send` because it owns a JS context; its [`Session`] is `Send`.
pub struct Player {
    engine: diavolo::Engine,
    runner: Option<diavolo::Runner>,
    /// The data the current dialogue was played with, for [`Player::restart`].
    data: Option<RawDialogueData>,
    selectable_list: Option<SelectableList>,
    /// Sender of the player's session. Dropped with the player, which ends the session.
    events: EventSender,
    /// The current dialogue, until its `Ended` has been sent.
    current: Option<PlayId>,
    /// The id of the next played dialogue.
    next_id: u64,
    /// Whether the view or the selection changed since the last `emit_events`.
    view_changed: bool,
    /// Whether the current line, an expired choice, has been reported as timed out.
    timeout_reported: bool,
}

impl Player {
    /// Creates a player with the default engine, and its session.
    #[allow(clippy::new_without_default)]
    pub fn new() -> (Self, Session) {
        Self::with_engine(Engine::default())
    }

    /// Creates a player with `engine`, and its session.
    pub fn with_engine(engine: Engine) -> (Self, Session) {
        let (events, session) = Session::new();
        let player = Self {
            engine,
            runner: None,
            data: None,
            selectable_list: None,
            events,
            current: None,
            next_id: 0,
            view_changed: false,
            timeout_reported: false,
        };
        (player, session)
    }

    /// The current view of the current dialogue, if any.
    pub fn view(&self) -> Option<&View<'static>> {
        self.runner.as_ref().map(Runner::view)
    }

    /// The choice/confirm list currently presented to the user, if any.
    pub fn selectable_list(&self) -> Option<&SelectableList> {
        self.selectable_list.as_ref()
    }

    /// Current values of the current dialogue's args as a JSON object.
    pub fn args(&self) -> Option<serde_json::Value> {
        self.runner.as_ref().map(Runner::args)
    }

    /// Whether a dialogue is loaded, even one that has finished. [`Player::stop`] unloads it.
    pub fn has_dialogue(&self) -> bool {
        self.runner.is_some()
    }

    /// Starts a dialogue, replacing the current one, and returns its id.
    ///
    /// The previous dialogue, if it has not ended yet, ends with [`EndReason::Replaced`].
    /// Then the new one sends [`PlayerEvent::Started`] with the returned id. On error
    /// nothing is sent and the current dialogue is kept.
    pub fn play(&mut self, data: RawDialogueData) -> Result<PlayId, Error> {
        let runner = self.instantiate(&data)?;
        self.data = Some(data);
        Ok(self.start(runner, EndReason::Replaced))
    }

    /// Restarts the current dialogue from the beginning with `args`, and returns its new id.
    ///
    /// A dialogue that has finished can be restarted too, but not one that has been stopped
    /// ([`Error::NotPlaying`]). The current dialogue, if it has not ended yet, ends with
    /// [`EndReason::Restarted`]; then the restarted one sends [`PlayerEvent::Started`] with
    /// the returned id, as a newly played dialogue.
    ///
    /// On error (e.g. [`RestartArgs::New`] not matching the dialogue's args, or the
    /// dialogue failing with the given values) nothing is sent and the current dialogue is
    /// kept.
    pub fn restart(&mut self, args: RestartArgs) -> Result<PlayId, Error> {
        let (Some(runner), Some(data)) = (self.runner.as_ref(), self.data.as_ref()) else {
            return Err(Error::NotPlaying);
        };
        let args = match args {
            RestartArgs::Original => data.args.clone(),
            // A dialogue without `args` was played without them, and has none to keep.
            RestartArgs::Current => data.args.as_ref().map(|_| runner.args().to_string()),
            RestartArgs::New(args) => Some(args),
        };
        // `self.data` keeps the args given to `play`, which `RestartArgs::Original` refers to.
        let restarted = RawDialogueData {
            args,
            ..data.clone()
        };
        let runner = self.instantiate(&restarted)?;
        Ok(self.start(runner, EndReason::Restarted))
    }

    /// Stops the current dialogue. If it has not ended yet, it ends with
    /// [`EndReason::Stopped`].
    ///
    /// The dialogue is discarded: it cannot be restarted, and starting it again takes another
    /// [`Player::play`]. To pause it, stop sending [`Input::Tick`] (and other inputs) instead:
    /// the dialogue's time only moves by ticks.
    pub fn stop(&mut self) {
        self.end_current(EndReason::Stopped);
        self.runner = None;
        self.data = None;
        self.selectable_list = None;
        self.view_changed = false;
        self.timeout_reported = false;
    }

    /// Sets args of the current dialogue to values changed outside it, e.g. by the game.
    ///
    /// `args` is a JSON object string of some of the args; the others keep their values.
    /// Any arg can be set, `mut` or not. The values are type-checked,
    /// and on error none of them is set.
    ///
    /// The change is not reported as [`PlayerEvent::ArgsChanged`]. Lines are evaluated when
    /// they are visited, so the current line (e.g. a message interpolating an arg) keeps
    /// its text; the new values apply from the next evaluation (`if:`, texts, `eval:`).
    pub fn set_args(&mut self, args: &str) -> Result<(), Error> {
        let runner = self.runner.as_mut().ok_or(Error::NotPlaying)?;
        let values: serde_json::Value =
            serde_json::from_str(args).map_err(|e| Error::Args(e.to_string()))?;
        runner.set_args(&values).map_err(Error::Args)
    }

    /// Handles a user input.
    pub fn dispatch(&mut self, input: Input) {
        if !self.has_dialogue() {
            tracing::trace!("Skipping input: {:?} for no dialogue", input);
            return;
        }

        let mut maybe_input = Some(input);
        while let Some(input) = maybe_input {
            maybe_input = self.update(input);
        }
        self.emit_events();
    }

    /// Builds a runner for `data`. Nothing about the player changes.
    fn instantiate(&self, data: &RawDialogueData) -> Result<Runner, Error> {
        let dialogue_ctx = DialogueCtx::builder()
            .actors(data.actors.as_deref())
            .map_err(|e| Error::Ctx(format!("actors: {e}")))?
            .args(data.args.as_deref())
            .map_err(|e| Error::Ctx(format!("args: {e}")))?
            .system_actor(data.system_actor)
            .build();

        let store = Store::new(self.engine.clone(), diavolo::Data::with_ctx(dialogue_ctx));
        let dialogue = data.raw_dialogue.parse()?;
        Runner::instantiate(store, dialogue).map_err(|e| Error::Instantiate(e.to_string()))
    }

    /// Makes `runner` the current dialogue under a new id, ending the previous one, if it
    /// has not ended yet, with `reason`.
    fn start(&mut self, runner: Runner, reason: EndReason) -> PlayId {
        self.end_current(reason);
        let id = PlayId(self.next_id);
        self.next_id += 1;
        self.runner = Some(runner);
        self.selectable_list = None;
        self.current = Some(id);
        self.view_changed = false;
        self.timeout_reported = false;
        self.send(PlayerEvent::Started { id });
        // Instantiation already runs the dialogue up to its first waiting line, which may
        // have changed args or even finished it.
        self.emit_events();
        id
    }

    /// Sends the arg changes, choice timeout, view change and finish of the current dialogue.
    /// Nothing is sent once it has ended.
    fn emit_events(&mut self) {
        let view_changed = std::mem::take(&mut self.view_changed);
        if self.current.is_none() {
            return;
        }
        let Some(runner) = self.runner.as_mut() else {
            return;
        };

        let changes = runner.take_arg_changes();
        let exit_code = runner.exit_code();
        // The player never moves past an expired choice by itself, so it is still the view when
        // the input that expired it ends. It stays on screen until `Advance`; report it once.
        let timed_out = match runner.view() {
            View::Choice(choice) if choice.is_expired() => choice.selected().cloned(),
            _ => None,
        };
        let timed_out = match timed_out {
            None => {
                self.timeout_reported = false;
                None
            }
            Some(_) if self.timeout_reported => None,
            Some(key) => {
                self.timeout_reported = true;
                Some(key)
            }
        };

        if !changes.is_empty() {
            self.send(PlayerEvent::ArgsChanged(changes));
        }
        if let Some(key) = timed_out {
            self.send(PlayerEvent::ChoiceTimedOut { key });
        }
        if view_changed {
            self.send(PlayerEvent::ViewChanged);
        }
        if let Some(exit_code) = exit_code {
            self.end_current(EndReason::Finished { exit_code });
        }
    }

    /// Sends [`PlayerEvent::Ended`] for the current dialogue, if it has not ended yet.
    fn end_current(&mut self, reason: EndReason) {
        if let Some(id) = self.current.take() {
            self.send(PlayerEvent::Ended { id, reason });
        }
    }

    fn send(&self, event: PlayerEvent) {
        // A send error means the session was dropped; the event is simply discarded.
        let _ = self.events.send(event);
    }

    fn update(&mut self, input: Input) -> Option<Input> {
        use diavolo::Action as RunnerAction;
        match input {
            Input::Tick(delta) => {
                if let Some(runner) = &mut self.runner {
                    runner.advance_time(delta);
                    if let Some(view) = runner.update_view() {
                        tracing::trace!("View state changed: {:?}", view);
                        // An expired choice has already picked its default and only waits for
                        // `Advance`: selecting from it would fail, so it offers no list.
                        let expired = matches!(view, View::Choice(choice) if choice.is_expired());
                        let next = view
                            .selectable()
                            .filter(|_| !expired)
                            .map(SelectableList::from);
                        // The view also changes while the list stays the same (e.g. every tick
                        // of a choice's countdown); keep the cursor where the user left it.
                        self.selectable_list = match (self.selectable_list.take(), next) {
                            (Some(old), Some(mut next)) if old.r#type == next.r#type => {
                                next.state = old.state;
                                Some(next)
                            }
                            (_, next) => next,
                        };
                        self.view_changed = true;
                    }
                }
                None
            }
            Input::MoveCursor(direction) => {
                if let Some(selectable_list) = self.selectable_list.as_mut() {
                    let before = selectable_list.selected();
                    match direction {
                        Direction::Previous => selectable_list.select_previous(),
                        Direction::Next => selectable_list.select_next(),
                    }
                    // Moving past either end leaves the selection as it was.
                    self.view_changed |= selectable_list.selected() != before;
                };
                None
            }
            Input::Hover(index) | Input::Select(index) => {
                let Some(selectable_list) = self.selectable_list.as_mut() else {
                    tracing::trace!("Ignoring {input:?} without a choice/confirm list");
                    return None;
                };
                let before = selectable_list.selected();
                if !selectable_list.select(index) {
                    tracing::warn!(
                        "Ignoring {input:?}: the list has {} items",
                        selectable_list.len()
                    );
                    return None;
                }
                self.view_changed |= selectable_list.selected() != before;
                matches!(input, Input::Select(_)).then_some(Input::Confirm)
            }
            Input::Confirm if self.selectable_list.is_none() => {
                tracing::trace!("Ignoring {input:?} without a choice/confirm list");
                None
            }
            Input::ToggleFastForward | Input::Skip | Input::Advance | Input::Confirm => {
                let ra = match input {
                    Input::ToggleFastForward => RunnerAction::ToggleFastForward,
                    Input::Skip => RunnerAction::Skip,
                    Input::Advance => RunnerAction::Advance,
                    Input::Confirm => self
                        .selectable_list
                        .as_ref()
                        .map(|selectable_list| {
                            let selected_idx = selectable_list
                                .state
                                .selected()
                                .expect("a selection must exist when confirming selectable");

                            match &selectable_list.r#type {
                                ListType::Confirm(confirm_list) => {
                                    let approved = confirm_list.is_approved(selected_idx);
                                    RunnerAction::Confirm(approved)
                                }
                                ListType::Choice(choice_list) => {
                                    let key = choice_list.selected_key(selected_idx);
                                    RunnerAction::Select(key.clone())
                                }
                            }
                        })
                        .expect("selectable_list must be present when confirming selectable"),
                    _ => unreachable!(),
                };
                let moves_on = !matches!(ra, RunnerAction::Skip | RunnerAction::ToggleFastForward);
                let dispatched = self
                    .runner
                    .as_mut()
                    .expect("runner must be present when dispatching action")
                    .dispatch(ra);
                // The next line may be another choice that has already expired (e.g. with a
                // zero timeout), which never shows a view that has not; report it again.
                if dispatched && moves_on {
                    self.timeout_reported = false;
                }
                // Show the action's effect without letting time pass.
                dispatched.then_some(Input::Tick(Duration::ZERO))
            }
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // The session's stream ends right after this, as the sender is dropped with `self`.
        self.end_current(EndReason::Dropped);
    }
}

/// An input from the user or the UI to the current dialogue.
///
/// Unlike [`diavolo::Action`], which commands the runner directly, an input is
/// translated by the [`Player`] (e.g. [`Input::Confirm`] becomes a confirm or a
/// choice selection depending on the cursor).
#[derive(Debug, Clone)]
pub enum Input {
    /// This much time has passed (e.g. since the last frame); refreshes the view.
    ///
    /// This is the dialogue's only source of time: typing, fast-forward and choice
    /// timeouts progress by the sum of these durations, never by the wall clock. To pause the
    /// dialogue, stop sending ticks; a host can also scale or cap the durations (e.g. for
    /// slow motion, or after a long hitch).
    Tick(Duration),
    Advance,
    Skip,
    ToggleFastForward,
    /// Moves the cursor of the choice/confirm list.
    MoveCursor(Direction),
    /// Moves the cursor of the choice/confirm list to the item at this index (e.g. the item
    /// under the mouse), without confirming it.
    ///
    /// Ignored when there is no list or no item at the index.
    Hover(usize),
    /// Confirms the item under the cursor of the choice/confirm list.
    Confirm,
    /// Moves the cursor to the item at this index and confirms it (e.g. a click or a tap on
    /// the item): [`Input::Hover`] followed by [`Input::Confirm`].
    ///
    /// Ignored when there is no list or no item at the index. Indexes follow the list's
    /// order, as in [`SelectableList::texts`]; for a confirm, 0 is yes and 1 is no.
    Select(usize),
}

/// Direction of [`Input::MoveCursor`], in the order of the list's items.
///
/// How the items are laid out (vertically, horizontally, ...) is up to the host, which maps
/// its keys to these (e.g. Up/Left to `Previous`, Down/Right to `Next`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Previous,
    Next,
}

/// The args [`Player::restart`] restarts the dialogue with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestartArgs {
    /// The args given to [`Player::play`], however many times the dialogue has been
    /// restarted since.
    Original,
    /// The current args, including changes made by the dialogue and by
    /// [`Player::set_args`].
    Current,
    /// New args, as a JSON object string of all the args (as given to [`Player::play`]).
    New(String),
}

/// Raw (unparsed) dialogue source and its context.
#[derive(Debug, Default, Clone)]
pub struct RawDialogueData {
    /// Dialogue YAML/JSON source.
    pub raw_dialogue: String,
    /// Actors as a JSON array string.
    pub actors: Option<String>,
    /// Args as a JSON object string.
    pub args: Option<String>,
    /// Whether to enable the system actor. `None` keeps the default.
    pub system_actor: Option<bool>,
}

impl RawDialogueData {
    pub fn new(raw_dialogue: impl Into<String>) -> Self {
        Self {
            raw_dialogue: raw_dialogue.into(),
            ..Default::default()
        }
    }

    /// Sets the args (a JSON object string).
    pub fn args(mut self, args: impl Into<String>) -> Self {
        self.args = Some(args.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diavolo::{ArgChange, View};
    use serde_json::json;

    const CONFIRM: &str = r#"
nodes:
  main:
  - confirm: OK?
  - if: prev.approved
    exit: 1
  - exit: 2
"#;

    const CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

    const HP: &str = r#"
args:
  hp: mut integer
nodes:
  main:
  - confirm: Attack?
  - eval: hp = hp - 3
  - eval: hp = hp - 1
"#;

    const HP_CHECK: &str = r#"
args:
  hp: mut integer
  name: string
nodes:
  main:
  - confirm: OK?
  - if: hp === 99 && name === 'b'
    exit: 1
  - exit: 2
"#;

    const EXIT_3: &str = "nodes:\n  main:\n  - exit: 3";

    const LONG_MESSAGE: &str = r#"
nodes:
  main:
  - message: The quick brown fox jumps over the lazy dog, again and again and again.
"#;

    /// The duration of one frame at 60 fps.
    const FRAME: Duration = Duration::from_millis(16);

    /// Plays `data` and dispatches `inputs`. Returns the id of the dialogue.
    fn run(player: &mut Player, data: RawDialogueData, inputs: Vec<Input>) -> PlayId {
        let id = player.play(data).expect("play must succeed");
        for input in inputs {
            player.dispatch(input);
        }
        id
    }

    /// Receives every event available now.
    fn events(session: &Session) -> Vec<PlayerEvent> {
        std::iter::from_fn(|| session.try_recv()).collect()
    }

    /// [`events`] without [`PlayerEvent::ViewChanged`].
    fn events_except_view(session: &Session) -> Vec<PlayerEvent> {
        events(session)
            .into_iter()
            .filter(|event| *event != PlayerEvent::ViewChanged)
            .collect()
    }

    fn started(id: PlayId) -> PlayerEvent {
        PlayerEvent::Started { id }
    }

    fn ended(id: PlayId, reason: EndReason) -> PlayerEvent {
        PlayerEvent::Ended { id, reason }
    }

    fn finished(id: PlayId, exit_code: u8) -> PlayerEvent {
        ended(id, EndReason::Finished { exit_code })
    }

    fn timed_out(key: &str) -> PlayerEvent {
        PlayerEvent::ChoiceTimedOut {
            key: ChoiceKey::new(key),
        }
    }

    fn view(player: &Player) -> &View<'static> {
        player.view().expect("dialogue must be playing")
    }

    fn confirm_inputs() -> Vec<Input> {
        vec![
            Input::Tick(FRAME),
            Input::Skip,
            Input::Tick(FRAME),
            Input::Confirm,
        ]
    }

    #[test]
    fn session_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Session>();
        assert_send::<PlayerEvent>();
    }

    #[test]
    fn is_finished_keeps_pending_events() {
        let (mut player, session) = Player::new();
        let id = run(&mut player, RawDialogueData::new(CHOICE), vec![]);
        drop(player);
        // 未受信のイベントが残っている間は終わっておらず、確認してもイベントは失われない
        assert!(!session.is_finished());
        assert!(!session.is_finished());
        assert_eq!(
            events(&session),
            [started(id), ended(id, EndReason::Dropped)]
        );
        assert!(session.is_finished());
    }

    #[test]
    fn inputs_without_dialogue_are_ignored() {
        let (mut player, session) = Player::new();
        // dialogue が無い状態の操作は無視される
        player.dispatch(Input::Tick(FRAME));
        player.dispatch(Input::Advance);
        assert!(!player.has_dialogue());
        assert!(player.view().is_none());
        assert!(events(&session).is_empty());
    }

    #[test]
    fn confirm_finishes_dialogue() {
        let (mut player, session) = Player::new();
        let id = run(&mut player, RawDialogueData::new(CONFIRM), confirm_inputs());
        // デフォルト選択は index 0 (= yes)
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
        // Session は Player が生きている限り続く
        assert!(!session.is_finished());
        assert_eq!(view(&player), &View::Terminated(1));
    }

    #[test]
    fn choice() {
        let (mut player, session) = Player::new();
        let inputs = vec![
            Input::Tick(FRAME),
            Input::MoveCursor(Direction::Next),
            Input::Confirm,
        ];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn select_is_clamped() {
        let (mut player, session) = Player::new();
        let inputs = vec![
            Input::Tick(FRAME),
            Input::MoveCursor(Direction::Next),
            Input::MoveCursor(Direction::Next),
            Input::MoveCursor(Direction::Next),
            Input::Confirm,
        ];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        // 末尾を超えて選択しても最後の要素 (b) に留まる
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn select_confirms_choice_at_index() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Select(1)];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn select_confirms_confirm_at_index() {
        let (mut player, session) = Player::new();
        // confirm の 1 は「いいえ」
        let inputs = vec![
            Input::Tick(FRAME),
            Input::Skip,
            Input::Tick(FRAME),
            Input::Select(1),
        ];
        let id = run(&mut player, RawDialogueData::new(CONFIRM), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 2)]);
    }

    #[test]
    fn hover_moves_cursor_without_confirming() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME)];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        events(&session);

        player.dispatch(Input::Hover(1));
        assert_eq!(player.selectable_list().unwrap().selected(), Some(1));
        assert_eq!(events(&session), [PlayerEvent::ViewChanged]);
        // 同じ位置へのホバーでは表示が変わらないので何も送られない
        player.dispatch(Input::Hover(1));
        assert!(events(&session).is_empty());

        player.dispatch(Input::Confirm);
        assert_eq!(events_except_view(&session), [finished(id, 1)]);
    }

    #[test]
    fn select_and_hover_out_of_range_are_ignored() {
        let (mut player, session) = Player::new();
        // 選択リストが出る前の Select / Hover は無視される
        let inputs = vec![Input::Select(0), Input::Hover(0), Input::Tick(FRAME)];
        let id = run(&mut player, RawDialogueData::new(CHOICE), inputs);
        events(&session);

        player.dispatch(Input::Hover(2));
        player.dispatch(Input::Select(2));
        assert_eq!(player.selectable_list().unwrap().selected(), Some(0));
        assert!(events(&session).is_empty());

        player.dispatch(Input::Select(0));
        assert_eq!(events_except_view(&session), [finished(id, 2)]);
    }

    const TIMED_CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
    options:
      default: b
      timeout: 1.0
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

    #[test]
    fn cursor_is_kept_while_the_countdown_runs() {
        let (mut player, _session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::MoveCursor(Direction::Next)];
        run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        // 残り時間が変わるたびに表示は更新されるが、カーソル位置は保たれる
        for _ in 0..5 {
            player.dispatch(Input::Tick(FRAME));
        }
        assert_eq!(player.selectable_list().unwrap().selected(), Some(1));
    }

    #[test]
    fn expired_choice_drops_the_list_and_waits_for_advance() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Tick(Duration::from_millis(500))];
        let id = run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id)]);
        // 時間切れになると通知され、既定の選択肢 (b) が選ばれた状態で止まる
        player.dispatch(Input::Tick(Duration::from_millis(600)));
        assert_eq!(events_except_view(&session), [timed_out("b")]);
        let View::Choice(choice) = view(&player) else {
            panic!("the expired choice must stay on screen");
        };
        assert_eq!(choice.selected().map(|key| key.as_str()), Some("b"));
        // 期限切れの選択肢からは選べないので、リストは出さず Confirm も無視する
        assert!(player.selectable_list().is_none());
        player.dispatch(Input::Confirm);
        assert!(events_except_view(&session).is_empty());
        // 次へ進むと既定の選択肢 (b) で続く
        player.dispatch(Input::Advance);
        assert_eq!(events_except_view(&session), [finished(id, 1)]);
    }

    #[test]
    fn timeout_is_reported_once_while_waiting() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Tick(Duration::from_secs(2))];
        let id = run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), timed_out("b")]);
        // 時間切れの表示が続いても、通知は 1 回だけ
        for _ in 0..5 {
            player.dispatch(Input::Tick(FRAME));
        }
        assert!(events_except_view(&session).is_empty());
    }

    #[test]
    fn manual_selection_is_not_reported_as_timeout() {
        let (mut player, session) = Player::new();
        let inputs = vec![Input::Tick(FRAME), Input::Select(0)];
        let id = run(&mut player, RawDialogueData::new(TIMED_CHOICE), inputs);
        assert_eq!(events_except_view(&session), [started(id), finished(id, 2)]);
    }

    const TIMED_CHOICE_THEN_EVAL: &str = r#"
args:
  count: mut integer
nodes:
  main:
  - choice:
      a: A
    options:
      timeout: 0.5
  - eval: count += 1
  - choice:
      c: C
      d: D
    options:
      default: d
      timeout: 0
  - eval: count += 1
"#;

    #[test]
    fn choices_expiring_back_to_back_are_each_reported() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(TIMED_CHOICE_THEN_EVAL).args(r#"{"count": 0}"#);
        let id = run(&mut player, data, vec![Input::Tick(FRAME)]);
        events(&session);
        // 既定が無ければ最初の項目が選ばれる
        player.dispatch(Input::Tick(Duration::from_secs(1)));
        assert_eq!(events_except_view(&session), [timed_out("a")]);
        // 進んだ先の制限時間 0 秒の選択肢はすぐに時間切れになる。その前の行の args の変更が
        // 先に届く
        player.dispatch(Input::Advance);
        assert_eq!(
            events_except_view(&session),
            [
                PlayerEvent::ArgsChanged(vec![ArgChange {
                    key: "count".into(),
                    old: serde_json::json!(0),
                    new: serde_json::json!(1),
                }]),
                timed_out("d"),
            ]
        );
        player.dispatch(Input::Advance);
        assert_eq!(
            events_except_view(&session),
            [
                PlayerEvent::ArgsChanged(vec![ArgChange {
                    key: "count".into(),
                    old: serde_json::json!(1),
                    new: serde_json::json!(2),
                }]),
                finished(id, 0),
            ]
        );
    }

    #[test]
    fn confirm_without_list_is_ignored() {
        let (mut player, session) = Player::new();
        // 選択リストが出る前の Confirm は無視される (パニックしない)
        let inputs = vec![Input::Confirm, Input::Tick(FRAME), Input::Confirm];
        let id = run(&mut player, RawDialogueData::new(CONFIRM), inputs);
        assert!(player.selectable_list().is_none());
        assert_eq!(events_except_view(&session), [started(id)]);
    }

    /// The number of characters of the message shown now.
    fn visible_chars(player: &Player) -> usize {
        match view(player) {
            View::Message(message) => message.visible_str().chars().count(),
            other => panic!("expected a message, got {other:?}"),
        }
    }

    #[test]
    fn typing_progresses_only_by_ticks() {
        let (mut player, _session) = Player::new();
        run(&mut player, RawDialogueData::new(LONG_MESSAGE), vec![]);

        player.dispatch(Input::Tick(Duration::ZERO));
        assert_eq!(visible_chars(&player), 0);
        // 実時間が経っても Tick で進めない限り文字は増えない
        std::thread::sleep(Duration::from_millis(500));
        player.dispatch(Input::Tick(Duration::ZERO));
        assert_eq!(visible_chars(&player), 0);

        player.dispatch(Input::Tick(Duration::from_secs(1)));
        let typed = visible_chars(&player);
        assert!(typed > 0, "typing must progress by the ticked time");
        // 同じ時間だけ進めると同じ文字数になる (決定的)
        let (mut other, _session) = Player::new();
        run(&mut other, RawDialogueData::new(LONG_MESSAGE), vec![]);
        other.dispatch(Input::Tick(Duration::from_millis(400)));
        other.dispatch(Input::Tick(Duration::from_millis(600)));
        assert_eq!(visible_chars(&other), typed);
    }

    #[test]
    fn session_reports_arg_changes_then_ended() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let id = run(&mut player, data, confirm_inputs());
        // 1 回の dispatch 中の 2 回の代入は 1 件にまとまる
        // 同じ dispatch 中のイベントは ArgsChanged, ViewChanged, Ended の順
        assert_eq!(
            events(&session),
            [
                started(id),
                // Tick: 最初の表示
                PlayerEvent::ViewChanged,
                // Skip: メッセージを最後まで表示
                PlayerEvent::ViewChanged,
                // Confirm: 代入して終了
                PlayerEvent::ArgsChanged(vec![ArgChange {
                    key: "hp".into(),
                    old: json!(10),
                    new: json!(6),
                }]),
                PlayerEvent::ViewChanged,
                finished(id, 0),
            ]
        );
        assert_eq!(player.args(), Some(json!({"hp": 6})));
    }

    #[test]
    fn set_args_applies_to_later_lines_without_args_changed() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP_CHECK).args(r#"{"hp": 10, "name": "a"}"#);
        let id = player.play(data).unwrap();
        // mut でない name も変更できる
        player.set_args(r#"{"hp": 99, "name": "b"}"#).unwrap();
        assert_eq!(player.args(), Some(json!({"hp": 99, "name": "b"})));

        for input in confirm_inputs() {
            player.dispatch(input);
        }
        // 後の行の if: に新しい値が使われ、ArgsChanged は送られない
        assert_eq!(events_except_view(&session), [started(id), finished(id, 1)]);
    }

    #[test]
    fn invalid_set_args_is_rejected() {
        let (mut player, _session) = Player::new();
        assert!(matches!(
            player.set_args(r#"{"hp": 1}"#),
            Err(Error::NotPlaying)
        ));

        let data = RawDialogueData::new(HP_CHECK).args(r#"{"hp": 10, "name": "a"}"#);
        player.play(data).unwrap();
        for args in [r#"{"hp": 1, "name": 2}"#, r#"{"mp": 1}"#, "{"] {
            assert!(
                matches!(player.set_args(args), Err(Error::Args(_))),
                "{args}"
            );
        }
        // エラーのときは何も変更されない
        assert_eq!(player.args(), Some(json!({"hp": 10, "name": "a"})));
    }

    #[test]
    fn view_changed_is_reported_on_view_and_selection_changes() {
        let (mut player, session) = Player::new();
        let id = player.play(RawDialogueData::new(CHOICE)).unwrap();
        // 最初の Tick までは表示が無い
        assert_eq!(events(&session), [started(id)]);

        let mut step = |input| {
            player.dispatch(input);
            events(&session)
        };
        assert_eq!(step(Input::Tick(FRAME)), [PlayerEvent::ViewChanged]);
        // 表示が変わらなければ送られない
        assert!(step(Input::Tick(FRAME)).is_empty());
        // 選択位置の変更も表示の変更として送られる
        assert_eq!(
            step(Input::MoveCursor(Direction::Next)),
            [PlayerEvent::ViewChanged]
        );
        // 末尾を超えて選択位置が変わらなければ送られない
        assert!(step(Input::MoveCursor(Direction::Next)).is_empty());
        assert_eq!(
            step(Input::MoveCursor(Direction::Previous)),
            [PlayerEvent::ViewChanged]
        );
    }

    #[test]
    fn changes_of_several_args_are_sent_as_one_event() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "args:\n  hp: mut integer\n  mp: mut integer\nnodes:\n  main:\n  - eval: mp = 1; hp = 2\n  - confirm: OK?\n",
        )
        .args(r#"{"hp": 10, "mp": 20}"#);
        let id = player.play(data).unwrap();
        // 同じステップ中の変更は最初に変わった順で 1 つのイベントにまとまる
        assert_eq!(
            events(&session),
            [
                started(id),
                PlayerEvent::ArgsChanged(vec![
                    ArgChange {
                        key: "mp".into(),
                        old: json!(20),
                        new: json!(1),
                    },
                    ArgChange {
                        key: "hp".into(),
                        old: json!(10),
                        new: json!(2),
                    },
                ]),
            ]
        );
    }

    #[test]
    fn one_session_spans_every_played_dialogue() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(
            "args:\n  hp: mut integer\nnodes:\n  main:\n  - eval: hp = 1\n  - confirm: OK?\n",
        )
        .args(r#"{"hp": 10}"#);
        let first = player.play(data).unwrap();
        // 読み込みの時点で終了するダイアログに置き換える
        let second = player.play(RawDialogueData::new(EXIT_3)).unwrap();
        let third = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        assert!(first < second && second < third);

        // 再生ごとに Started から Ended までが並び、前の Ended は次の Started の直前に来る
        let events = events(&session);
        assert!(matches!(
            events.as_slice(),
            [
                PlayerEvent::Started { id: a },
                PlayerEvent::ArgsChanged(changes),
                PlayerEvent::Ended { id: b, reason: EndReason::Replaced },
                PlayerEvent::Started { id: c },
                PlayerEvent::Ended { id: d, reason: EndReason::Finished { exit_code: 3 } },
                PlayerEvent::Started { id: e },
            ] if *a == first && *b == first && changes[0].new == json!(1)
                && *c == second && *d == second && *e == third
        ));
        assert!(!session.is_finished());
    }

    #[test]
    fn replace_and_stop_end_dialogues_with_reason() {
        let (mut player, session) = Player::new();

        let first = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        let second = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        player.stop();
        assert_eq!(
            events(&session),
            [
                started(first),
                ended(first, EndReason::Replaced),
                started(second),
                ended(second, EndReason::Stopped),
            ]
        );
        assert!(!player.has_dialogue());

        // 何も再生していないときの stop は何もしない
        player.stop();
        assert!(events(&session).is_empty());
    }

    #[test]
    fn drop_ends_dialogue_and_session() {
        let (mut player, session) = Player::new();
        let id = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        drop(player);
        assert_eq!(
            events(&session),
            [started(id), ended(id, EndReason::Dropped)]
        );
        // Player が drop されると Session も終わる
        assert!(session.is_finished());
    }

    #[test]
    fn drop_without_dialogue_ends_session() {
        let (player, session) = Player::new();
        drop(player);
        assert!(events(&session).is_empty());
        assert!(session.is_finished());
    }

    #[test]
    fn ended_dialogue_gets_no_more_events() {
        let (mut player, session) = Player::new();
        let first = player.play(RawDialogueData::new(EXIT_3)).unwrap();
        // 終了済みのダイアログについては、Tick で表示が変わっても ViewChanged は送られず、
        // 置き換えや drop で Ended がもう一度送られることもない
        player.dispatch(Input::Tick(FRAME));
        assert_eq!(view(&player), &View::Terminated(3));
        let second = player.play(RawDialogueData::new(EXIT_3)).unwrap();
        drop(player);
        assert_eq!(
            events(&session),
            [
                started(first),
                finished(first, 3),
                started(second),
                finished(second, 3),
            ]
        );
    }

    #[test]
    fn failed_play_keeps_current_dialogue() {
        let (mut player, session) = Player::new();
        let id = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        assert!(matches!(
            player.play(RawDialogueData::new("nodes: [")),
            Err(Error::Parse(_))
        ));
        // 読み込みに失敗しても今のダイアログはそのまま続き、何も送られない
        assert!(player.has_dialogue());
        assert_eq!(events(&session), [started(id)]);
    }

    /// Plays [`HP`] with `hp: 10` and confirms, which makes the dialogue set `hp` to 6 and
    /// finish. Returns the player, its session (emptied) and the dialogue's id.
    fn finished_hp() -> (Player, Session, PlayId) {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let id = run(&mut player, data, confirm_inputs());
        assert_eq!(player.args(), Some(json!({"hp": 6})));
        events(&session);
        (player, session, id)
    }

    #[test]
    fn restart_with_original_args() {
        let (mut player, session, first) = finished_hp();
        let second = player.restart(RestartArgs::Original).unwrap();
        assert!(first < second);
        // 終了済みのダイアログもやり直せる。終了済みなので Ended は送られない
        assert_eq!(events(&session), [started(second)]);
        assert_eq!(player.args(), Some(json!({"hp": 10})));
        // 最初の行からやり直している
        player.dispatch(Input::Tick(FRAME));
        assert!(matches!(view(&player), View::Confirm(_)));
    }

    #[test]
    fn restart_with_current_args() {
        let (mut player, _session, _) = finished_hp();
        // ダイアログが書き換えた値を引き継ぐ
        player.restart(RestartArgs::Current).unwrap();
        assert_eq!(player.args(), Some(json!({"hp": 6})));
        // set_args で書き換えた値も引き継ぐ
        player.set_args(r#"{"hp": 20}"#).unwrap();
        player.restart(RestartArgs::Current).unwrap();
        assert_eq!(player.args(), Some(json!({"hp": 20})));
    }

    #[test]
    fn restart_with_new_args() {
        let (mut player, session) = Player::new();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let first = player.play(data).unwrap();
        let second = player
            .restart(RestartArgs::New(r#"{"hp": 50}"#.into()))
            .unwrap();
        // 終了前のダイアログは Restarted で終わり、新しい id で始まる
        assert_eq!(
            events(&session),
            [
                started(first),
                ended(first, EndReason::Restarted),
                started(second),
            ]
        );
        assert_eq!(player.args(), Some(json!({"hp": 50})));

        // 別の args でやり直した後も、Original は play に渡した args を指す
        player.restart(RestartArgs::Original).unwrap();
        assert_eq!(player.args(), Some(json!({"hp": 10})));
    }

    #[test]
    fn restart_without_args_dialogue() {
        let (mut player, session) = Player::new();
        let first = player.play(RawDialogueData::new(CONFIRM)).unwrap();
        // args の無いダイアログは、Current でもそのままやり直せる
        let second = player.restart(RestartArgs::Current).unwrap();
        assert_eq!(
            events(&session),
            [
                started(first),
                ended(first, EndReason::Restarted),
                started(second),
            ]
        );
    }

    #[test]
    fn failed_restart_keeps_current_dialogue() {
        let (mut player, session) = Player::new();
        assert!(matches!(
            player.restart(RestartArgs::Original),
            Err(Error::NotPlaying)
        ));

        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        let id = player.play(data).unwrap();
        for args in [r#"{"hp": "x"}"#, r#"{}"#, "{"] {
            assert!(
                player.restart(RestartArgs::New(args.into())).is_err(),
                "{args}"
            );
        }
        // 失敗しても今のダイアログはそのまま続き、何も送られない
        assert_eq!(events(&session), [started(id)]);
        assert_eq!(player.args(), Some(json!({"hp": 10})));

        // stop したダイアログはやり直せない
        player.stop();
        assert!(matches!(
            player.restart(RestartArgs::Original),
            Err(Error::NotPlaying)
        ));
    }
}
