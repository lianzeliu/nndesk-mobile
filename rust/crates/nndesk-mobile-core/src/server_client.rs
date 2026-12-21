//! 移动端自建 `nndesk-server` 异步 HTTP/JSON 客户端：
//! - 统一采用 `rustls`（`ring` 加密引擎 + `webpki-roots` Mozilla 根证书库 + 可选服务器自签 PEM 固定）构造 `tls_backend_preconfigured`，
//!   彻底根治 Android 无 `rustls-platform-verifier` Java 类导致的 HTTPS 握手崩溃；
//! - 原生对接 `@server-auth` 的 `os = "ios" | "android", role = "controller"` 绑定与 `DELETE /api/v1/devices/{endpoint_id}` 退出吊销，
//!   同时对未升级旧版 `nndesk-server` 返回的 HTTP 400 / 422 实现自动优雅降级（仅拉取主机列表不阻断登录）。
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
use serde::{Deserialize, Serialize};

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

/// 服务端返回的设备视图（兼容 v1 与 v2 `role` 扩展字段）。
#[derive(Clone, Debug, Deserialize)]
pub struct ServerDeviceDto {
    pub endpoint_id: String,
    pub name: String,
    pub os: String,
    #[serde(default)]
    pub role: Option<String>,
    /// 服务端绑定的自定义 ID（alias），无则为 `None`；旧服务端不返回该字段。
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub wol_mac: Option<String>,
    #[serde(default)]
    pub wol_broadcast: Option<String>,
    pub relay_url: Option<String>,
    #[serde(default)]
    pub direct_addrs: Vec<String>,
    #[serde(default)]
    pub last_seen_at: String,
    pub online: bool,
}

/// `GET /api/v1/devices` 响应外层信封。
#[derive(Clone, Debug, Deserialize)]
pub struct ServerDevicesEnvelope {
    #[serde(default)]
    pub devices: Vec<ServerDeviceDto>,
    #[serde(default)]
    pub controller_endpoint_ids: Vec<String>,
}

/// 移动端 `POST /api/v1/devices/register` 请求体（上报 `os = "ios" | "android", role = "controller"`）。
#[derive(Clone, Debug, Serialize)]
pub struct RegisterControllerRequest {
    pub endpoint_id: String,
    pub name: String,
    pub os: String,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    pub direct_addrs: Vec<String>,
}

/// 移动端注册为主控节点的结果：区分新版服务端成功绑定与旧版服务端 400/422 优雅降级。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControllerRegisterOutcome {
    Registered,
    LegacyServerFallback,
}

#[derive(Serialize)]
struct AuthBody<'a> {
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    invite_code: Option<&'a str>,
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
        Ok(Self { http, access_key: std::sync::Arc::new(std::sync::RwLock::new(None)) })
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

    /// 给任意请求统一附加 `X-Access-Key` 头（所有 `/api/v1/*` 请求都必须走这里，
    /// 包括不经 `send_json` 的设备注册/解绑，否则服务端按缺密钥拒绝）。
    fn with_access_key(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.access_key() {
            Some(key) => req.header("X-Access-Key", key),
            None => req,
        }
    }

    /// 解析自定义 ID：`GET /api/v1/resolve/{alias}`，返回目标 endpoint 与中继信息。
    pub async fn resolve_alias(
        &self,
        server_url: &str,
        alias: &str,
    ) -> Result<ServerDeviceDto, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_json::<(), _>(
            Method::GET,
            &format!("{base}/api/v1/resolve/{}", alias.trim()),
            None,
            None,
        )
        .await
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

    /// 将本移动设备以 `os = "ios" | "android", role = "controller"` 幂等注册至自建服以注入同账号免 PIN 信任。
    ///
    /// 设计原因与约束：
    /// - 尚未升级支持移动端枚举的旧版 `nndesk-server`（如 v0.1.0）在 Axum 反序列化或字段校验阶段拒绝
    ///   `os = "ios" | "android"` 或 `role = "controller"` 时，会返回 `422 Unprocessable Entity` 或指向
    ///   `os`/`role` 的 `400 Bad Request`；
    /// - 仅对此类明确的旧服兼容拒绝优雅降级返回 `LegacyServerFallback`，避免把新版服务端因其他参数错误
    ///   返回的 `400` 误吞为旧服降级而掩盖真实故障。
    pub async fn register_controller_device(
        &self,
        server_url: &str,
        token: &str,
        req: &RegisterControllerRequest,
    ) -> Result<ControllerRegisterOutcome, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let url = format!("{base}/api/v1/devices/register");
        let json_bytes = serde_json::to_vec(req).map_err(|err| MobileError::Protocol {
            reason: format!("序列化设备注册请求失败：{err}"),
        })?;
        let resp = self
            .with_access_key(self.http.request(Method::POST, &url))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .header(CONTENT_TYPE, "application/json")
            .body(json_bytes)
            .send()
            .await
            .map_err(|err| MobileError::network(format!("请求自建服务器失败：{err}")))?;

        let status = resp.status();
        if status.is_success() {
            return Ok(ControllerRegisterOutcome::Registered);
        }
        let body = resp.bytes().await.unwrap_or_default();
        if is_legacy_controller_register_error(status, &body) {
            return Ok(ControllerRegisterOutcome::LegacyServerFallback);
        }
        Err(decode_api_error(status, &body))
    }

    /// 拉取 `GET /api/v1/devices` 账号名下受控电脑列表。
    pub async fn list_host_devices(
        &self,
        server_url: &str,
        token: &str,
    ) -> Result<ServerDevicesEnvelope, MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        self.send_json::<(), _>(
            Method::GET,
            &format!("{base}/api/v1/devices"),
            Some(token),
            None,
        )
        .await
    }

    /// 退出账号时调用 `DELETE /api/v1/devices/{endpoint_id}` 立即解绑本移动主控端（忽略 404 幂等成功）。
    pub async fn delete_device(
        &self,
        server_url: &str,
        token: &str,
        endpoint_id: &str,
    ) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let url = format!("{base}/api/v1/devices/{endpoint_id}");
        let resp = self
            .with_access_key(self.http.request(Method::DELETE, &url))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .map_err(|err| MobileError::network(format!("请求解绑设备失败：{err}")))?;
        let status = resp.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            return Ok(());
        }
        let body = resp.bytes().await.unwrap_or_default();
        Err(decode_api_error(status, &body))
    }

    /// 调用 `POST /api/v1/auth/logout` 吊销服务端会话令牌。
    pub async fn logout(&self, server_url: &str, token: &str) -> Result<(), MobileError> {
        let base = Self::normalize_base_url(server_url)?;
        let _: serde_json::Value = self
            .send_json::<(), _>(
                Method::POST,
                &format!("{base}/api/v1/auth/logout"),
                Some(token),
                None,
            )
            .await?;
        Ok(())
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
            serde_json::from_slice(&raw).map_err(|err| MobileError::Protocol {
                reason: format!("解析服务器响应 JSON 失败：{err}"),
            })
        } else {
            Err(decode_api_error(status, &raw))
        }
    }
}

/// 判定 `POST /api/v1/devices/register` 的非 2xx 响应是否属于旧版服务端不支持移动端 `os`/`role` 枚举的兼容拒绝。
///
/// 设计原因与约束：
/// - `422 Unprocessable Entity` 是旧版 Axum JSON 反序列化拒绝 `ios` / `android` / `controller` 的典型特征，直接判定为旧服降级；
/// - `400 Bad Request` 仅在非结构化旧响应体，或错误内容明确涉及 `os` / `role` / `ios` / `android` / `controller` 时才视为旧服降级，
///   避免新版服务端因其他参数错误（如非法中继 URL 或过多直连地址）返回 `400` 时被静默误判为“兼容旧服只读列表”。
pub(crate) fn is_legacy_controller_register_error(status: StatusCode, raw: &[u8]) -> bool {
    if status == StatusCode::UNPROCESSABLE_ENTITY {
        return true;
    }
    if status != StatusCode::BAD_REQUEST {
        return false;
    }
    let Ok(env) = serde_json::from_slice::<ErrorEnvelope>(raw) else {
        return true;
    };
    let haystack = format!("{} {}", env.error.code, env.error.message).to_ascii_lowercase();
    // 严禁使用裸 `"os"` 子串（会误命中 `"empty host"` / `"invalid host"`），只匹配精确字段/枚举词元。
    [
        "invalid_os",
        "unsupported os",
        "\"os\"",
        "`os`",
        " os ",
        "invalid_role",
        "\"role\"",
        "`role`",
        " role ",
        "ios",
        "android",
        "controller",
        "unknown variant",
        "不支持的操作系统",
        "不支持的设备角色",
    ]
    .iter()
    .any(|kw| haystack.contains(kw))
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
