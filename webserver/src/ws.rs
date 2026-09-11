//! WebSocket 实时通道
//!
//! 当前实现「事件广播」：桌面端 Tauri `emit` 的同名事件经 `EventBus` 推给所有已鉴权
//! 客户端，前端 `webListen` 接管本地分发（todos-changed / data-changed 等）。
//! 终端、日志流、部署进度等**会话级双向流**属后续里程碑，需在此处扩展消息路由。
//!
//! 鉴权：浏览器 WebSocket 无法带 Authorization 头，握手时走 `?token=<jwt>` query，
//! 与 REST 同一 verify_token 校验；失败即关闭（1008 Policy Violation）。

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    response::IntoResponse,
};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Arc;

use crate::{auth::verify_token, state::AppState};

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    token: String,
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(q): Query<WsQuery>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    if verify_token(&q.token, &state.jwt_secret).is_err() {
        // 鉴权失败：拒绝升级
        return (axum::http::StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    let rx = state.events.subscribe();
    ws.on_upgrade(move |socket| handle_socket(socket, rx))
}

async fn handle_socket(socket: WebSocket, mut rx: tokio::sync::broadcast::Receiver<String>) {
    let (mut sender, mut receiver) = socket.split();

    // 读半：持续消费（响应 close；客户端无需发业务帧，也防 backpressure 卡死）
    tokio::spawn(async move {
        while let Some(Ok(msg)) = receiver.next().await {
            match msg {
                Message::Close(_) => break,
                _ => {}
            }
        }
    });

    while let Ok(frame) = rx.recv().await {
        if sender.send(Message::Text(frame.into())).await.is_err() {
            break; // 客户端断开
        }
    }
}
