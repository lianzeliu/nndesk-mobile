//! 移动端跨语言安全密钥库（Android Keystore / iOS Keychain）主密钥提供器适配层、移动端补充偏好存储。
//!
//! @author kongweiguang

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use nndesk_infrastructure::{InfraError, MasterKeyProvider};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{
    error::MobileError,
    types::{MobileInteractionMode, MobileMasterKeyProvider, MobileQualityPreset},
};

/// Vault 主密钥固定字节长度（256-bit）。
const MASTER_KEY_LEN: usize = 32;

/// 将 UniFFI 注入的 `MobileMasterKeyProvider`（底层由 Android Keystore 或 iOS Keychain 安全封装）
/// 适配为 `nndesk-infrastructure::MasterKeyProvider`。
pub struct ForeignKeystoreMasterKeyAdapter {
    foreign: Arc<dyn MobileMasterKeyProvider>,
}

impl ForeignKeystoreMasterKeyAdapter {
    /// 包装外层宿主语言注入的主密钥提供器。
    pub fn new(foreign: Arc<dyn MobileMasterKeyProvider>) -> Self {
        Self { foreign }
    }
}

impl MasterKeyProvider for ForeignKeystoreMasterKeyAdapter {
    /// 从宿主安全密钥库读取解封后的 32 字节主密钥并立即装入 `Zeroizing` 擦除容器。
    fn load_master_key(&self) -> Result<Option<Zeroizing<[u8; MASTER_KEY_LEN]>>, InfraError> {
        let Some(raw) = self.foreign.load_master_key() else {
            return Ok(None);
        };
        let raw = Zeroizing::new(raw);
        if raw.len() != MASTER_KEY_LEN {
            return Err(InfraError::VaultCorrupt {
                reason: format!(
                    "宿主安全密钥库返回的主密钥长度异常：期望 {MASTER_KEY_LEN} 字节，实际 {} 字节",
                    raw.len()
                ),
            });
        }
        let mut key = Zeroizing::new([0u8; MASTER_KEY_LEN]);
        key.copy_from_slice(&raw);
        Ok(Some(key))
    }

    /// 将 32 字节主密钥交给宿主安全密钥库加密封装落盘，并在写入后回读校验确保未静默丢写。
    fn store_master_key(&self, key: &[u8; MASTER_KEY_LEN]) -> Result<(), InfraError> {
        self.foreign.store_master_key(key.to_vec());
        match self.foreign.load_master_key() {
            Some(roundtrip) => {
                let roundtrip = Zeroizing::new(roundtrip);
                if roundtrip.as_slice() == key.as_slice() {
                    Ok(())
                } else {
                    Err(InfraError::Keyring {
                        reason: "宿主安全密钥库主密钥回读校验不一致".to_owned(),
                    })
                }
            }
            None => Err(InfraError::Keyring {
                reason: "宿主安全密钥库未能持久化主密钥".to_owned(),
            }),
        }
    }

    /// 删除宿主安全密钥库中保存的主密钥记录。
    fn delete_master_key(&self) -> Result<(), InfraError> {
        self.foreign.delete_master_key();
        Ok(())
    }

    fn provider_name(&self) -> &'static str {
        "mobile-keystore-foreign"
    }
}

/// 账号同步主机（只读内存列表，不落本地设备库）的本地覆盖项：
/// 改名/收藏/删除（隐藏）只能存本机，服务端与本地设备库都不写。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedDeviceOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// 同步覆盖项键：优先自定义 ID（主机删配置重生成换 endpoint 后改名/收藏/隐藏仍跟随），
/// 无自定义 ID 时退回 endpoint。
pub fn synced_override_key(custom_alias: Option<&str>, endpoint_id: &str) -> String {
    match custom_alias.map(str::trim).filter(|a| !a.is_empty()) {
        Some(alias) => format!("alias:{}", alias.to_ascii_lowercase()),
        None => format!("ep:{}", endpoint_id.trim().to_ascii_lowercase()),
    }
}

/// 补充保存移动端专属 UI 偏好（不改动桌面共享 `settings.toml` schema，避免双端 schema 分叉）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MobileExtraPrefs {
    pub default_interaction_mode: String,
    pub default_quality_preset: String,
    pub default_landscape: bool,
    pub auto_read_clipboard_assist: bool,
    pub custom_relay_urls: Vec<String>,
    #[serde(default)]
    pub access_key: String,
    /// 同步主机本地覆盖名单（键见 `synced_override_key`）。
    #[serde(default)]
    pub synced_overrides: BTreeMap<String, SyncedDeviceOverride>,
}

impl Default for MobileExtraPrefs {
    fn default() -> Self {
        Self {
            default_interaction_mode: "mouse_pointer".to_owned(),
            default_quality_preset: "auto".to_owned(),
            default_landscape: true,
            auto_read_clipboard_assist: false,
            custom_relay_urls: Vec::new(),
            access_key: String::new(),
            synced_overrides: BTreeMap::new(),
        }
    }
}

impl MobileExtraPrefs {
    /// 从数据根目录读取移动端专属偏好，文件不存在或损坏时安全回退默认值。
    pub fn load(data_root: &Path) -> Self {
        let path = Self::file_path(data_root);
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default()
    }

    /// 原子保存移动端专属偏好。
    pub fn save(&self, data_root: &Path) -> Result<(), MobileError> {
        let path = Self::file_path(data_root);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| MobileError::storage(format!("创建偏好目录失败：{err}")))?;
        }
        let payload = serde_json::to_vec_pretty(self)
            .map_err(|err| MobileError::storage(format!("序列化移动端偏好失败：{err}")))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, payload)
            .map_err(|err| MobileError::storage(format!("写入移动端偏好临时文件失败：{err}")))?;
        fs::rename(&tmp, &path)
            .map_err(|err| MobileError::storage(format!("保存移动端偏好文件失败：{err}")))
    }

    /// 解析保存的操控模式枚举（完整覆盖指针、触屏、触控滚动与只读观看四态）。
    pub fn interaction_mode(&self) -> MobileInteractionMode {
        match self.default_interaction_mode.as_str() {
            "direct_touch" => MobileInteractionMode::DirectTouch,
            "touch_scroll" => MobileInteractionMode::TouchScroll,
            "view_only" => MobileInteractionMode::ViewOnly,
            _ => MobileInteractionMode::MousePointer,
        }
    }

    /// 写入操控模式字符串标签（保证 `TouchScroll` 1:1 落盘，绝不退化为 `DirectTouch`）。
    pub fn set_interaction_mode(&mut self, mode: MobileInteractionMode) {
        self.default_interaction_mode = match mode {
            MobileInteractionMode::MousePointer => "mouse_pointer",
            MobileInteractionMode::DirectTouch => "direct_touch",
            MobileInteractionMode::TouchScroll => "touch_scroll",
            MobileInteractionMode::ViewOnly => "view_only",
        }
        .to_owned();
    }

    /// 解析保存的画质预设枚举。
    pub fn quality_preset(&self) -> MobileQualityPreset {
        match self.default_quality_preset.as_str() {
            "ultra" => MobileQualityPreset::Ultra,
            "high" => MobileQualityPreset::High,
            "smooth" => MobileQualityPreset::Smooth,
            _ => MobileQualityPreset::Auto,
        }
    }

    /// 写入画质预设字符串标签。
    pub fn set_quality_preset(&mut self, preset: MobileQualityPreset) {
        self.default_quality_preset = match preset {
            MobileQualityPreset::Auto => "auto",
            MobileQualityPreset::Ultra => "ultra",
            MobileQualityPreset::High => "high",
            MobileQualityPreset::Smooth => "smooth",
        }
        .to_owned();
    }

    fn file_path(data_root: &Path) -> PathBuf {
        data_root.join("mobile_prefs.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_key_prefers_alias_case_insensitive() {
        assert_eq!(synced_override_key(Some(" AbC "), "ep1"), "alias:abc");
        assert_eq!(synced_override_key(Some("  "), "EP1"), "ep:ep1");
        assert_eq!(synced_override_key(None, "ep1"), "ep:ep1");
    }

    #[test]
    fn prefs_without_overrides_field_still_load() {
        let raw = r#"{"default_interaction_mode":"mouse_pointer","default_quality_preset":"auto","default_landscape":true,"auto_read_clipboard_assist":false,"custom_relay_urls":[],"access_key":"k"}"#;
        let prefs: MobileExtraPrefs = serde_json::from_str(raw).unwrap();
        assert!(prefs.synced_overrides.is_empty());
    }
}
