//! feature `input` の結合テスト。`ButtonInput<KeyCode>` を直接操作してキー入力を再現する。
#![cfg(feature = "input")]

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_diavolo::prelude::*;
use bevy_diavolo::{DiavoloSystems, FastForwardMode};
use std::time::Duration;

const MESSAGE: &str = r#"
nodes:
  main:
  - message: The quick brown fox jumps over the lazy dog, again and again and again.
  - exit: 3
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

const CONFIRM: &str = r#"
nodes:
  main:
  - confirm: OK?
  - if: prev.approved
    exit: 1
  - exit: 2
"#;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        DiavoloPlugin::default(),
        DiavoloInputPlugin::default(),
    ))
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<Sent>()
    .add_systems(Update, record.after(DiavoloSystems::Update))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.update();
    app
}

fn play(app: &mut App, source: &str) {
    app.world_mut()
        .write_message(DialogueCommand::Play(RawDialogueData::new(source)));
    app.update();
}

fn keys(app: &mut App) -> Mut<'_, ButtonInput<KeyCode>> {
    app.world_mut().resource_mut::<ButtonInput<KeyCode>>()
}

/// プラグインが送った操作と、終わった会話の終了コード。
#[derive(Resource, Default)]
struct Sent {
    fast_forward_toggles: usize,
    exit_codes: Vec<u8>,
}

fn record(
    mut sent: ResMut<Sent>,
    mut commands: MessageReader<DialogueCommand>,
    mut ended: MessageReader<DialogueEnded>,
) {
    sent.fast_forward_toggles += (commands.read())
        .filter(|c| matches!(c, DialogueCommand::Input(Input::ToggleFastForward)))
        .count();
    for ended in ended.read() {
        if let EndReason::Finished { exit_code } = ended.reason {
            sent.exit_codes.push(exit_code);
        }
    }
}

/// `InputPlugin` と同じく、フレームごとに just_pressed / just_released を消して進める。
fn frame(app: &mut App) {
    app.update();
    keys(app).clear();
}

/// 1 フレームだけ押して離す。
fn tap(app: &mut App, key: KeyCode) {
    keys(app).press(key);
    frame(app);
    keys(app).release(key);
    frame(app);
}

fn exit_code(app: &mut App) -> Option<u8> {
    app.world_mut().resource_mut::<Sent>().exit_codes.pop()
}

fn fast_forward_toggles(app: &mut App) -> usize {
    std::mem::take(&mut app.world_mut().resource_mut::<Sent>().fast_forward_toggles)
}

#[test]
fn accept_skips_typing_then_advances() {
    let mut app = app();
    play(&mut app, MESSAGE);
    let typing = |app: &App| {
        let view = app.world().resource::<DialogueView>();
        view.view.as_ref().and_then(View::message).map(str::len)
    };
    assert!(
        typing(&app).unwrap() < MESSAGE.len() / 2,
        "the message must be typing"
    );

    // 1 回目は全文表示、2 回目で次へ進んで終わる
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), None);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), Some(3));
}

#[test]
fn arrows_move_the_cursor_and_accept_confirms() {
    let mut app = app();
    play(&mut app, CHOICE);
    tap(&mut app, KeyCode::ArrowDown);
    let view = app.world().resource::<DialogueView>();
    assert_eq!(view.selectable_list.as_ref().unwrap().selected(), Some(1));

    tap(&mut app, KeyCode::Space);
    assert_eq!(exit_code(&mut app), Some(1));
}

#[test]
fn confirm_is_answered_after_its_message() {
    let mut app = app();
    play(&mut app, CONFIRM);
    tap(&mut app, KeyCode::Enter); // 文字送りを飛ばす
    tap(&mut app, KeyCode::ArrowRight); // 「いいえ」
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), Some(2));
}

#[test]
fn holding_fast_forward_toggles_on_press_and_release() {
    let mut app = app();
    play(&mut app, MESSAGE);
    fast_forward_toggles(&mut app);

    keys(&mut app).press(KeyCode::ControlLeft);
    for _ in 0..3 {
        frame(&mut app);
    }
    assert_eq!(fast_forward_toggles(&mut app), 1);

    keys(&mut app).release(KeyCode::ControlLeft);
    frame(&mut app);
    assert_eq!(fast_forward_toggles(&mut app), 1);
}

#[test]
fn toggle_mode_toggles_on_each_press() {
    let mut app = app();
    app.world_mut()
        .resource_mut::<DialogueBindings>()
        .fast_forward_mode = FastForwardMode::Toggle;
    play(&mut app, MESSAGE);
    fast_forward_toggles(&mut app);

    tap(&mut app, KeyCode::ControlLeft);
    tap(&mut app, KeyCode::ControlLeft);
    assert_eq!(fast_forward_toggles(&mut app), 2);
}

#[test]
fn nothing_is_sent_when_disabled_or_without_dialogue() {
    let mut app = app();
    // 会話が無いとき
    tap(&mut app, KeyCode::Enter);
    tap(&mut app, KeyCode::ControlLeft);
    assert_eq!(fast_forward_toggles(&mut app), 0);
    assert_eq!(exit_code(&mut app), None);

    // 割り当てを無効にしたとき
    play(&mut app, CHOICE);
    app.world_mut().resource_mut::<DialogueBindings>().enabled = false;
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(exit_code(&mut app), None);
    let view = app.world().resource::<DialogueView>();
    assert_eq!(view.selectable_list.as_ref().unwrap().selected(), Some(0));
}
