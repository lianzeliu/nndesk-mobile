//! 远程协助口令（`nnd1:` 分享票据 / 节点 ID + 6 位临时 PIN）单框与剪贴板智能拆填器，
//! 以及受上限约束的最近连接胶囊持久化存储。
//!
//! @author kongweiguang

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Mutex,
};

use chrono::Utc;
use nndesk_application::directory::device_service::SHARE_TICKET_PREFIX;
use nndesk_domain::EndpointIdentity;
use nndesk_transport::parse_share_ticket;
use serde::{Deserialize, Serialize};

use crate::{
    error::MobileError,
    types::{MobileDeviceOs, MobileParsedAssistInput, MobileRecentPeer},
};

/// 最近连接历史记录最大保留条数，避免列表无限膨胀。
const MAX_RECENT_PEERS: usize = 20;

/// 校验并规范化自定义 ID（alias）：1–20 位，ASCII 字母/数字/`-`/`_`，首位不能为 `0`，
/// 统一小写（与服务端 `normalize_device_alias` 同规则）。不符合返回 `None`。
pub fn normalize_custom_alias(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 20 || trimmed.starts_with('0') {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

/// 从用户单框输入或剪贴板整段分享文案中智能提取 `nnd1:` 票据（或裸 `EndpointId`）与独立 6 位数字 PIN。
///
/// 设计约束：
/// - 必须先将 `nnd1:<base64url>` 或长节点 ID 词元整体剥离后再扫描剩余文本中的独立 6 位纯数字，
///   严禁把 Base64 载荷或节点公钥内部恰好连续出现的 6 位数字误判为临时 PIN！
#[uniffi::export]
pub fn parse_assist_input_standalone(raw_text: String) -> MobileParsedAssistInput {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return invalid_assist_result("请输入 nnd1: 协助口令或目标设备节点 ID");
    }

    let tokens: Vec<&str> = trimmed
        .split(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '，' | '。'
                        | '；'
                        | '、'
                        | ','
                        | ';'
                        | '|'
                        | '（'
                        | '）'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '【'
                        | '】'
                )
        })
        .filter(|s| !s.is_empty())
        .collect();

    let mut ticket_candidate: Option<(&str, usize)> = None;
    for (idx, &tok) in tokens.iter().enumerate() {
        let cleaned = strip_label_prefix(tok);
        if let Some(pos) = cleaned.find(SHARE_TICKET_PREFIX) {
            ticket_candidate = Some((&cleaned[pos..], idx));
            break;
        }
    }

    if ticket_candidate.is_none() {
        for (idx, &tok) in tokens.iter().enumerate() {
            let cleaned = strip_label_prefix(tok);
            // 真实 endpoint_id 远长于自定义 ID 上限 20 位；<=20 位按自定义 ID 处理
            if cleaned.len() > 20 && EndpointIdentity::parse(cleaned).is_ok() {
                ticket_candidate = Some((cleaned, idx));
                break;
            }
        }
    }

    let Some((raw_target, used_idx)) = ticket_candidate else {
        // 自定义 ID（1–20 位）：不是票据也不是 endpoint，连接时经服务端 resolve 解析。
        for (idx, &tok) in tokens.iter().enumerate() {
            if let Some(alias) = normalize_custom_alias(strip_label_prefix(tok)) {
                return MobileParsedAssistInput {
                    valid: true,
                    normalized_ticket: Some(alias),
                    endpoint_id: None,
                    device_name: None,
                    os: MobileDeviceOs::Unknown,
                    direct_addrs: Vec::new(),
                    relay_url: None,
                    extracted_pin: extract_standalone_six_digit_pin(&tokens, idx),
                    error_message: None,
                };
            }
        }
        return invalid_assist_result("未识别到有效的 nnd1: 协助票据、自定义 ID 或合法节点 ID");
    };

    let parsed_ticket = match parse_share_ticket(raw_target) {
        Ok(ticket) => ticket,
        Err(err) => return invalid_assist_result(err.to_string()),
    };

    let extracted_pin = extract_standalone_six_digit_pin(&tokens, used_idx);

    MobileParsedAssistInput {
        valid: true,
        normalized_ticket: Some(raw_target.to_owned()),
        endpoint_id: Some(parsed_ticket.address.endpoint_id.as_str().to_owned()),
        device_name: parsed_ticket.device_name,
        os: parsed_ticket
            .os
            .map(MobileDeviceOs::from)
            .unwrap_or(MobileDeviceOs::Unknown),
        direct_addrs: parsed_ticket.address.direct_addrs,
        relay_url: parsed_ticket.address.relay_url,
        extracted_pin,
        error_message: None,
    }
}

/// 剥离中文或英文粘贴文案中常见的前缀标签（如 `口令:`、`ID：`、`验证码=`）；
/// 若词元内部已包含 `nnd1:` 前缀则直接从 `nnd1:` 处切片，绝不误切 `nnd1:` 自身的冒号！
fn strip_label_prefix(token: &str) -> &str {
    let trimmed = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '“' | '”'));
    if let Some(pos) = trimmed.find(SHARE_TICKET_PREFIX) {
        return &trimmed[pos..];
    }
    if let Some((_, rhs)) = trimmed.rsplit_once([':', '：', '='])
        && !rhs.is_empty()
    {
        return rhs.trim();
    }
    trimmed
}

/// 在排除主票据词元后的剩余文本片段中提取首个独立的 6 位数字临时 PIN：
/// 同时兼容连续 6 位（`847291`）、`3-3` 连字符分组（`847-291`）及桌面端标准 `3+3` 空格分组（`847 291`），
/// 严格排除紧贴字母、点号、冒号或斜杠的 IP/端口片段。
fn extract_standalone_six_digit_pin(tokens: &[&str], ticket_token_idx: usize) -> Option<String> {
    for (idx, &tok) in tokens.iter().enumerate() {
        if idx == ticket_token_idx {
            continue;
        }
        let cleaned = strip_label_prefix(tok);
        if cleaned.len() == 6 && cleaned.bytes().all(|b| b.is_ascii_digit()) {
            return Some(cleaned.to_owned());
        }
        if cleaned.len() == 7
            && cleaned.as_bytes()[3] == b'-'
            && cleaned[..3].bytes().all(|b| b.is_ascii_digit())
            && cleaned[4..].bytes().all(|b| b.is_ascii_digit())
        {
            return Some(format!("{}{}", &cleaned[..3], &cleaned[4..]));
        }
        // 兼容标准桌面端复制格式（如 "验证码：847 291" 切分后的相邻 3+3 纯数字分组）
        if let Some(prefix3) = extract_trailing_three_digits(cleaned)
            && idx + 1 < tokens.len()
            && idx + 1 != ticket_token_idx
            && let Some(suffix3) = extract_leading_three_digits(tokens[idx + 1])
        {
            return Some(format!("{prefix3}{suffix3}"));
        }
        // 兼容形如 "PIN码839201请勿泄露" 或 "PIN码847-291请勿泄露" 的无空格中文包裹文本
        if let Some(pin6) = scan_embedded_pin_in_token(cleaned) {
            return Some(pin6);
        }
    }
    None
}

/// 提取词元末尾独立的 3 位数字（前侧不得紧邻字母数字或地址分隔符）。
fn extract_trailing_three_digits(cleaned: &str) -> Option<&str> {
    let bytes = cleaned.as_bytes();
    if bytes.len() < 3 {
        return None;
    }
    let start = bytes.len() - 3;
    if !bytes[start..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let prev_ok = start == 0
        || (!bytes[start - 1].is_ascii_alphanumeric()
            && !matches!(bytes[start - 1], b'.' | b':' | b'-' | b'/'));
    prev_ok.then_some(&cleaned[start..])
}

/// 提取紧邻下一词元开头独立的 3 位数字（不得带标签冒号且后侧不得紧邻字母数字或地址分隔符）。
fn extract_leading_three_digits(raw_next: &str) -> Option<&str> {
    let trimmed = raw_next.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '“' | '”'));
    let bytes = trimmed.as_bytes();
    if bytes.len() < 3 || !bytes[..3].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let next_ok = bytes.len() == 3
        || (!bytes[3].is_ascii_alphanumeric() && !matches!(bytes[3], b'.' | b':' | b'-' | b'/'));
    next_ok.then_some(&trimmed[..3])
}

/// 在单个去前缀词元内部扫描无空格包裹的 `839201` 或 `847-291` 模式。
fn scan_embedded_pin_in_token(cleaned: &str) -> Option<String> {
    let bytes = cleaned.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let digit_len = i - start;
        let prev_ok = start == 0
            || (!bytes[start - 1].is_ascii_alphanumeric()
                && !matches!(bytes[start - 1], b'.' | b':' | b'-' | b'/'));
        if digit_len == 6 && prev_ok && is_boundary_after(bytes, i) {
            return Some(cleaned[start..i].to_owned());
        }
        if digit_len == 3
            && prev_ok
            && i + 4 <= bytes.len()
            && bytes[i] == b'-'
            && bytes[i + 1..i + 4].iter().all(u8::is_ascii_digit)
            && is_boundary_after(bytes, i + 4)
        {
            return Some(format!("{}{}", &cleaned[start..i], &cleaned[i + 1..i + 4]));
        }
    }
    None
}

fn is_boundary_after(bytes: &[u8], pos: usize) -> bool {
    pos == bytes.len()
        || (!bytes[pos].is_ascii_alphanumeric() && !matches!(bytes[pos], b'.' | b':' | b'-' | b'/'))
}

/// 构造拆填失败时的统一返回体。
fn invalid_assist_result(reason: impl Into<String>) -> MobileParsedAssistInput {
    MobileParsedAssistInput {
        valid: false,
        normalized_ticket: None,
        endpoint_id: None,
        device_name: None,
        os: MobileDeviceOs::Unknown,
        direct_addrs: Vec::new(),
        relay_url: None,
        extracted_pin: None,
        error_message: Some(reason.into()),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredRecentPeer {
    endpoint_id: String,
    display_name: String,
    ticket_or_id: String,
    os: String,
    starred: bool,
    last_connected_unix_secs: i64,
}

/// 持久化管理「远程协助」页的最近连接胶囊列表（星标优先、按最近连接时间倒序，上限 20 条）。
pub struct RecentPeersStore {
    path: PathBuf,
    lock: Mutex<Vec<StoredRecentPeer>>,
}

impl RecentPeersStore {
    /// 从应用数据目录加载（或初始化空的）最近连接记录表。
    pub fn open(data_root: &Path) -> Self {
        let path = data_root.join("recent_peers.json");
        let initial = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<Vec<StoredRecentPeer>>(&raw).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        Self {
            path,
            lock: Mutex::new(initial),
        }
    }

    /// 返回按「星标置顶 + 最近使用倒序」排列的最近连接快照。
    pub fn list(&self) -> Vec<MobileRecentPeer> {
        let mut items = self.lock.lock().unwrap_or_else(|p| p.into_inner()).clone();
        sort_recent_peers(&mut items);
        items.into_iter().map(into_mobile_recent).collect()
    }

    /// 新增或刷新一条最近连接记录（已存在同 `endpoint_id` 时保留原星标状态并刷新时间）。
    pub fn upsert(
        &self,
        endpoint_id: &str,
        display_name: &str,
        ticket_or_id: &str,
        os: MobileDeviceOs,
        starred: Option<bool>,
    ) -> Result<Vec<MobileRecentPeer>, MobileError> {
        let parsed_id = EndpointIdentity::parse(endpoint_id)?;
        let now = Utc::now().timestamp();
        let mut guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let os_str = os_to_tag(os).to_owned();
        let clean_name = if display_name.trim().is_empty() {
            parsed_id.short_label()
        } else {
            display_name.trim().chars().take(64).collect()
        };
        if let Some(existing) = guard
            .iter_mut()
            .find(|item| item.endpoint_id == parsed_id.as_str())
        {
            existing.display_name = clean_name;
            existing.ticket_or_id = ticket_or_id.trim().to_owned();
            if os != MobileDeviceOs::Unknown {
                existing.os = os_str;
            }
            if let Some(star) = starred {
                existing.starred = star;
            }
            existing.last_connected_unix_secs = now;
        } else {
            guard.push(StoredRecentPeer {
                endpoint_id: parsed_id.as_str().to_owned(),
                display_name: clean_name,
                ticket_or_id: ticket_or_id.trim().to_owned(),
                os: os_str,
                starred: starred.unwrap_or(false),
                last_connected_unix_secs: now,
            });
        }
        sort_recent_peers(&mut guard);
        if guard.len() > MAX_RECENT_PEERS {
            guard.truncate(MAX_RECENT_PEERS);
        }
        self.persist_locked(&guard)?;
        Ok(guard.iter().cloned().map(into_mobile_recent).collect())
    }

    /// 移除指定 `endpoint_id` 的最近连接胶囊。
    pub fn remove(&self, endpoint_id: &str) -> Result<Vec<MobileRecentPeer>, MobileError> {
        let target = endpoint_id.trim().to_ascii_lowercase();
        let mut guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        guard.retain(|item| item.endpoint_id != target);
        self.persist_locked(&guard)?;
        Ok(guard.iter().cloned().map(into_mobile_recent).collect())
    }

    /// 一键清空全部最近连接记录。
    pub fn clear(&self) -> Result<(), MobileError> {
        let mut guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        guard.clear();
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(MobileError::storage(format!("清理最近连接文件失败：{err}"))),
        }
    }

    fn persist_locked(&self, items: &[StoredRecentPeer]) -> Result<(), MobileError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| MobileError::storage(format!("创建配置目录失败：{err}")))?;
        }
        let json = serde_json::to_vec_pretty(items)
            .map_err(|err| MobileError::storage(format!("序列化最近连接失败：{err}")))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json)
            .map_err(|err| MobileError::storage(format!("写入最近连接临时文件失败：{err}")))?;
        fs::rename(&tmp, &self.path)
            .map_err(|err| MobileError::storage(format!("原子替换最近连接文件失败：{err}")))
    }
}

fn sort_recent_peers(items: &mut [StoredRecentPeer]) {
    items.sort_by(|lhs, rhs| {
        rhs.starred.cmp(&lhs.starred).then_with(|| {
            rhs.last_connected_unix_secs
                .cmp(&lhs.last_connected_unix_secs)
        })
    });
}

fn os_to_tag(os: MobileDeviceOs) -> &'static str {
    match os {
        MobileDeviceOs::Windows => "windows",
        MobileDeviceOs::MacOs => "macos",
        MobileDeviceOs::Linux => "linux",
        MobileDeviceOs::Unknown => "unknown",
    }
}

fn tag_to_os(raw: &str) -> MobileDeviceOs {
    match raw {
        "windows" => MobileDeviceOs::Windows,
        "macos" => MobileDeviceOs::MacOs,
        "linux" => MobileDeviceOs::Linux,
        _ => MobileDeviceOs::Unknown,
    }
}

fn into_mobile_recent(item: StoredRecentPeer) -> MobileRecentPeer {
    let short_endpoint_id = EndpointIdentity::parse(&item.endpoint_id)
        .map(|id| id.short_label())
        .unwrap_or_else(|_| item.endpoint_id.clone());
    MobileRecentPeer {
        endpoint_id: item.endpoint_id,
        short_endpoint_id,
        display_name: item.display_name,
        ticket_or_id: item.ticket_or_id,
        os: tag_to_os(&item.os),
        starred: item.starred,
        last_connected_unix_secs: item.last_connected_unix_secs,
    }
}
