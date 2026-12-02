//! dsh-piggy 独立公网房间服务器（Rust 单二进制）。

pub mod admin;
pub mod audit;
pub mod cli;
pub mod config;
pub mod identity;
pub mod moderation;
pub mod net;
pub mod protocol;
pub mod room;
pub mod room_code;
pub mod server;
pub mod tls;
pub mod util;

pub use server::{start_server, ServerHandle, ServerOptions};
