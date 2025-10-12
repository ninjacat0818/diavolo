//! diavolo の会話エンジンを Bevy に組み込むためのプラグイン。
//!
//! 会話は [`DialogueCommand`] メッセージで操作し、結果は [`DialogueStarted`] などの
//! メッセージと [`DialogueView`] リソースで受け取る。
//!
//! 会話を再生する [`Player`] は JS コンテキストを持つため `!Send` で、プラグイン内部の
//! non-send リソースとしてメインスレッドだけで扱う。利用側のシステムはメッセージと
//! リソースだけを使うので、並列に動ける。
//!
//! 会話の時間は [`Time`] の経過時間で進む (`Update` では `Time<Virtual>`)。そのため
//! [`TimePlugin`](bevy::time::TimePlugin) (`MinimalPlugins` や `DefaultPlugins` に含まれる)
//! が必要で、仮想時間を止めたり遅くしたりすると会話も同じように止まる・遅くなる。ゲームの
//! ポーズには `Time<Virtual>::pause` を使う。止まっている間は会話への入力
//! ([`DialogueCommand::Input`]) も捨てられ、[`DialogueView::paused`] が `true` になる。
//!
//! feature `asset` (既定で有効) では、会話ファイルを [`DialogueAsset`] として読み込み、
//! [`DialogueCommand::PlayAsset`] で再生できる。これには `AssetPlugin` が必要。
//!
//! feature `input` (既定で有効) の `DiavoloInputPlugin` を追加すると、キーボードと
//! ゲームパッドで会話を操作できる (割り当ては `DialogueBindings` で変えられる)。
//!
//! ```no_run
//! use bevy::prelude::*;
//! use bevy_diavolo::prelude::*;
//!
//! fn start(mut commands: MessageWriter<DialogueCommand>) {
//!     commands.write(DialogueCommand::Play(RawDialogueData::new(
//!         "nodes:\n  main:\n  - message: Hello",
//!     )));
//! }
//!
//! App::new()
//!     .add_plugins((MinimalPlugins, DiavoloPlugin::default()))
//!     .add_systems(Startup, start)
//!     .run();
//! ```

#[cfg(feature = "asset")]
mod asset;
#[cfg(feature = "input")]
mod input;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use diavolo_player::{Player, PlayerEvent, Session};
use std::collections::VecDeque;

#[cfg(feature = "asset")]
pub use asset::{AssetDialogueData, DialogueAsset, DialogueLoader, DialogueLoaderError};
#[cfg(feature = "input")]
pub use input::{Binding, DialogueBindings, DiavoloInputPlugin, FastForwardMode};

pub use diavolo_player::{
    ArgChange, ChoiceKey, Direction, EndReason, Input, ListType, PlayId, RawDialogueData,
    RestartArgs, SelectableList, View,
};

pub mod prelude {
    pub use crate::{
        ArgChange, ChoiceKey, ChoiceTimeout, DialogueArgsChanged, DialogueChoiceTimedOut,
        DialogueCommand, DialogueEnded, DialogueError, DialogueStarted, DialogueView,
        DialogueViewChanged, DiavoloPlugin, DiavoloSettings, DiavoloSystems, Direction, EndReason,
        Input, ListType, PlayId, RawDialogueData, RestartArgs, SelectableList, View,
    };
    #[cfg(feature = "asset")]
    pub use crate::{AssetDialogueData, DialogueAsset};
    #[cfg(feature = "input")]
    pub use crate::{DialogueBindings, DiavoloInputPlugin};
}

/// diavolo を Bevy アプリに追加するプラグイン。
#[derive(Debug, Clone, Default)]
pub struct DiavoloPlugin {
    /// プラグインの初期設定。`DiavoloSettings` リソースとして登録される。
    pub settings: DiavoloSettings,
}

impl Plugin for DiavoloPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.settings.clone())
            .init_resource::<DialogueView>()
            .insert_non_send(DiavoloPlayer::new())
            .add_message::<DialogueCommand>()
            .add_message::<DialogueStarted>()
            .add_message::<DialogueChoiceTimedOut>()
            .add_message::<DialogueArgsChanged>()
            .add_message::<DialogueViewChanged>()
            .add_message::<DialogueEnded>()
            .add_message::<DialogueError>()
            .configure_sets(Update, DiavoloSystems::Update)
            .add_systems(Update, update.in_set(DiavoloSystems::Update));
        #[cfg(feature = "asset")]
        register_asset(app);
    }

    fn finish(&self, app: &mut App) {
        // `AssetPlugin` がこのプラグインより後に追加された場合は、全プラグインの build が
        // 済んだここで登録する。ただし `finish` は `App::run` (または `App::finish`) からしか
        // 呼ばれないので、`AssetPlugin` は先に追加するのが確実。
        #[cfg(feature = "asset")]
        register_asset(app);
        #[cfg(not(feature = "asset"))]
        let _ = app;
    }
}

/// `AssetPlugin` があり、まだ登録していなければ [`DialogueAsset`] とローダーを登録する。
#[cfg(feature = "asset")]
fn register_asset(app: &mut App) {
    let world = app.world();
    if world.contains_resource::<AssetServer>()
        && !world.contains_resource::<Assets<DialogueAsset>>()
    {
        app.init_asset::<DialogueAsset>()
            .init_asset_loader::<DialogueLoader>();
    }
}

/// プラグイン全体の設定。
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct DiavoloSettings {
    /// `false` の間はプラグインのシステムが何もしない。会話の時間は止まり、その間に
    /// 送られた [`DialogueCommand`] と、アセットの読み込みを待っていた操作は処理されずに
    /// 捨てられる。
    pub enabled: bool,
    /// 選択肢が時間切れになったときの動作。既定では既定の選択肢ですぐに先へ進む
    /// ([`ChoiceTimeout::AutoAdvance`])。実行中に変えると次のフレームから反映される。
    pub choice_timeout: ChoiceTimeout,
}

/// 選択肢が時間切れになったときの動作。どちらでも [`DialogueChoiceTimedOut`] が届き、既定の
/// 選択肢 (無ければ最初の項目) が会話の `prev.selected` になる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ChoiceTimeout {
    /// 時間切れになったフレームのうちに、プラグインが [`Input::Advance`] を送って先へ進める。
    /// 時間切れの選択肢は [`DialogueView`] に現れない。
    #[default]
    AutoAdvance,
    /// 既定の選択肢が選ばれた状態の選択肢を表示したまま止まり、[`Input::Advance`] を待つ。
    /// その間は選択肢のリストが無いので、ほかの項目は選べない。
    WaitForInput,
}

impl Default for DiavoloSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            choice_timeout: ChoiceTimeout::default(),
        }
    }
}

/// プラグインが登録するシステムのセット。
///
/// [`DialogueCommand`] を送るシステムは `.before(DiavoloSystems::Update)` に、
/// 出力のメッセージや [`DialogueView`] を読んで描画するシステムは
/// `.after(DiavoloSystems::Update)` に置くと、同じフレームのうちに反映される。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiavoloSystems {
    /// ボタン入力を [`DialogueCommand`] に変える (`DiavoloInputPlugin`)。`Update` より前に動く。
    Input,
    /// 操作を処理して会話を進め、出力を送る。
    Update,
}

/// 会話への操作。送った順に処理される。
#[derive(Message, Debug, Clone)]
pub enum DialogueCommand {
    /// 会話を再生する。再生中の会話は [`EndReason::Replaced`] で終わる。
    Play(RawDialogueData),
    /// アセットの会話を再生する。それ以外は [`DialogueCommand::Play`] と同じ。
    ///
    /// アセットがまだ読み込まれていなければ読み込みを待つ。順序を保つため、その間は後に
    /// 送られた操作も待たされる (再生中の会話の時間は進む)。読み込みに失敗したときや、
    /// 存在しないアセットのときは [`DialogueError`] が届き、次の操作に進む。
    #[cfg(feature = "asset")]
    PlayAsset(AssetDialogueData),
    /// 再生中の会話を最初からやり直す。
    Restart(RestartArgs),
    /// 再生中の会話を破棄する。
    Stop,
    /// ゲーム側で変わった args を会話に反映する (一部の args の JSON オブジェクト文字列)。
    ///
    /// これによる変更は [`DialogueArgsChanged`] として送られない。
    SetArgs(String),
    /// ユーザーの入力。[`Input::Tick`] はプラグインが毎フレーム送るので、通常は不要。
    ///
    /// 仮想時間 ([`Time<Virtual>`]) が止まっている間に処理されるものは捨てられる。
    Input(Input),
}

impl From<Input> for DialogueCommand {
    fn from(input: Input) -> Self {
        Self::Input(input)
    }
}

/// 会話の再生が始まった。各会話の最初のメッセージ。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogueStarted {
    pub id: PlayId,
}

/// 選択肢が時間切れになり、既定の選択肢 (無ければ最初の項目) が選ばれた。会話からは
/// `prev.selected` として見える。「時間切れ」の演出や効果音に使う。
///
/// [`ChoiceTimeout`] の設定によらず、時間切れになった選択肢ごとに 1 回届く。`AutoAdvance` では
/// 会話はもう先へ進んでいて、時間切れの選択肢は [`DialogueView`] に現れないので、選ばれた項目の
/// 文字はこのメッセージで受け取る。
#[derive(Message, Debug, Clone, PartialEq)]
pub struct DialogueChoiceTimedOut {
    pub id: PlayId,
    /// 選ばれた項目のキー。
    pub key: ChoiceKey,
    /// 選ばれた項目の文字 (選択肢に表示されていたもの)。
    pub text: String,
}

/// 会話が `mut` の args を変えた。1 回の操作や 1 フレームでの変更がまとめて届く。
#[derive(Message, Debug, Clone, PartialEq)]
pub struct DialogueArgsChanged {
    pub id: PlayId,
    pub changes: Vec<ArgChange>,
}

/// [`DialogueView`] の表示内容が変わった。描画し直すきっかけに使う。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogueViewChanged {
    pub id: PlayId,
}

/// 会話が終わった。各会話の最後のメッセージで、会話ごとにちょうど 1 回届く。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogueEnded {
    pub id: PlayId,
    pub reason: EndReason,
}

/// [`DialogueCommand`] の処理に失敗した。失敗した操作は何も変えていない。
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct DialogueError {
    pub message: String,
}

/// 描画用の、現在の会話の状態。
///
/// プラグインのシステムが更新する。値が変わったときは [`DialogueViewChanged`] も届く。
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct DialogueView {
    /// 再生中の会話の id。終わった会話は `None` になるが、[`DialogueView::view`] は
    /// [`DialogueCommand::Stop`] まで最後の表示 (終了コードなど) を残す。
    pub id: Option<PlayId>,
    /// 表示内容。最初のフレームの更新までは `None` または [`View::None`]。
    pub view: Option<View<'static>>,
    /// 表示中の選択肢・確認のリストとカーソル位置。
    pub selectable_list: Option<SelectableList>,
    /// 仮想時間 ([`Time<Virtual>`]) が止まっているか。その間は会話の時間も止まり、
    /// [`DialogueCommand::Input`] は処理されずに捨てられる。
    pub paused: bool,
}

impl DialogueView {
    /// 再生中 (終わっていない) の会話があるか。
    pub fn is_playing(&self) -> bool {
        self.id.is_some()
    }

    /// 「決定」の操作 (キーの決定ボタンやメッセージ欄のクリック) が、今の表示で送るべき入力。
    ///
    /// 文字送り中なら全文表示 ([`Input::Skip`])、選択肢・確認が出ていればカーソル位置で決定
    /// ([`Input::Confirm`])、それ以外は次へ ([`Input::Advance`])。会話が無い・終わっている
    /// ときは `None`。
    pub fn accept_input(&self) -> Option<Input> {
        if self.selectable_list.is_some() {
            return Some(Input::Confirm);
        }
        let typing = match self.view.as_ref()? {
            View::None | View::Terminated(_) => return None,
            View::Message(message) => !message.is_completed(),
            View::Confirm(confirm) => !confirm.is_completed(),
            View::Choice(choice) => choice
                .message_view()
                .as_ref()
                .is_some_and(|message| !message.is_completed()),
        };
        Some(if typing { Input::Skip } else { Input::Advance })
    }
}

/// [`Player`] と、その出力を受け取る [`Session`]。`Player` が `!Send` なので non-send
/// リソースとして持つ。
struct DiavoloPlayer {
    player: Player,
    session: Session,
    /// 終わっていない会話の id。
    current: Option<PlayId>,
    /// まだ処理していない操作。アセットの読み込みを待つ間に溜まる。
    queue: VecDeque<DialogueCommand>,
}

impl DiavoloPlayer {
    fn new() -> Self {
        let (player, session) = Player::new();
        Self {
            player,
            session,
            current: None,
            queue: VecDeque::new(),
        }
    }

    /// 今の表示の選択肢から、`key` の項目の文字を取る。見つからなければキーをそのまま使う。
    fn choice_text(&self, key: &ChoiceKey) -> String {
        let text = match self.player.view() {
            Some(View::Choice(choice)) => choice
                .choices()
                .iter()
                .find(|(k, _)| k.as_ref() == key)
                .map(|(_, text)| text.to_string()),
            _ => None,
        };
        // Player は時間切れの選択肢で止まるので、通常は必ず見つかる。
        text.unwrap_or_else(|| key.to_string())
    }

    /// 時間切れの選択肢で止まって [`Input::Advance`] を待っているか。
    fn waits_on_expired_choice(&self) -> bool {
        matches!(self.player.view(), Some(View::Choice(choice)) if choice.is_expired())
    }

    /// `command` を処理する。アセットの読み込みを待つなら `None` を返し、`command` を
    /// キューの先頭に戻す。
    fn handle(
        &mut self,
        command: DialogueCommand,
        #[cfg(feature = "asset")] assets: &asset::DialogueAssets,
    ) -> Option<Result<(), String>> {
        let result = match command {
            DialogueCommand::Play(data) => self.player.play(data).map(drop),
            #[cfg(feature = "asset")]
            DialogueCommand::PlayAsset(data) => match assets.resolve(&data) {
                asset::Resolved::Ready(raw) => self.player.play(raw).map(drop),
                asset::Resolved::Pending => {
                    self.queue.push_front(DialogueCommand::PlayAsset(data));
                    return None;
                }
                asset::Resolved::Failed(message) => return Some(Err(message)),
            },
            DialogueCommand::Restart(args) => self.player.restart(args).map(drop),
            DialogueCommand::Stop => {
                self.player.stop();
                Ok(())
            }
            DialogueCommand::SetArgs(args) => self.player.set_args(&args),
            DialogueCommand::Input(input) => {
                self.player.dispatch(input);
                Ok(())
            }
        };
        Some(result.map_err(|error| error.to_string()))
    }
}

/// プラグインが送るメッセージ。
#[derive(SystemParam)]
struct Outputs<'w> {
    started: MessageWriter<'w, DialogueStarted>,
    timed_out: MessageWriter<'w, DialogueChoiceTimedOut>,
    args_changed: MessageWriter<'w, DialogueArgsChanged>,
    view_changed: MessageWriter<'w, DialogueViewChanged>,
    ended: MessageWriter<'w, DialogueEnded>,
    errors: MessageWriter<'w, DialogueError>,
}

impl Outputs<'_> {
    /// `session` に溜まったイベントを Bevy のメッセージとして送る。何か届いたかを返す。
    fn forward(&mut self, state: &mut DiavoloPlayer) -> bool {
        let mut received = false;
        while let Some(event) = state.session.try_recv() {
            received = true;
            match event {
                PlayerEvent::Started { id } => {
                    state.current = Some(id);
                    self.started.write(DialogueStarted { id });
                }
                PlayerEvent::ChoiceTimedOut { key } => {
                    // Player は時間切れの選択肢で止まっているので、項目の文字はまだ表示から取れる。
                    if let Some(id) = state.current {
                        let text = state.choice_text(&key);
                        self.timed_out
                            .write(DialogueChoiceTimedOut { id, key, text });
                    }
                }
                PlayerEvent::ArgsChanged(changes) => {
                    if let Some(id) = state.current {
                        self.args_changed.write(DialogueArgsChanged { id, changes });
                    }
                }
                PlayerEvent::ViewChanged => {
                    if let Some(id) = state.current {
                        self.view_changed.write(DialogueViewChanged { id });
                    }
                }
                PlayerEvent::Ended { id, reason } => {
                    if state.current == Some(id) {
                        state.current = None;
                    }
                    self.ended.write(DialogueEnded { id, reason });
                }
            }
        }
        received
    }

    /// [`Outputs::forward`] したうえで、`auto_advance` なら時間切れの選択肢を
    /// 先へ進める。進んだ先でまた時間切れになる (制限時間 0 秒の選択肢など) こともあるので、
    /// 止まるまで繰り返す。何か届いたかを返す。
    fn settle(&mut self, state: &mut DiavoloPlayer, auto_advance: bool) -> bool {
        let mut received = self.forward(state);
        while auto_advance && state.waits_on_expired_choice() {
            state.player.dispatch(Input::Advance);
            // 進めなかった (何も変わらなかった) ときに回り続けないようにする。
            if !self.forward(state) {
                break;
            }
            received = true;
        }
        received
    }
}

fn update(
    settings: Res<DiavoloSettings>,
    // `Update` の `Time` は仮想時間。止まっているかも知りたいので、直接受け取る。
    time: Res<Time<Virtual>>,
    mut commands: MessageReader<DialogueCommand>,
    mut state: NonSendMut<DiavoloPlayer>,
    mut view: ResMut<DialogueView>,
    mut outputs: Outputs,
    #[cfg(feature = "asset")] assets: asset::DialogueAssets,
) {
    let state = &mut *state;
    if !settings.enabled {
        commands.clear();
        state.queue.clear();
        return;
    }
    state.queue.extend(commands.read().cloned());
    // ゲームが仮想時間を止めている間は、会話の時間も入力も止める。
    let paused = time.is_paused();
    // 止まっている間は、時間切れの選択肢を自動で進めることもしない。
    let auto_advance = settings.choice_timeout == ChoiceTimeout::AutoAdvance && !paused;

    // 操作ごとにイベントを転送し、操作をまたいでも順序 (Ended → Started など) を保つ。
    let mut received = false;
    while let Some(command) = state.queue.pop_front() {
        if paused && matches!(command, DialogueCommand::Input(_)) {
            continue;
        }
        #[cfg(feature = "asset")]
        let result = state.handle(command, &assets);
        #[cfg(not(feature = "asset"))]
        let result = state.handle(command);
        let Some(result) = result else {
            break;
        };
        if let Err(message) = result {
            outputs.errors.write(DialogueError { message });
        }
        received |= outputs.settle(state, auto_advance);
    }

    if !paused {
        state.player.dispatch(Input::Tick(time.delta()));
        received |= outputs.settle(state, auto_advance);
    }

    if received || view.paused != paused {
        // 変わっていなければ書き込まず、`DialogueView` の変更検知を誤って発火させない。
        let next = DialogueView {
            id: state.current,
            view: state.player.view().cloned(),
            selectable_list: state.player.selectable_list().cloned(),
            paused,
        };
        view.set_if_neq(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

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
"#;

    const FRAME: Duration = Duration::from_millis(16);

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiavoloPlugin::default()))
            .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        // 最初のフレームは delta が 0 なので先に回しておく
        app.update();
        app
    }

    fn send(app: &mut App, command: impl Into<DialogueCommand>) {
        app.world_mut().write_message(command.into());
    }

    fn drain<M: Message + Clone>(app: &mut App) -> Vec<M> {
        app.world_mut()
            .resource_mut::<Messages<M>>()
            .drain()
            .collect()
    }

    fn view(app: &App) -> &DialogueView {
        app.world().resource::<DialogueView>()
    }

    #[test]
    fn plugin_registers_settings() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            DiavoloPlugin {
                settings: DiavoloSettings {
                    enabled: false,
                    ..default()
                },
            },
        ));
        app.update();

        let settings = app.world().resource::<DiavoloSettings>();
        assert_eq!(
            *settings,
            DiavoloSettings {
                enabled: false,
                ..default()
            }
        );
    }

    #[test]
    fn choice_dialogue_plays_to_the_end() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();

        let [DialogueStarted { id }] = drain::<DialogueStarted>(&mut app)[..] else {
            panic!("exactly one dialogue must start");
        };
        // 同じフレームの Tick で選択肢が表示される
        assert_eq!(
            drain::<DialogueViewChanged>(&mut app),
            [DialogueViewChanged { id }]
        );
        assert_eq!(view(&app).id, Some(id));
        let list = view(&app).selectable_list.as_ref().expect("choice list");
        assert_eq!(list.texts(), ["A", "B"]);
        assert_eq!(list.selected(), Some(0));

        send(&mut app, Input::Select(1));
        app.update();

        let reason = EndReason::Finished { exit_code: 1 };
        assert_eq!(
            drain::<DialogueEnded>(&mut app),
            [DialogueEnded { id, reason }]
        );
        assert!(!view(&app).is_playing());
        assert_eq!(view(&app).view, Some(View::Terminated(1)));
    }

    #[test]
    fn args_changes_are_forwarded_with_the_dialogue_id() {
        let mut app = app();
        let data = RawDialogueData::new(HP).args(r#"{"hp": 10}"#);
        send(&mut app, DialogueCommand::Play(data));
        app.update();
        let id = view(&app).id.expect("dialogue must be playing");

        send(&mut app, Input::Skip);
        app.update();
        send(&mut app, Input::Confirm);
        app.update();

        let changed = drain::<DialogueArgsChanged>(&mut app);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].id, id);
        assert_eq!(changed[0].changes.len(), 1);
    }

    #[test]
    fn replacing_keeps_event_order() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();

        let started = drain::<DialogueStarted>(&mut app);
        let ended = drain::<DialogueEnded>(&mut app);
        assert_eq!(started.len(), 2);
        assert_eq!(
            ended,
            [DialogueEnded {
                id: started[0].id,
                reason: EndReason::Replaced
            }]
        );
        assert_eq!(view(&app).id, Some(started[1].id));
    }

    #[test]
    fn stop_clears_the_view() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();
        send(&mut app, DialogueCommand::Stop);
        app.update();

        assert_eq!(*view(&app), DialogueView::default());
        let [DialogueEnded { reason, .. }] = drain::<DialogueEnded>(&mut app)[..] else {
            panic!("the dialogue must end once");
        };
        assert_eq!(reason, EndReason::Stopped);
    }

    #[test]
    fn invalid_dialogue_reports_an_error() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new("nodes: [")),
        );
        app.update();

        assert_eq!(drain::<DialogueError>(&mut app).len(), 1);
        assert!(drain::<DialogueStarted>(&mut app).is_empty());
        assert_eq!(*view(&app), DialogueView::default());
    }

    #[test]
    fn pausing_virtual_time_pauses_the_dialogue() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        app.update();
        assert!(view(&app).paused);

        // 止まっている間の入力は捨てられる
        send(&mut app, Input::Select(1));
        app.update();
        assert!(drain::<DialogueEnded>(&mut app).is_empty());
        assert!(view(&app).selectable_list.is_some());

        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        app.update();
        assert!(!view(&app).paused);
        send(&mut app, Input::Select(1));
        app.update();
        let ended: Vec<_> = drain::<DialogueEnded>(&mut app)
            .into_iter()
            .map(|e| e.reason)
            .collect();
        assert_eq!(ended, [EndReason::Finished { exit_code: 1 }]);
    }

    const SHORT_TIMED_CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
    options:
      timeout: 0.1
"#;

    #[test]
    fn pausing_virtual_time_stops_choice_timeouts() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(SHORT_TIMED_CHOICE)),
        );
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().pause();
        // 止まっている間は時間が進まないので、時間切れにならない
        for _ in 0..20 {
            app.update();
        }
        assert!(drain::<DialogueChoiceTimedOut>(&mut app).is_empty());
        assert!(view(&app).is_playing());
    }

    #[test]
    fn disabled_plugin_discards_commands() {
        let mut app = app();
        app.insert_resource(DiavoloSettings {
            enabled: false,
            ..default()
        });
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );
        app.update();
        app.insert_resource(DiavoloSettings {
            enabled: true,
            ..default()
        });
        app.update();

        assert!(drain::<DialogueStarted>(&mut app).is_empty());
        assert!(!view(&app).is_playing());
    }

    const TIMED_CHOICE: &str = r#"
nodes:
  main:
  - choice:
      a: A
      b: B
    options:
      default: b
      timeout: 0.05
  - if: prev.selected === 'b'
    exit: 1
  - exit: 2
"#;

    #[test]
    fn choice_timeout_is_forwarded_with_text_and_advanced() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(TIMED_CHOICE)),
        );
        let mut timed_out = Vec::new();
        let mut ended = Vec::new();
        for _ in 0..10 {
            app.update();
            // AutoAdvance では時間切れの選択肢は表示に現れない
            assert!(!matches!(&view(&app).view, Some(View::Choice(c)) if c.is_expired()));
            timed_out.extend(drain::<DialogueChoiceTimedOut>(&mut app));
            ended.extend(drain::<DialogueEnded>(&mut app));
        }
        let [DialogueEnded { id, reason }] = ended[..] else {
            panic!("the dialogue must end exactly once");
        };
        assert_eq!(reason, EndReason::Finished { exit_code: 1 });
        assert_eq!(
            timed_out,
            [DialogueChoiceTimedOut {
                id,
                key: ChoiceKey::new("b"),
                text: "B".to_owned(),
            }]
        );
    }

    #[test]
    fn choice_timeout_can_wait_and_be_changed_while_waiting() {
        let mut app = app();
        app.world_mut()
            .resource_mut::<DiavoloSettings>()
            .choice_timeout = ChoiceTimeout::WaitForInput;
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(TIMED_CHOICE)),
        );
        for _ in 0..10 {
            app.update();
        }
        // 時間切れのまま、決定を待っている
        assert!(drain::<DialogueEnded>(&mut app).is_empty());
        assert!(matches!(&view(&app).view, Some(View::Choice(c)) if c.is_expired()));
        assert!(view(&app).selectable_list.is_none());

        // AutoAdvance (既定) に戻すと、次のフレームで既定の選択肢 (b) で進む
        app.world_mut()
            .resource_mut::<DiavoloSettings>()
            .choice_timeout = ChoiceTimeout::AutoAdvance;
        app.update();
        let ended: Vec<_> = drain::<DialogueEnded>(&mut app)
            .into_iter()
            .map(|e| e.reason)
            .collect();
        assert_eq!(ended, [EndReason::Finished { exit_code: 1 }]);
    }

    #[test]
    fn waiting_choice_advances_on_advance_input() {
        let mut app = app();
        app.world_mut()
            .resource_mut::<DiavoloSettings>()
            .choice_timeout = ChoiceTimeout::WaitForInput;
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(TIMED_CHOICE)),
        );
        for _ in 0..10 {
            app.update();
        }
        assert!(matches!(view(&app).accept_input(), Some(Input::Advance)));
        send(&mut app, Input::Advance);
        app.update();
        let ended: Vec<_> = drain::<DialogueEnded>(&mut app)
            .into_iter()
            .map(|e| e.reason)
            .collect();
        assert_eq!(ended, [EndReason::Finished { exit_code: 1 }]);
    }

    const BACK_TO_BACK_TIMEOUTS: &str = r#"
nodes:
  main:
  - choice:
      a: First A
    options:
      timeout: 0.05
  - choice:
      c: Second C
      d: Second D
    options:
      default: d
      timeout: 0
  - if: prev.selected === 'd'
    exit: 3
"#;

    #[test]
    fn back_to_back_timeouts_are_advanced_in_one_frame() {
        let mut app = app();
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(BACK_TO_BACK_TIMEOUTS)),
        );
        let mut frames = 0;
        let (timed_out, ended) = loop {
            app.update();
            frames += 1;
            let timed_out = drain::<DialogueChoiceTimedOut>(&mut app);
            if !timed_out.is_empty() {
                break (timed_out, drain::<DialogueEnded>(&mut app));
            }
            assert!(frames < 10, "the first choice must time out");
        };
        let texts: Vec<_> = timed_out.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["First A", "Second D"]);
        let reasons: Vec<_> = ended.iter().map(|e| e.reason).collect();
        assert_eq!(reasons, [EndReason::Finished { exit_code: 3 }]);
    }
}
