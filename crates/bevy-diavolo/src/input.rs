//! キーボード・マウス・ゲームパッドの標準の入力割り当て (feature `input`)。

use crate::{DialogueCommand, DialogueView, DiavoloSystems, Direction, Input, PlayId};
use bevy::prelude::*;

/// [`DialogueBindings`] のボタンを [`DialogueCommand`] に変えて送るプラグイン。
///
/// [`DiavoloPlugin`](crate::DiavoloPlugin) と一緒に追加する。入力は `InputPlugin`
/// (`DefaultPlugins` に含まれる) が集めたものを読む。ゲームパッドを使うには、Bevy の
/// `bevy_gilrs` などのバックエンドも必要。
///
/// 選択肢のクリックやホバーのように UI の配置に依存する入力は扱わないので、UI 側で
/// [`Input::Select`] / [`Input::Hover`] を送る。
#[derive(Debug, Clone, Default)]
pub struct DiavoloInputPlugin {
    /// 初期の割り当て。[`DialogueBindings`] リソースとして登録される。
    pub bindings: DialogueBindings,
}

impl Plugin for DiavoloInputPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.bindings.clone())
            .configure_sets(Update, DiavoloSystems::Input.before(DiavoloSystems::Update))
            .add_systems(Update, read_input.in_set(DiavoloSystems::Input));
    }
}

/// 会話の操作とボタンの割り当て。実行中に書き換えてよい。
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct DialogueBindings {
    /// `false` の間は入力を読まない (メニューを開いている間など)。
    pub enabled: bool,
    /// 決定。表示中のものに応じて、文字送り中なら全文表示 ([`Input::Skip`])、
    /// 選択肢・確認ならカーソル位置で決定 ([`Input::Confirm`])、それ以外は次へ
    /// ([`Input::Advance`]) になる。
    pub accept: Binding,
    /// カーソルを前の項目へ。
    pub previous: Binding,
    /// カーソルを次の項目へ。
    pub next: Binding,
    /// 早送り。[`DialogueBindings::fast_forward_mode`] で押している間か切り替えかを選ぶ。
    pub fast_forward: Binding,
    pub fast_forward_mode: FastForwardMode,
}

impl Default for DialogueBindings {
    /// キーボードとゲームパッドの一般的な割り当て。マウスは割り当てない (UI の
    /// クリックと重なるため)。
    fn default() -> Self {
        Self {
            enabled: true,
            accept: Binding::default()
                .keys([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space])
                .gamepad_buttons([GamepadButton::South]),
            previous: Binding::default()
                .keys([KeyCode::ArrowUp, KeyCode::ArrowLeft])
                .gamepad_buttons([GamepadButton::DPadUp, GamepadButton::DPadLeft]),
            next: Binding::default()
                .keys([KeyCode::ArrowDown, KeyCode::ArrowRight])
                .gamepad_buttons([GamepadButton::DPadDown, GamepadButton::DPadRight]),
            fast_forward: Binding::default()
                .keys([KeyCode::ControlLeft, KeyCode::ControlRight])
                .gamepad_buttons([GamepadButton::RightTrigger]),
            fast_forward_mode: FastForwardMode::Hold,
        }
    }
}

impl DialogueBindings {
    /// 何も割り当てていない状態。
    pub fn empty() -> Self {
        Self {
            enabled: true,
            accept: Binding::default(),
            previous: Binding::default(),
            next: Binding::default(),
            fast_forward: Binding::default(),
            fast_forward_mode: FastForwardMode::Hold,
        }
    }
}

/// 早送りボタンの扱い。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FastForwardMode {
    /// 押している間だけ早送りする。
    #[default]
    Hold,
    /// 押すたびに早送りを切り替える。
    Toggle,
}

/// 1 つの操作に割り当てたボタン。どれか 1 つが押されれば操作になる。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binding {
    pub keys: Vec<KeyCode>,
    pub mouse_buttons: Vec<MouseButton>,
    /// どのゲームパッドのボタンでもよい。
    pub gamepad_buttons: Vec<GamepadButton>,
}

impl Binding {
    pub fn keys(mut self, keys: impl IntoIterator<Item = KeyCode>) -> Self {
        self.keys.extend(keys);
        self
    }

    pub fn mouse_buttons(mut self, buttons: impl IntoIterator<Item = MouseButton>) -> Self {
        self.mouse_buttons.extend(buttons);
        self
    }

    pub fn gamepad_buttons(mut self, buttons: impl IntoIterator<Item = GamepadButton>) -> Self {
        self.gamepad_buttons.extend(buttons);
        self
    }
}

/// 今フレームのボタンの状態。入力のリソースが無ければ (`InputPlugin` が無いなど)、
/// その種類のボタンは押されていない扱い。
struct Buttons<'a> {
    keys: Option<&'a ButtonInput<KeyCode>>,
    mouse: Option<&'a ButtonInput<MouseButton>>,
    gamepads: Vec<&'a Gamepad>,
}

impl Buttons<'_> {
    fn just_pressed(&self, binding: &Binding) -> bool {
        self.keys
            .is_some_and(|k| k.any_just_pressed(binding.keys.iter().copied()))
            || self
                .mouse
                .is_some_and(|m| m.any_just_pressed(binding.mouse_buttons.iter().copied()))
            || self.gamepads.iter().any(|gamepad| {
                (binding.gamepad_buttons.iter()).any(|&button| gamepad.just_pressed(button))
            })
    }

    fn pressed(&self, binding: &Binding) -> bool {
        self.keys
            .is_some_and(|k| k.any_pressed(binding.keys.iter().copied()))
            || self
                .mouse
                .is_some_and(|m| m.any_pressed(binding.mouse_buttons.iter().copied()))
            || self.gamepads.iter().any(|gamepad| {
                (binding.gamepad_buttons.iter()).any(|&button| gamepad.pressed(button))
            })
    }
}

/// [`FastForwardMode::Hold`] で、早送りを始めた会話。その会話の間にボタンが離されたら
/// 早送りを止める。別の会話になっていたら、新しい会話は早送りしていないので何もしない。
#[derive(Default)]
struct HeldFastForward(Option<PlayId>);

fn read_input(
    bindings: Res<DialogueBindings>,
    view: Res<DialogueView>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    gamepads: Query<&Gamepad>,
    mut held: Local<HeldFastForward>,
    mut commands: MessageWriter<DialogueCommand>,
) {
    let Some(id) = view.id.filter(|_| bindings.enabled && !view.paused) else {
        return;
    };
    let buttons = Buttons {
        keys: keys.as_deref(),
        mouse: mouse.as_deref(),
        gamepads: gamepads.iter().collect(),
    };

    match bindings.fast_forward_mode {
        FastForwardMode::Toggle => {
            held.0 = None;
            if buttons.just_pressed(&bindings.fast_forward) {
                commands.write(Input::ToggleFastForward.into());
            }
        }
        FastForwardMode::Hold => {
            let pressed = buttons.pressed(&bindings.fast_forward);
            match held.0 {
                None if pressed => {
                    held.0 = Some(id);
                    commands.write(Input::ToggleFastForward.into());
                }
                Some(started) if !pressed || started != id => {
                    held.0 = None;
                    if started == id {
                        commands.write(Input::ToggleFastForward.into());
                    }
                }
                _ => {}
            }
        }
    }

    if buttons.just_pressed(&bindings.previous) {
        commands.write(Input::MoveCursor(Direction::Previous).into());
    }
    if buttons.just_pressed(&bindings.next) {
        commands.write(Input::MoveCursor(Direction::Next).into());
    }
    if buttons.just_pressed(&bindings.accept)
        && let Some(input) = view.accept_input()
    {
        commands.write(input.into());
    }
}
