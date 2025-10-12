//! bevy_ui で会話を表示・操作する例。
//!
//! ```sh
//! cargo run -p bevy-diavolo --example ui --features examples
//! ```
//!
//! - Enter / Space / 画面のクリック: 文字送りを飛ばす・次へ・決定
//! - 上下キー / マウスオーバー: 選択肢のカーソル移動、クリック: その選択肢に決定
//! - Ctrl (押している間): 早送り
//! - P: ポーズ切り替え (`Time<Virtual>` を止める。会話もゲームと一緒に止まる)、R: 最初から (今の所持金で) やり直し
//! - 選択肢を 15 秒放っておくと既定の選択肢 (Leave) で進み、`DialogueChoiceTimedOut` を受けて
//!   「Time's up!」を少しの間出す
//!
//! 会話 (`assets/dialogues/shop.dialogue.yml`) が所持金 `gold` を変えると
//! `DialogueArgsChanged` で受け取ってゲーム側の `Gold` に反映し、やり直すときは `Gold` を
//! args として会話に渡す。

use bevy::picking::events::{PointerClick, PointerOver};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy_diavolo::prelude::*;

const ACTORS: &str = r#"[{"name": "Alex"}, {"name": "Shopkeeper"}]"#;
const PLAYER_NAME: &str = "Alex";

const BOX_COLOR: Color = Color::srgba(0.05, 0.05, 0.1, 0.9);
const CHOICE_COLOR: Color = Color::srgb(0.15, 0.15, 0.22);
const SELECTED_COLOR: Color = Color::srgb(0.3, 0.3, 0.5);
const SPEAKER_COLOR: Color = Color::srgb(1.0, 0.8, 0.4);
const DIM_COLOR: Color = Color::srgb(0.6, 0.6, 0.7);
const TIME_UP_COLOR: Color = Color::srgb(1.0, 0.45, 0.4);
/// 「Time's up!」を出しておく秒数。
const TIME_UP_SECONDS: f32 = 2.0;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins,
            DiavoloPlugin::default(),
            DiavoloInputPlugin::default(),
        ))
        .insert_resource(Gold(100))
        .add_systems(Startup, (setup, start).chain())
        .add_systems(
            Update,
            (
                hotkeys.before(DiavoloSystems::Update),
                (
                    sync_gold,
                    draw_gold,
                    draw_message,
                    draw_choices,
                    draw_status,
                    show_errors,
                    show_time_up,
                )
                    .chain()
                    .after(DiavoloSystems::Update),
            ),
        )
        .run();
}

/// ゲーム側の所持金。会話の `gold` arg と同期する。
#[derive(Resource)]
struct Gold(i64);

#[derive(Resource)]
struct ShopDialogue(Handle<DialogueAsset>);

#[derive(Component)]
struct GoldText;

#[derive(Component)]
struct DialogueBox;

#[derive(Component)]
struct SpeakerText;

#[derive(Component)]
struct MessageText;

#[derive(Component)]
struct ChoiceList;

/// 選択肢の項目と、そのインデックス。
#[derive(Component)]
struct ChoiceItem(usize);

#[derive(Component)]
struct StatusText;

/// 選択肢の時間切れを知らせる表示。`Timer` が切れたら消す。
#[derive(Component)]
struct TimeUpText(Timer);

fn text(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(value),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(Camera2d);
    commands.insert_resource(ShopDialogue(assets.load("dialogues/shop.dialogue.yml")));

    commands.spawn((
        Node {
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::all(px(24)),
            ..default()
        },
        children![
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(4),
                    ..default()
                },
                children![
                    (GoldText, text("", 24.0, SPEAKER_COLOR)),
                    text(
                        "Enter/Space/click: next   Up/Down: move   Ctrl: fast-forward   P: pause   R: restart",
                        16.0,
                        DIM_COLOR,
                    ),
                    (
                        TimeUpText(Timer::from_seconds(0.0, TimerMode::Once)),
                        text("", 22.0, TIME_UP_COLOR),
                    ),
                ],
            ),
            (
                DialogueBox,
                Node {
                    width: percent(100),
                    min_height: px(220),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(10),
                    padding: UiRect::all(px(20)),
                    border_radius: BorderRadius::all(px(12)),
                    ..default()
                },
                BackgroundColor(BOX_COLOR),
                children![
                    (SpeakerText, text("", 22.0, SPEAKER_COLOR)),
                    (MessageText, text("", 26.0, Color::WHITE)),
                    (
                        ChoiceList,
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: px(6),
                            ..default()
                        },
                    ),
                    (StatusText, text("", 16.0, DIM_COLOR)),
                ],
            ),
        ],
    ))
    .observe(click_screen);
}

/// 画面のクリックは決定キーと同じ (全画面のルートに付けるので、どこをクリックしてもよい)。
/// 選択肢は各項目のクリックで選ぶので、選択肢が出ている間は何もしない。
fn click_screen(
    click: On<PointerClick>,
    view: Res<DialogueView>,
    mut commands: MessageWriter<DialogueCommand>,
) {
    if click.button != PointerButton::Primary || view.selectable_list.is_some() {
        return;
    }
    if let Some(input) = view.accept_input() {
        commands.write(input.into());
    }
}

fn play(dialogue: &ShopDialogue, gold: &Gold) -> DialogueCommand {
    let args = format!(r#"{{"player_name": "{PLAYER_NAME}", "gold": {}}}"#, gold.0);
    DialogueCommand::PlayAsset(
        AssetDialogueData::new(dialogue.0.clone())
            .actors(ACTORS)
            .args(args),
    )
}

fn start(
    dialogue: Res<ShopDialogue>,
    gold: Res<Gold>,
    mut commands: MessageWriter<DialogueCommand>,
) {
    commands.write(play(&dialogue, &gold));
}

fn hotkeys(
    keys: Res<ButtonInput<KeyCode>>,
    mut time: ResMut<Time<Virtual>>,
    dialogue: Res<ShopDialogue>,
    gold: Res<Gold>,
    mut commands: MessageWriter<DialogueCommand>,
) {
    if keys.just_pressed(KeyCode::KeyR) {
        commands.write(play(&dialogue, &gold));
    }
    // ゲーム全体のポーズ。仮想時間が止まると、会話の時間と入力も止まる。
    if keys.just_pressed(KeyCode::KeyP) {
        if time.is_paused() {
            time.unpause();
        } else {
            time.pause();
        }
    }
}

/// 会話が変えた `gold` をゲーム側に反映する。
fn sync_gold(mut changes: MessageReader<DialogueArgsChanged>, mut gold: ResMut<Gold>) {
    for change in changes.read().flat_map(|changed| &changed.changes) {
        if change.key == "gold"
            && let Some(value) = change.new.as_i64()
        {
            gold.0 = value;
        }
    }
}

fn draw_gold(gold: Res<Gold>, mut text: Single<&mut Text, With<GoldText>>) {
    if gold.is_changed() {
        text.0 = format!("Gold: {}", gold.0);
    }
}

fn draw_message(
    view: Res<DialogueView>,
    mut speaker: Single<&mut Text, (With<SpeakerText>, Without<MessageText>)>,
    mut message: Single<&mut Text, (With<MessageText>, Without<SpeakerText>)>,
) {
    if !view.is_changed() {
        return;
    }
    let shown = view.view.as_ref();
    speaker.0 = shown
        .and_then(|v| v.actor())
        .filter(|actor| !actor.is_system())
        .map(|actor| actor.name().to_owned())
        .unwrap_or_default();
    message.0 = shown
        .and_then(|v| v.message())
        .unwrap_or_default()
        .to_owned();
}

/// 選択肢の項目は、項目が変わったときだけ作り直し、カーソル位置は毎回塗り直す。
fn draw_choices(
    mut commands: Commands,
    view: Res<DialogueView>,
    list: Single<Entity, With<ChoiceList>>,
    mut items: Query<(&ChoiceItem, &mut BackgroundColor)>,
    mut shown: Local<Vec<String>>,
) {
    if !view.is_changed() {
        return;
    }
    let selectable = view.selectable_list.as_ref();
    let texts: Vec<String> = selectable
        .map(|list| list.texts().into_iter().map(str::to_owned).collect())
        .unwrap_or_default();
    let selected = selectable.and_then(SelectableList::selected);

    if *shown != texts {
        commands.entity(*list).despawn_related::<Children>();
        commands.entity(*list).with_children(|parent| {
            for (index, label) in texts.iter().enumerate() {
                let color = if Some(index) == selected { SELECTED_COLOR } else { CHOICE_COLOR };
                parent
                    .spawn((
                        ChoiceItem(index),
                        Node {
                            padding: UiRect::axes(px(16), px(8)),
                            border_radius: BorderRadius::all(px(6)),
                            ..default()
                        },
                        BackgroundColor(color),
                        children![text(label.clone(), 22.0, Color::WHITE)],
                    ))
                    .observe(move |_: On<PointerOver>, mut commands: MessageWriter<DialogueCommand>| {
                        commands.write(Input::Hover(index).into());
                    })
                    .observe(
                        move |mut click: On<PointerClick>,
                              mut commands: MessageWriter<DialogueCommand>| {
                            // メッセージ欄のクリック (決定) まで伝わらないようにする
                            click.propagate(false);
                            if click.button == PointerButton::Primary {
                                commands.write(Input::Select(index).into());
                            }
                        },
                    );
            }
        });
        *shown = texts;
        return;
    }

    for (item, mut background) in &mut items {
        background.0 = if Some(item.0) == selected {
            SELECTED_COLOR
        } else {
            CHOICE_COLOR
        };
    }
}

fn draw_status(view: Res<DialogueView>, mut status: Single<&mut Text, With<StatusText>>) {
    if !view.is_changed() {
        return;
    }
    status.0 = if view.paused {
        "Paused (P to resume)".to_owned()
    } else if let Some(View::Terminated(code)) = view.view.as_ref().filter(|_| !view.is_playing()) {
        format!("Finished with exit code {code}. Press R to shop again.")
    } else {
        match (view.view.as_ref(), view.accept_input()) {
            (Some(View::Choice(choice)), Some(Input::Confirm)) if choice.has_timeout() => {
                let seconds = choice.remaining_time().as_secs_f32().ceil();
                format!("Choose one ({seconds:.0}s left, then the default is picked)")
            }
            (_, Some(Input::Confirm)) => "Choose one".to_owned(),
            (_, Some(Input::Advance)) => "Click or press Enter to continue".to_owned(),
            _ => String::new(),
        }
    };
}

/// 会話の読み込みや操作の失敗 (`DialogueError`) を、ログと画面の両方に出す。
fn show_errors(
    mut errors: MessageReader<DialogueError>,
    mut status: Single<&mut Text, With<StatusText>>,
) {
    for error in errors.read() {
        error!("{}", error.message);
        status.0 = format!("Error: {}", error.message);
    }
}

/// 選択肢の時間切れ (`DialogueChoiceTimedOut`) を少しの間知らせる。既定の設定
/// (`ChoiceTimeout::AutoAdvance`) では会話はもう次の行へ進んでいて時間切れの選択肢自体は表示
/// されないので、選ばれた項目の文字はメッセージの `text` から取る。
fn show_time_up(
    time: Res<Time>,
    view: Res<DialogueView>,
    mut timed_out: MessageReader<DialogueChoiceTimedOut>,
    notice: Single<(&mut Text, &mut TimeUpText)>,
) {
    let (mut text, mut notice) = notice.into_inner();
    if let Some(event) = timed_out.read().last() {
        text.0 = format!("Time's up! Picked \"{}\".", event.text);
        notice.0 = Timer::from_seconds(TIME_UP_SECONDS, TimerMode::Once);
    } else if !view.paused && notice.0.tick(time.delta()).just_finished() {
        text.0.clear();
    }
}
