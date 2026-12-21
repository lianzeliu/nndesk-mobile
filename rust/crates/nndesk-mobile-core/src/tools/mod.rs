//! 移动端 Plane 3 工具客户端模块：64KiB 真流式双向文件浏览/传输。
//!
//! @author kongweiguang

pub mod file_transfer_client;
pub mod file_transfer_workers;
pub mod transfer_download;
pub mod transfer_engine;

pub use file_transfer_client::MobileFileTransferClient;
