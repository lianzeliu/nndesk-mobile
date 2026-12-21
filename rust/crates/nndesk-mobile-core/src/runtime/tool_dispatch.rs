//! `MobileCoreRuntime` Plane 3 批量工具流连接路由（优先复用活跃会话，回退单飞轻量池并透明重连一次）。
//!
//! @author kongweiguang

use std::sync::Arc;

use nndesk_application::{
    BulkChannelKind,
    ports::transport::{BulkStream, PeerTransport},
};
use nndesk_transport::parse_share_ticket;

use crate::{error::MobileError, runtime::MobileCoreRuntime, types::MobileToolTarget};

impl MobileCoreRuntime {
    /// 驱逐目标节点的失效轻量缓存连接并重新解析/建立最新可用 `PeerTransport`。
    pub(crate) async fn refresh_tool_transport(
        &self,
        target: &MobileToolTarget,
    ) -> Result<Arc<dyn PeerTransport>, MobileError> {
        if let Ok(parsed) = parse_share_ticket(&target.ticket_or_endpoint) {
            self.lightweight_pool
                .evict(&parsed.address.endpoint_id)
                .await;
        }
        self.resolve_tool_transport(target).await
    }

    /// 打开指定子通道的 Plane 3 `BulkStream`，若缓存轻量连接已断开则自动重连一次。
    pub(crate) async fn open_tool_bulk_stream(
        &self,
        target: &MobileToolTarget,
        kind: BulkChannelKind,
    ) -> Result<Box<dyn BulkStream>, MobileError> {
        let transport = self.resolve_tool_transport(target).await?;
        match transport.open_bulk_stream(kind).await {
            Ok(stream) => Ok(stream),
            Err(_) => {
                let fresh = self.refresh_tool_transport(target).await?;
                Ok(fresh.open_bulk_stream(kind).await?)
            }
        }
    }
}
