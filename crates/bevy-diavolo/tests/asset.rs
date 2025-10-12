//! feature `asset` の結合テスト。`tests/assets` の会話ファイルを実際に読み込む。
#![cfg(feature = "asset")]

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy_diavolo::prelude::*;
use std::time::Duration;

const CHOICE: &str = include_str!("assets/choice.dialogue.yml");

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets").into(),
            ..default()
        },
        DiavoloPlugin::default(),
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.update();
    app
}

fn send(app: &mut App, command: impl Into<DialogueCommand>) {
    app.world_mut().write_message(command.into());
}

/// 読み込みは別スレッドで進むので、`done` が真になるまでフレームを回す。
fn update_until(app: &mut App, mut done: impl FnMut(&mut App) -> bool) {
    for _ in 0..1000 {
        app.update();
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timed out");
}

fn drain<M: Message + Clone>(app: &mut App) -> Vec<M> {
    app.world_mut()
        .resource_mut::<Messages<M>>()
        .drain()
        .collect()
}

fn load(app: &App, path: &str) -> Handle<DialogueAsset> {
    app.world().resource::<AssetServer>().load(path.to_owned())
}

#[test]
fn added_asset_plays_immediately() {
    let mut app = app();
    let handle = app
        .world_mut()
        .resource_mut::<Assets<DialogueAsset>>()
        .add(DialogueAsset::parse(CHOICE).unwrap());
    send(
        &mut app,
        DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
    );
    app.update();

    assert_eq!(drain::<DialogueStarted>(&mut app).len(), 1);
    let view = app.world().resource::<DialogueView>();
    assert_eq!(view.selectable_list.as_ref().unwrap().texts(), ["A", "B"]);
}

#[test]
fn loaded_file_plays_and_later_commands_wait_for_it() {
    let mut app = app();
    let handle = load(&app, "choice.dialogue.yml");
    send(
        &mut app,
        DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
    );
    // 読み込み中に送った Stop は、再生が始まるまで待たされる
    send(&mut app, DialogueCommand::Stop);

    let mut started = Vec::new();
    update_until(&mut app, |app| {
        started.extend(drain::<DialogueStarted>(app));
        !started.is_empty()
    });
    let [DialogueStarted { id }] = started[..] else {
        panic!("exactly one dialogue must start");
    };
    let ended = drain::<DialogueEnded>(&mut app);
    assert_eq!(
        ended,
        [DialogueEnded {
            id,
            reason: EndReason::Stopped
        }]
    );
}

#[test]
fn args_are_passed_with_the_asset() {
    let mut app = app();
    let source =
        "args:\n  hp: integer\nnodes:\n  main:\n  - if: hp === 7\n    exit: 1\n  - exit: 2";
    let handle = app
        .world_mut()
        .resource_mut::<Assets<DialogueAsset>>()
        .add(DialogueAsset::parse(source).unwrap());
    let data = AssetDialogueData::new(handle).args(r#"{"hp": 7}"#);
    send(&mut app, DialogueCommand::PlayAsset(data));
    app.update();

    let [DialogueEnded { reason, .. }] = drain::<DialogueEnded>(&mut app)[..] else {
        panic!("the dialogue must finish");
    };
    assert_eq!(reason, EndReason::Finished { exit_code: 1 });
}

#[test]
fn load_failures_are_reported_and_the_queue_moves_on() {
    for path in ["missing.dialogue.yml", "broken.dialogue.yml"] {
        let mut app = app();
        let handle = load(&app, path);
        send(
            &mut app,
            DialogueCommand::PlayAsset(AssetDialogueData::new(handle)),
        );
        send(
            &mut app,
            DialogueCommand::Play(RawDialogueData::new(CHOICE)),
        );

        let mut errors = Vec::new();
        update_until(&mut app, |app| {
            errors.extend(drain::<DialogueError>(app));
            !errors.is_empty()
        });
        assert_eq!(errors.len(), 1, "{path}: {errors:?}");
        // 失敗した操作の後ろの操作は処理される
        assert_eq!(drain::<DialogueStarted>(&mut app).len(), 1, "{path}");
    }
}

#[test]
fn parse_rejects_invalid_dialogues() {
    assert!(DialogueAsset::parse("nodes: [").is_err());
    assert!(DialogueAsset::parse(CHOICE).is_ok());
}

#[test]
fn asset_plugin_added_later_is_registered_on_finish() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        DiavoloPlugin::default(),
        AssetPlugin::default(),
    ));
    assert!(!app.world().contains_resource::<Assets<DialogueAsset>>());
    app.finish();
    assert!(app.world().contains_resource::<Assets<DialogueAsset>>());
}

/// `examples/ui.rs` の会話を最後まで進める: ポーションを買って帰る。
#[test]
fn example_shop_dialogue_plays() {
    let mut app = app();
    let source = include_str!("../assets/dialogues/shop.dialogue.yml");
    let data = RawDialogueData::new(source).args(r#"{"player_name": "Alex", "gold": 100}"#);
    let data = RawDialogueData {
        actors: Some(r#"[{"name": "Alex"}, {"name": "Shopkeeper"}]"#.into()),
        ..data
    };
    send(&mut app, DialogueCommand::Play(data));
    app.update();

    // 何をするかは表示に任せ、決定と選択だけで進める
    let mut gold = Vec::new();
    let mut steps = vec![Input::Select(0), Input::Select(0), Input::Select(2)].into_iter();
    for _ in 0..100 {
        let view = app.world().resource::<DialogueView>().clone();
        if !view.is_playing() {
            break;
        }
        let input = match view.selectable_list {
            Some(_) => steps.next().expect("no more steps"),
            None => view.accept_input().expect("something to accept"),
        };
        send(&mut app, input);
        app.update();
        for changed in drain::<DialogueArgsChanged>(&mut app) {
            gold.extend(changed.changes.iter().map(|c| c.new.clone()));
        }
    }
    let [DialogueEnded { reason, .. }] = drain::<DialogueEnded>(&mut app)[..] else {
        panic!("the dialogue must finish");
    };
    assert_eq!(reason, EndReason::Finished { exit_code: 0 });
    assert_eq!(gold, [serde_json::json!(70)]);
}
