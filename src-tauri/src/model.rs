use serde::{Deserialize, Serialize};

/// 搜索/下载共用的歌曲行（原 songrow.leno 的行协议结构化）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    /// 时长（秒，字符串形态，保持与原行协议一致）
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub sizetext: String,
    #[serde(default)]
    pub bytes: i64,
    /// 音源：kuwo / netease / kugou / qq / yinyueku；空串按 kuwo 处理
    #[serde(default)]
    pub src: String,
    /// 搜索时第三方已经取回的直链（空串表示下载时现取）
    #[serde(default)]
    pub url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub desc: String,
}


