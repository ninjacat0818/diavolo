//! 会話ファイルを Bevy のアセットとして扱う (feature `asset`)。

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext, LoadState};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use diavolo_player::RawDialogueData;

/// 会話ファイル (YAML / JSON) のアセット。
///
/// 拡張子が `.dialogue.yml` / `.dialogue.yaml` / `.dialogue.json` のファイルは
/// [`AssetServer::load`] で読み込める。ローダーは読み込み時に会話をパース・検証するので、
/// 書式の誤りはアセットの読み込み失敗として報告される。
#[derive(Asset, TypePath, Debug, Clone, PartialEq, Eq)]
pub struct DialogueAsset {
    /// 会話ファイルの内容。
    pub source: String,
}

impl DialogueAsset {
    /// `source` をパース・検証してアセットにする。
    pub fn parse(source: impl Into<String>) -> Result<Self, DialogueLoaderError> {
        let source = source.into();
        source
            .parse::<diavolo_player::Dialogue>()
            .map_err(|e| DialogueLoaderError::Parse(e.to_string()))?;
        Ok(Self { source })
    }
}

/// [`DialogueAsset`] のローダー。
#[derive(Debug, Default, TypePath)]
pub struct DialogueLoader;

/// [`DialogueLoader`] の読み込みエラー。
#[derive(Debug, thiserror::Error)]
pub enum DialogueLoaderError {
    #[error("failed to read the dialogue file: {0}")]
    Io(#[from] std::io::Error),
    #[error("the dialogue file is not valid UTF-8: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("failed to parse the dialogue: {0}")]
    Parse(String),
}

impl AssetLoader for DialogueLoader {
    type Asset = DialogueAsset;
    type Settings = ();
    type Error = DialogueLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _load_context: &mut LoadContext<'_>,
    ) -> Result<DialogueAsset, DialogueLoaderError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        DialogueAsset::parse(String::from_utf8(bytes)?)
    }

    fn extensions(&self) -> &[&str] {
        &["dialogue.yml", "dialogue.yaml", "dialogue.json"]
    }
}

/// [`DialogueCommand::PlayAsset`](crate::DialogueCommand::PlayAsset) で再生する会話と、
/// その文脈。[`RawDialogueData`] の、会話の内容をアセットにしたもの。
#[derive(Debug, Clone, PartialEq)]
pub struct AssetDialogueData {
    pub dialogue: Handle<DialogueAsset>,
    /// Actors as a JSON array string.
    pub actors: Option<String>,
    /// Args as a JSON object string.
    pub args: Option<String>,
    /// Whether to enable the system actor. `None` keeps the default.
    pub system_actor: Option<bool>,
}

impl AssetDialogueData {
    pub fn new(dialogue: Handle<DialogueAsset>) -> Self {
        Self {
            dialogue,
            actors: None,
            args: None,
            system_actor: None,
        }
    }

    /// Sets the actors (a JSON array string).
    pub fn actors(mut self, actors: impl Into<String>) -> Self {
        self.actors = Some(actors.into());
        self
    }

    /// Sets the args (a JSON object string).
    pub fn args(mut self, args: impl Into<String>) -> Self {
        self.args = Some(args.into());
        self
    }

    /// Enables or disables the system actor.
    pub fn system_actor(mut self, enabled: bool) -> Self {
        self.system_actor = Some(enabled);
        self
    }
}

/// [`AssetDialogueData`] を再生できる状態か。
pub(crate) enum Resolved {
    Ready(RawDialogueData),
    /// まだ読み込まれていない。
    Pending,
    Failed(String),
}

/// 再生するアセットを引くためのシステムパラメータ。
#[derive(SystemParam)]
pub(crate) struct DialogueAssets<'w> {
    assets: Option<Res<'w, Assets<DialogueAsset>>>,
    server: Option<Res<'w, AssetServer>>,
}

impl DialogueAssets<'_> {
    pub(crate) fn resolve(&self, data: &AssetDialogueData) -> Resolved {
        if let Some(asset) = self.assets.as_ref().and_then(|a| a.get(&data.dialogue)) {
            return Resolved::Ready(RawDialogueData {
                raw_dialogue: asset.source.clone(),
                actors: data.actors.clone(),
                args: data.args.clone(),
                system_actor: data.system_actor,
            });
        }
        let state = self
            .server
            .as_ref()
            .and_then(|server| server.get_load_state(&data.dialogue));
        match state {
            Some(LoadState::Failed(error)) => Resolved::Failed(format!(
                "failed to load dialogue asset {:?}: {error}",
                data.dialogue.path()
            )),
            // 読み込み済みでも `Assets` に入るのは次のフレームのことがある。
            Some(LoadState::NotLoaded | LoadState::Loading | LoadState::Loaded) => {
                Resolved::Pending
            }
            // サーバーが知らないハンドル (`Assets::add` 以外で作られた、削除されたなど) は
            // いつまで待っても読み込まれない。
            None => Resolved::Failed(format!(
                "dialogue asset {:?} does not exist",
                data.dialogue.id()
            )),
        }
    }
}
