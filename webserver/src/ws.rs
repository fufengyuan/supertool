//! WebSocket 实时通道
//!
//! 当前实现「事件广播」：桌面端 Tauri `emit` 的同名事件经 `EventBus` 推给所有已鉴权
//! 客户端，前端 `webListen` 接管本地分发（todos-changed / data-changed 等）。
//! IM 定向推送：按 JWT `claims.sub`(user_id) 注册 per-user 通道，im:message/im:file 等
//! 点对点事件只推到目标的活跃 WS（该用户多端共享同一 Sender，天然多端）。
//!
//! 鉴权：浏览器 WebSocket 无法带 Authorization 头，握手时走 `?token=<jwt>` query，
//! 与 REST 同一 verify_token 校验；失败即关闭（1008 Policy Violation）。
//! handle_socket 同时 poll 全局广播 rx 与用户定向 rx，写回同一 socket。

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
    let claims = match verify_token(&q.token, &state.jwt_secret) {
        Ok(c) => c,
        Err(_) => {
            return (axum::http::StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    };
    let user_id = claims.sub.clone();
    // 注册 per-user 定向通道（同一账号多端：覆写旧 Sender，旧连接断开不误删）
    let (user_rx, conn_id) = state.events.register_user(user_id.clone());
    let global_rx = state.events.subscribe();
    ws.on_upgrade(move |socket| handle_socket(socket, global_rx, user_rx, conn_id, state, user_id))
}

async fn handle_socket(
    socket: WebSocket,
    mut global_rx: tokio::sync::broadcast::Receiver<String>,
    mut user_rx: tokio::sync::broadcast::Receiver<String>,
    conn_id: u64,
    state: Arc<AppState>,
    user_id: String,
) {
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

    // 同时 poll 全局与定向通道，写回同一 socket
    loop {
        tokio::select! {
            f = global_rx.recv() => {
                match f {
                    Ok(frame) => {
                        if sender.send(Message::Text(frame.into())).await.is_err() {
                            break; // 客户端断开
                        }
                    }
                    Err(_) => break, // 全局通道关闭
                }
            }
            f = user_rx.recv() => {
                match f {
                    Ok(frame) => {
                        if sender.send(Message::Text(frame.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break, // 定向通道已关闭（被注销/重连）
                }
            }
        }
    }

    // 断连注销：仅当 Map 里还是本连接注册的 conn_id 才移除
    state.events.unregister_user_if_same(&user_id, conn_id);
}