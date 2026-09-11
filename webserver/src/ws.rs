//! WebSocket 实时通信
//!
//! 用于终端、日志流、部署进度等实时功能。
//! 占位实现，后续逐步填充。

use axum::{
    extract::{
        ws::{Message, WebSocket},
        State, WebSocketUpgrade,
    },
    response::IntoResponse,
};
use futures::{SinkExt, StreamExt};
use std::sync::Arc;

use crate::state::AppState;

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(_state): State<Arc<AppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(|socket| handle_socket(socket))
}

async fn handle_socket(socket: WebSocket) {
    let (mut sender, mut receiver) = socket.split();

    // 简单 echo，后续替换为真实会话管理
    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(text) => {
                let _ = sender.send(Message::Text(format!("echo: {}", text))).await;
            }
            Message::Binary(_) => {}
            Message::Close(_) => break,
            _ => {}
        }
    }
}
