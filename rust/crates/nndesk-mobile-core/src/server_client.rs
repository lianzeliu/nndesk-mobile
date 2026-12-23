//! 移动端自建 `nndesk-server` 异步 HTTP/JSON 客户端（新同步协议，旧协议不兼容）：
//! - 统一采用 `rustls`（`ring` 加密引擎 + `webpki-roots` Mozilla 根证书库 + 可选服务器自签 PEM 固定）构造 `tls_backend_preconfigured`，
//!   彻底根治 Android 无 `rustls-platform-verifier` Java 类导致的 HTTPS 握手崩溃；
//! - 手机只读同步：登录后 `POST /api/v1/trust/report` 上报本机 endpoint 供同账号免密，
//!   再 `GET /api/v1/machines` 拉账号机器列表；手机不注册设备行、不写回列表。
//!   改名/收藏/删除走 `PATCH|DELETE /api/v1/machines/{fingerprint}`，输自定义 ID 走
//!   `GET /api/v1/resolve/{alias}`（访问密钥），退出走 `DELETE /api/v1/trust/{endpoint_id}`。
//! - 单台机器 DTO 异常只跳过该台，绝不整表解析失败变空；信封本身损坏才报错上抛。
//!
//! @author kongweiguang

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use reqwest::{
    Client, Method, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::MobileError;

const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(6);

/// 确保当前进程已安装 `ring` 作为 `rustls` 全局默认密码学提供器（幂等安全）。
pub fn ensure_rustls_ring_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// 将 PEM 证书文本解析为 X.509 DER 证书字节数组列表，跳过畸形块且绝不 panic。
pub fn parse_pem_certs_to_der(pem: Option<&str>) -> Vec<Vec<u8>> {
    let Some(raw) = pem.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    CertificateDer::pem_slice_iter(raw.as_bytes())
        .filter_map(Result::ok)
        .map(|cert| cert.as_ref().to_vec())
        .collect()
}

/// 构造内置 Mozilla 根证书并合并可选额外自签根证书的 `rustls::ClientConfig`。
fn build_rustls_client_config(extra_der_certs: &[Vec<u8>]) -> Result<ClientConfig, MobileError> {
    ensure_rustls_ring_provider();
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for der in extra_der_certs {
        let cert = CertificateDer::from(der.clone());
        let _ = root_store.add(cert);
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|err| MobileError::network(format!("初始化 TLS 协议栈失败：{err}")))?
        .with_root_certificates(root_store)
        .with_no_client_auth();
    Ok(config)
}

/// `GET /api/v1/health` 响应体。
#[derive(Clone, Debug, Deserialize)]
pub struct ServerHealthDto {
    pub status: String,
    pub version: String,
    pub relay_url: Option<String>,
    pub embedded_relay_enabled: bool,
    pub registration_mode: String,
    #[serde(default)]
    pub relay_quic_port: Option<u16>,
    #[serde(default)]
    pub relay_stun_ports: Option<[u16; 2]>,
    #[serde(default)]
    pub relay_quic_cert_pem: Option<String>,
}

/// 用户概要信息。
#[derive(Clone, Debug, Deserialize)]
pub struct ServerUserDto {
    pub id: String,
    pub username: String,
}

/// 登录/注册成功响应。
#[derive(Clone, Debug, Deserialize)]
pub struct ServerAuthDto {
    pub token: String,
    pub expires_at: String,
    pub user: ServerUserDto,
}

/// `GET /api/v1/auth/me` 响应。
#[derive(Clone, Debug, Deserialize)]
pub struct ServerMeDto {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub device_count: u64,
}

// ---- 容错字段解析：单台 DTO 字段类型漂移（数字 alias、字符串 bool 等）不拖垮整表 ----

fn de_lossy_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => String::new(),
    })
}

fn de_opt_lossy_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(s) => {
            let trimmed = s.trim().to_owned();
            (!trimmed.is_empty()).then_some(trimmed)
        }
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn de_lossy_bool<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Bool(b) => b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|v| v != 0.0),
        serde_json::Value::String(s) => matches!(s.trim(), "true" | "1" | "yes"),
        _ => false,
    })
}

/// `logged_in` 专用：字段缺失（旧服务端）/null/类型漂移一律按已登录，
/// 只有显式 false/0/"false" 才算已退出，避免旧服务端机器被误挪到其他设备。
fn de_logged_in<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Bool(b) => b,
        serde_json::Value::Number(n) => n.as_f64().is_none_or(|v| v != 0.0),
        serde_json::Value::String(s) => !matches!(s.trim(), "false" | "0" | "no"),
        _ => true,
    })
}

fn default_true() -> bool {
    true
}

fn de_lossy_string_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Array(items) => items
            .into_iter()
            .filter_map(|item| match item {
                serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        serde_json::Value::String(s) if !s.trim().is_empty() => vec![s.trim().to_owned()],
        _ => Vec::new(),
    })
}

fn de_opt_lossy_u32<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Number(n) => n
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.min(f64::from(u32::MAX)) as u32),
        serde_json::Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    })
}

/// 账号机器视图（`GET /api/v1/machines` 单台；主键为 `fingerprint`）。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ServerMachineDto {
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub fingerprint: String,
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub endpoint_id: String,
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub name: String,
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub os: String,
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub alias: Option<String>,
    #[serde(default, deserialize_with = "de_lossy_bool")]
    pub favorite: bool,
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub wol_mac: Option<String>,
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub wol_broadcast: Option<String>,
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub relay_url: Option<String>,
    #[serde(default, deserialize_with = "de_lossy_string_vec")]
    pub direct_addrs: Vec<String>,
    #[serde(default, deserialize_with = "de_opt_lossy_u32")]
    pub latency_ms: Option<u32>,
    /// RFC3339 字符串或 Unix 秒数字，统一归一为字符串后由上层解析。
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub last_seen_at: Option<String>,
    #[serde(default, deserialize_with = "de_lossy_bool")]
    pub online: bool,
    /// 该机当前是否登录账号：false=已退出（有 alias 时挪到其他设备、无 alias 不显示）。
    /// 旧服务端不带此字段，默认 true 兼容。
    #[serde(default = "default_true", deserialize_with = "de_logged_in")]
    pub logged_in: bool,
}

/// `GET /api/v1/machines` 响应信封；`skipped` 为单台 DTO 异常被跳过的台数。
#[derive(Clone, Debug, Default)]
pub struct ServerMachinesEnvelope {
    pub machines: Vec<ServerMachineDto>,
    pub trusted_endpoint_ids: Vec<String>,
    pub skipped: usize,
}

impl ServerMachinesEnvelope {
    /// 逐台容错解析：某台 DTO 不是对象/字段异常只跳过该台并计数，
    /// 信封不是对象或 `machines` 不是数组才整体报错（同步失败上抛，不假装空表）。
    pub fn parse(raw: &[u8]) -> Result<Self, MobileError> {
        let value: serde_json::Value =
            serde_json::from_slice(raw).map_err(|err| MobileError::Protocol {
                reason: format!("解析机器列表响应 JSON 失败：{err}"),
            })?;
        let obj = value.as_object().ok_or_else(|| MobileError::Protocol {
            reason: "机器列表响应不是 JSON 对象".to_owned(),
        })?;
        let items = obj
            .get("machines")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| MobileError::Protocol {
                reason: "机器列表响应缺少 machines 数组".to_owned(),
            })?;
        let mut machines = Vec::with_capacity(items.len());
        let mut skipped = 0usize;
        for item in items {
            match serde_json::from_value::<ServerMachineDto>(item.clone()) {
                Ok(dto) if item.is_object() => machines.push(dto),
                _ => skipped += 1,
            }
        }
        let trusted_endpoint_ids = obj
            .get("trusted_endpoint_ids")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| match item {
                        serde_json::Value::String(s) if !s.trim().is_empty() => {
                            Some(s.trim().to_owned())
                        }
                        serde_json::Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            machines,
            trusted_endpoint_ids,
            skipped,
        })
    }
}

/// `GET /api/v1/resolve/{alias}` 响应（免登录，访问密钥）。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ServerResolveDto {
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub alias: Option<String>,
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub endpoint_id: String,
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub name: String,
    #[serde(default, deserialize_with = "de_lossy_string")]
    pub os: String,
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub relay_url: Option<String>,
    #[serde(default, deserialize_with = "de_lossy_string_vec")]
    pub direct_addrs: Vec<String>,
    #[serde(default, deserialize_with = "de_lossy_bool")]
    pub online: bool,
    #[serde(default, deserialize_with = "de_opt_lossy_string")]
    pub last_seen_at: Option<String>,
}

/// `PATCH /api/v1/machines/{fingerprint}` 请求体（只带要改的字段）。
#[derive(Clone, Debug, Default, Serialize)]
pub struct MachinePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wol_mac: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wol_broadcast: Option<String>,
}

#[derive(Serialize)]
struct AuthBody<'a> {
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    invite_code: Option<&'a str>,
}

#[derive(Serialize)]
struct TrustReportBody<'a> {
    endpoint_id: &'a str,
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    code: String,
    message: String,
    retry_after_secs: Option<u64>,
}

/// 路径段百分号编码（fingerprint/alias/endpoint 只保留 unreserved 字符原样）。
fn encode_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.trim().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// 面向自建 `nndesk-server` 的移动端异步 HTTP 客户端。
#[derive(Clone)]
pub struct MobileServerClient {
    http: Client,
    access_key: std::sync::Arc<std::sync::RwLock<Option<String>>>,
}

impl MobileServerClient {
    /// 创建带预配置 `rustls`（`webpki-roots` + 可选额外根证书）与短超时的 HTTP 客户端。
    pub fn new(extra_der_certs: &[Vec<u8>]) -> Result<Self, MobileError> {
        let tls_config = build_rustls_client_config(extra_der_certs)?;
        let http = Client::builder()
            .tls_backend_preconfigured(tls_config)
            .connect_timeout(DEFAULT_CONNECT_TIMEOUT)
            .timeout(DEFAULT_REQUEST_TIMEOUT)
            .build()
            .map_err(|err| MobileError::network(format!("构建 HTTP 客户端失败：{err}")))?;
        Ok(Self {
            http,
            access_key: std::sync::Arc::new(std::sync::RwLock::new(None)),
        })
    }

    /// 读取当前访问密钥（新建带证书客户端时继承，避免丢密钥）。
    pub fn access_key(&self) -> Option<String> {
        self.access_key
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// 设置服务器访问密钥，后续所有 API 请求自动带 `X-Access-Key` 头。
    pub fn set_access_key(&self, key: Option<String>) {
        let clean = key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
        *self.access_key.write().unwrap_or_else(|p| p.into_inner()) = clean;
    }

    /// 给任意请求统一附加 `X-Access-Key` 头（所有 `/api/v1/*` 请求都必须走这里）。
    fn with_access_key(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.access_key() {
            Some(key) => req.header("X-Access-Key", key),
            None => req,
        }
    }

    /// 校验并规范化服务器 URL（要求 `http://` 或 `https://`，自动裁剪末尾 `/`）。
    pub fn normalize_base_url(raw: &str) -> Result<String, MobileError> {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(MobileError::invalid_arg(
                "请填写自建服务器地址（例如 https://desk.example.com）",
            ));
        }
        if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            return Err(MobileError::invalid_arg(
                "服务器地址必须以 http:// 或 https:// 开头",
            ));
        }
        Ok(trimmed.to_owned())
    }

    /// 探测 `GET /api/v1/health` 并测量真实往返延迟毫秒数。
    pub async fn health(&self, server_url: &str) -> Result<(ServerHealthDto, u32), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let started = Instant::now();
        let dto: ServerHealthDto = self
            .send_json::<(), _>(Method::GET, &format!("{base}/api/v1/health"), None, None)
            .await?;
        let latency_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
        Ok((dto, latency_ms))
    }

    /// 调用 `POST /api/v1/auth/register` 注册新账号。
    pub async fn register_account(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
        invite_code: Option<&str>,
    ) -> Result<ServerAuthDto, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let body = AuthBody {
            username: username.trim(),
            password,
            invite_code: invite_code.map(str::trim).filter(|s| !s.is_empty()),
        };
        self.send_json(
            Method::POST,
            &format!("{base}/api/v1/auth/register"),
            None,
            Some(&body),
        )
        .await
    }

    /// 调用 `POST /api/v1/auth/login` 登录获取会话令牌。
    pub async fn login_account(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
    ) -> Result<ServerAuthDto, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let body = AuthBody {
            username: username.trim(),
            password,
            invite_code: None,
        };
        self.send_json(
            Method::POST,
            &format!("{base}/api/v1/auth/login"),
            None,
            Some(&body),
        )
        .await
    }

    /// 调用 `GET /api/v1/auth/me` 验证令牌有效性与当前用户信息。
    pub async fn me(&self, server_url: &str, token: &str) -> Result<ServerMeDto, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_json::<(), _>(
            Method::GET,
            &format!("{base}/api/v1/auth/me"),
            Some(token),
            None,
        )
        .await
    }

    /// 上报本机 endpoint 为同账号受信任主控：`POST /api/v1/trust/report`。
    /// 手机不注册设备行，只报信任；被控端据此免密放行。
    pub async fn report_trust(
        &self,
        server_url: &str,
        token: &str,
        endpoint_id: &str,
    ) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_ok(
            Method::POST,
            &format!("{base}/api/v1/trust/report"),
            Some(token),
            Some(&TrustReportBody {
                endpoint_id: endpoint_id.trim(),
            }),
        )
        .await
    }

    /// 撤销本机信任：`DELETE /api/v1/trust/{endpoint_id}`（404 视为已撤销，幂等成功）。
    pub async fn delete_trust(
        &self,
        server_url: &str,
        token: &str,
        endpoint_id: &str,
    ) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_ok_allow_not_found(
            Method::DELETE,
            &format!("{base}/api/v1/trust/{}", encode_path_segment(endpoint_id)),
            Some(token),
            None::<&()>,
        )
        .await
    }

    /// 拉取账号机器列表：`GET /api/v1/machines`（只读，不写回）。
    pub async fn list_machines(
        &self,
        server_url: &str,
        token: &str,
    ) -> Result<ServerMachinesEnvelope, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let raw = self
            .request_bytes::<()>(
                Method::GET,
                &format!("{base}/api/v1/machines"),
                Some(token),
                None,
            )
            .await?;
        ServerMachinesEnvelope::parse(&raw)
    }

    /// 改名/收藏/WoL 回写：`PATCH /api/v1/machines/{fingerprint}`，失败如实上抛。
    pub async fn patch_machine(
        &self,
        server_url: &str,
        token: &str,
        fingerprint: &str,
        patch: &MachinePatch,
    ) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_ok(
            Method::PATCH,
            &format!(
                "{base}/api/v1/machines/{}",
                encode_path_segment(fingerprint)
            ),
            Some(token),
            Some(patch),
        )
        .await
    }

    /// 真删账号机器：`DELETE /api/v1/machines/{fingerprint}`
    /// （404 表示服务端已无此机，目标状态已达成，幂等成功；其余失败上抛不假报）。
    pub async fn delete_machine(
        &self,
        server_url: &str,
        token: &str,
        fingerprint: &str,
    ) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_ok_allow_not_found(
            Method::DELETE,
            &format!(
                "{base}/api/v1/machines/{}",
                encode_path_segment(fingerprint)
            ),
            Some(token),
            None::<&()>,
        )
        .await
    }

    /// 按自定义 ID 解析目标寻址：`GET /api/v1/resolve/{alias}`（访问密钥，免登录）。
    pub async fn resolve_alias(
        &self,
        server_url: &str,
        alias: &str,
    ) -> Result<ServerResolveDto, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_json::<(), _>(
            Method::GET,
            &format!("{base}/api/v1/resolve/{}", encode_path_segment(alias)),
            None,
            None,
        )
        .await
    }

    /// 调用 `POST /api/v1/auth/logout` 吊销服务端会话令牌。
    pub async fn logout(&self, server_url: &str, token: &str) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_ok(
            Method::POST,
            &format!("{base}/api/v1/auth/logout"),
            Some(token),
            None::<&()>,
        )
        .await
    }

    async fn send_json<B, R>(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&B>,
    ) -> Result<R, MobileError>
    where
        B: Serialize + ?Sized,
        R: for<'de> Deserialize<'de>,
    {
        let raw = self.request_bytes(method, url, token, body).await?;
        serde_json::from_slice(&raw).map_err(|err| MobileError::Protocol {
            reason: format!("解析服务器响应 JSON 失败：{err}"),
        })
    }

    /// 只关心成败的请求（响应体可空/任意 JSON，不解析）。
    async fn send_ok<B>(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&B>,
    ) -> Result<(), MobileError>
    where
        B: Serialize + ?Sized,
    {
        self.request_bytes(method, url, token, body)
            .await
            .map(|_| ())
    }

    async fn send_ok_allow_not_found<B>(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&B>,
    ) -> Result<(), MobileError>
    where
        B: Serialize + ?Sized,
    {
        match self.request_bytes(method, url, token, body).await {
            Ok(_) => Ok(()),
            Err(MobileError::NotFound { .. }) => Ok(()),
            Err(err) => Err(err),
        }
    }

    async fn request_bytes<B>(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&B>,
    ) -> Result<Vec<u8>, MobileError>
    where
        B: Serialize + ?Sized,
    {
        let mut req = self.with_access_key(self.http.request(method, url));
        if let Some(bearer) = token {
            req = req.header(AUTHORIZATION, format!("Bearer {bearer}"));
        }
        if let Some(payload) = body {
            let encoded = serde_json::to_vec(payload).map_err(|err| MobileError::Protocol {
                reason: format!("序列化请求 JSON 失败：{err}"),
            })?;
            req = req.header(CONTENT_TYPE, "application/json").body(encoded);
        }
        let resp = req
            .send()
            .await
            .map_err(|err| MobileError::network(format!("无法连接自建服务器：{err}")))?;
        let status = resp.status();
        let raw = resp
            .bytes()
            .await
            .map_err(|err| MobileError::network(format!("读取服务器响应失败：{err}")))?;
        if status.is_success() {
            Ok(raw.to_vec())
        } else {
            Err(decode_api_error(status, &raw))
        }
    }
}

/// 将服务端标准错误信封转换为语义明确的 `MobileError`。
fn decode_api_error(status: StatusCode, raw: &[u8]) -> MobileError {
    if let Ok(env) = serde_json::from_slice::<ErrorEnvelope>(raw) {
        let detail = match env.error.retry_after_secs {
            Some(secs) => format!("{}（请 {} 秒后重试）", env.error.message, secs),
            None => env.error.message,
        };
        return match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                MobileError::AuthFailed { reason: detail }
            }
            StatusCode::BAD_REQUEST => MobileError::InvalidArgument { reason: detail },
            StatusCode::NOT_FOUND => MobileError::NotFound { reason: detail },
            StatusCode::CONFLICT => MobileError::Conflict { reason: detail },
            _ => MobileError::Network {
                reason: format!("[{}] {}", env.error.code, detail),
            },
        };
    }
    MobileError::Network {
        reason: format!("服务器返回 HTTP {}", status.as_u16()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machines_envelope_skips_single_broken_dto_not_whole_table() {
        let raw = br#"{"machines":[
            {"fingerprint":"fp1","endpoint_id":"ep1","name":"a","os":"windows","alias":666,"online":true,"direct_addrs":["1.2.3.4:9",42,null],"latency_ms":12.9,"last_seen_at":1767225600},
            "garbage",
            42,
            {"fingerprint":"fp2","endpoint_id":"ep2","name":"b","os":"windows","favorite":"true","online":0}
        ],"trusted_endpoint_ids":["ep1",7,null]}"#;
        let env = ServerMachinesEnvelope::parse(raw).unwrap();
        assert_eq!(env.machines.len(), 2);
        assert_eq!(env.skipped, 2);
        assert_eq!(env.machines[0].alias.as_deref(), Some("666"));
        assert_eq!(env.machines[0].direct_addrs, vec!["1.2.3.4:9", "42"]);
        assert_eq!(env.machines[0].latency_ms, Some(12));
        assert_eq!(env.machines[0].last_seen_at.as_deref(), Some("1767225600"));
        assert!(env.machines[1].favorite);
        assert!(!env.machines[1].online);
        assert_eq!(env.trusted_endpoint_ids, vec!["ep1", "7"]);
    }

    #[test]
    fn machines_logged_in_defaults_true_for_old_server() {
        // 旧服务端不带 logged_in / 带 null 都按已登录；只有显式 false 才算退出。
        let raw = br#"{"machines":[
            {"fingerprint":"fp1","endpoint_id":"ep1","name":"a"},
            {"fingerprint":"fp2","endpoint_id":"ep2","name":"b","logged_in":null},
            {"fingerprint":"fp3","endpoint_id":"ep3","name":"c","logged_in":false},
            {"fingerprint":"fp4","endpoint_id":"ep4","name":"d","logged_in":"false"}
        ],"trusted_endpoint_ids":[]}"#;
        let env = ServerMachinesEnvelope::parse(raw).unwrap();
        let flags: Vec<bool> = env.machines.iter().map(|m| m.logged_in).collect();
        assert_eq!(flags, vec![true, true, false, false]);
    }

    #[test]
    fn machines_envelope_broken_shape_is_error_not_empty_table() {
        assert!(ServerMachinesEnvelope::parse(br#"{"devices":[]}"#).is_err());
        assert!(ServerMachinesEnvelope::parse(br#"[]"#).is_err());
        assert!(ServerMachinesEnvelope::parse(b"not json").is_err());
        let env =
            ServerMachinesEnvelope::parse(br#"{"machines":[],"trusted_endpoint_ids":[]}"#).unwrap();
        assert!(env.machines.is_empty());
    }

    #[test]
    fn path_segment_encoding_keeps_unreserved() {
        assert_eq!(encode_path_segment("abc-DEF_123.~"), "abc-DEF_123.~");
        assert_eq!(encode_path_segment("a/b c"), "a%2Fb%20c");
    }
}
