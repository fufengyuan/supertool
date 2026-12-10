//! lanchat 命令桥接层（方案 B）。
//!
//! 把 lanchat 的 112 个命令暴露给 SuperTool 的 Tauri 前端。
//! 每个函数都是**纯转发**，不含业务逻辑——真正的实现在 `lanchat` crate 内，一行未改。

use lanchat_lib::types_export::*;
use std::collections::HashMap;
use tauri;

/// 前端声明「用户当前正在看哪个会话」。
///
/// 只影响宿主侧的新消息通知：正在看的那个会话不再弹系统通知（眼前已经看到了），
/// 其他会话照弹。传空串表示离开聊天界面，之后所有会话都会提醒。
///
/// 为什么要前端告诉宿主：通知的判断已经整个搬到宿主侧（`lan_message_notify`），
/// 宿主并不知道用户此刻停在哪个会话上；而这个信息只有界面知道。
#[tauri::command]
pub fn lc_set_active_conversation(conversation_id: String) {
    crate::lan_message_notify::set_active_conversation(conversation_id);
}

#[tauri::command]
pub fn lc_refresh_update_proxy() -> Result<(), String> {
    lanchat_lib::outer::refresh_update_proxy_outer()
}

#[tauri::command]
pub fn lc_get_platform_info() -> PlatformInfo {
    lanchat_lib::outer::get_platform_info_outer()
}

#[tauri::command]
pub fn lc_get_face_monitor_status(app: tauri::AppHandle) -> FaceMonitorStatus {
    lanchat_lib::outer::get_face_monitor_status_outer(app)
}

#[tauri::command]
pub fn lc_get_vision_runtime_snapshot(app: tauri::AppHandle) -> VisionRuntimeSnapshot {
    lanchat_lib::outer::get_vision_runtime_snapshot_outer(app)
}

#[tauri::command]
pub fn lc_set_vision_runtime_paused(app: tauri::AppHandle, paused: bool) -> Result<VisionRuntimeSnapshot, String> {
    lanchat_lib::outer::set_vision_runtime_paused_outer(app, paused)
}

#[tauri::command]
pub fn lc_update_face_monitor_local_settings(app: tauri::AppHandle, settings: FaceMonitorLocalSettings) -> Result<FaceMonitorLocalSettings, String> {
    lanchat_lib::outer::update_face_monitor_local_settings_outer(app, settings)
}

#[tauri::command]
pub async fn lc_submit_face_monitor_frame(app: tauri::AppHandle, bytes: Vec<u8>, width: u32, height: u32) -> Result<Option<CameraFaceAlertRecord>, String> {
    lanchat_lib::outer::submit_face_monitor_frame_outer(app, bytes, width, height).await
}

#[tauri::command]
pub fn lc_submit_vision_frame_raw(app: tauri::AppHandle, frame: Vec<u8>) -> Result<(), String> {
    lanchat_lib::outer::submit_vision_frame_raw_outer(app, frame)
}

#[tauri::command]
pub fn lc_get_vision_runtime_diagnostics(app: tauri::AppHandle) -> VisionRuntimeDiagnostics {
    lanchat_lib::outer::get_vision_runtime_diagnostics_outer(app)
}

#[tauri::command]
pub fn lc_list_vision_model_profiles(app: tauri::AppHandle) -> Result<Vec<VisionModelProfileSummary>, String> {
    lanchat_lib::outer::list_vision_model_profiles_outer(app)
}

#[tauri::command]
pub async fn lc_refresh_vision_model_catalog(app: tauri::AppHandle) -> Result<Vec<VisionModelProfileSummary>, String> {
    lanchat_lib::outer::refresh_vision_model_catalog_outer(app).await
}

#[tauri::command]
pub async fn lc_install_vision_model_profile(app: tauri::AppHandle, profile_id: String, profile_version: String) -> Result<Vec<VisionModelProfileSummary>, String> {
    lanchat_lib::outer::install_vision_model_profile_outer(app, profile_id, profile_version).await
}

#[tauri::command]
pub fn lc_uninstall_vision_model_profile(app: tauri::AppHandle, profile_id: String, profile_version: String) -> Result<Vec<VisionModelProfileSummary>, String> {
    lanchat_lib::outer::uninstall_vision_model_profile_outer(app, profile_id, profile_version)
}

#[tauri::command]
pub fn lc_activate_vision_model_profile(app: tauri::AppHandle, profile_id: String, profile_version: String) -> Result<Vec<VisionModelProfileSummary>, String> {
    lanchat_lib::outer::activate_vision_model_profile_outer(app, profile_id, profile_version)
}

#[tauri::command]
pub fn lc_list_face_people(app: tauri::AppHandle) -> Result<Vec<FacePersonRecord>, String> {
    lanchat_lib::outer::list_face_people_outer(app)
}

#[tauri::command]
pub fn lc_delete_face_person_local(app: tauri::AppHandle, person_id: String) -> Result<(), String> {
    lanchat_lib::outer::delete_face_person_local_outer(app, person_id)
}

#[tauri::command]
pub fn lc_delete_local_face_person_reference_photo(app: tauri::AppHandle, person_id: String, photo_path: String) -> Result<FacePersonRecord, String> {
    lanchat_lib::outer::delete_local_face_person_reference_photo_outer(app, person_id, photo_path)
}

#[tauri::command]
pub fn lc_analyze_face_reference_photo_candidates(app: tauri::AppHandle, bytes: Vec<u8>) -> Result<ReferencePhotoCandidateAnalysis, String> {
    lanchat_lib::outer::analyze_face_reference_photo_candidates_outer(app, bytes)
}

#[tauri::command]
pub fn lc_save_face_reference_photo(app: tauri::AppHandle, bytes: Vec<u8>, candidate_id: Option<String>) -> Result<String, String> {
    lanchat_lib::outer::save_face_reference_photo_outer(app, bytes, candidate_id)
}

#[tauri::command]
pub fn lc_create_local_face_person(app: tauri::AppHandle, person_id: String, display_name: String, photo_paths: Vec<String>) -> Result<FacePersonRecord, String> {
    lanchat_lib::outer::create_local_face_person_outer(app, person_id, display_name, photo_paths)
}

#[tauri::command]
pub fn lc_get_effective_face_monitor_policy(app: tauri::AppHandle) -> Result<Option<FaceMonitorPolicyRecord>, String> {
    lanchat_lib::outer::get_effective_face_monitor_policy_outer(app)
}

#[tauri::command]
pub fn lc_list_camera_face_alerts(app: tauri::AppHandle) -> Result<Vec<CameraFaceAlertRecord>, String> {
    lanchat_lib::outer::list_camera_face_alerts_outer(app)
}

#[tauri::command]
pub fn lc_clear_camera_face_alerts(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::clear_camera_face_alerts_outer(app)
}

#[tauri::command]
pub async fn lc_send_camera_face_alert_feedback(app: tauri::AppHandle, alert_id: String, source_device_id: String, result: String) -> Result<CameraFaceAlertRecord, String> {
    lanchat_lib::outer::send_camera_face_alert_feedback_outer(app, alert_id, source_device_id, result).await
}

#[tauri::command]
pub async fn lc_send_face_monitor_policy(app: tauri::AppHandle, target_device_id: String, min_confidence: u8, body_min_confidence: u8, sample_fps: u8, consecutive_hits: u8, face_cooldown_seconds: u32, body_cooldown_seconds: u32, settings_locked: bool, version: i64) -> Result<FaceMonitorPolicyRecord, String> {
    lanchat_lib::outer::send_face_monitor_policy_outer(app, target_device_id, min_confidence, body_min_confidence, sample_fps, consecutive_hits, face_cooldown_seconds, body_cooldown_seconds, settings_locked, version).await
}

#[tauri::command]
pub async fn lc_send_face_person_policy(app: tauri::AppHandle, target_device_id: String, person_id: String, display_name: String, photo_paths: Vec<String>, expires_at: Option<i64>, enabled: bool, action: String, version: i64) -> Result<FacePersonRecord, String> {
    lanchat_lib::outer::send_face_person_policy_outer(app, target_device_id, person_id, display_name, photo_paths, expires_at, enabled, action, version).await
}

#[tauri::command]
pub fn lc_get_app_version_info() -> AppVersionInfo {
    lanchat_lib::outer::get_app_version_info_outer()
}

#[tauri::command]
pub async fn lc_check_for_update() -> Result<UpdateCheckResult, String> {
    lanchat_lib::outer::check_for_update_outer().await
}

#[tauri::command]
pub fn lc_get_update_github_token_info() -> UpdateGithubTokenInfo {
    lanchat_lib::outer::get_update_github_token_info_outer()
}

#[tauri::command]
pub fn lc_save_update_github_token(token: String) -> Result<UpdateGithubTokenInfo, String> {
    lanchat_lib::outer::save_update_github_token_outer(token)
}

#[tauri::command]
pub fn lc_clear_update_github_token() -> Result<UpdateGithubTokenInfo, String> {
    lanchat_lib::outer::clear_update_github_token_outer()
}

#[tauri::command]
pub fn lc_open_update_url(url: String) -> Result<(), String> {
    lanchat_lib::outer::open_update_url_outer(url)
}

#[tauri::command]
pub fn lc_is_portable_runtime() -> bool {
    lanchat_lib::outer::is_portable_runtime_outer()
}

#[tauri::command]
pub async fn lc_send_admin_remote_update(app: tauri::AppHandle, target_device_ids: Vec<String>, all_online_windows: bool, target_version: String, package_path: Option<String>, signature_path: Option<String>, force: bool) -> Result<AdminRemoteUpdateDispatch, String> {
    lanchat_lib::outer::send_admin_remote_update_outer(app, target_device_ids, all_online_windows, target_version, package_path, signature_path, force).await
}

#[tauri::command]
pub async fn lc_execute_admin_remote_update(app: tauri::AppHandle, command: AdminRemoteUpdateFrame) -> Result<(), String> {
    lanchat_lib::outer::execute_admin_remote_update_outer(app, command).await
}

#[tauri::command]
pub async fn lc_install_portable_update(app: tauri::AppHandle, download_url: String, sha256: String) -> Result<(), String> {
    lanchat_lib::outer::install_portable_update_outer(app, download_url, sha256).await
}

#[tauri::command]
pub fn lc_get_profile(app: tauri::AppHandle) -> Result<Profile, String> {
    lanchat_lib::outer::get_profile_outer(app)
}

#[tauri::command]
pub fn lc_update_profile(app: tauri::AppHandle, nickname: String, listen_port: u16, avatar: Option<String>) -> Result<Profile, String> {
    lanchat_lib::outer::update_profile_outer(app, nickname, listen_port, avatar)
}

#[tauri::command]
pub fn lc_list_peers(app: tauri::AppHandle) -> Result<Vec<Peer>, String> {
    lanchat_lib::outer::list_peers_outer(app)
}

#[tauri::command]
pub fn lc_update_peer_note(app: tauri::AppHandle, device_id: String, note: String) -> Result<Peer, String> {
    lanchat_lib::outer::update_peer_note_outer(app, device_id, note)
}

#[tauri::command]
pub fn lc_delete_peer(app: tauri::AppHandle, device_id: String) -> Result<(), String> {
    lanchat_lib::outer::delete_peer_outer(app, device_id)
}

#[tauri::command]
pub async fn lc_admin_rename_peer(app: tauri::AppHandle, target_device_id: String, nickname: String, nickname_locked: Option<bool>, use_system_username: Option<bool>) -> Result<Peer, String> {
    lanchat_lib::outer::admin_rename_peer_outer(app, target_device_id, nickname, nickname_locked, use_system_username).await
}

#[tauri::command]
pub async fn lc_connect_peer(app: tauri::AppHandle, address: String, port: u16) -> Result<Peer, String> {
    lanchat_lib::outer::connect_peer_outer(app, address, port).await
}

#[tauri::command]
pub fn lc_list_conversations(app: tauri::AppHandle) -> Result<Vec<Conversation>, String> {
    lanchat_lib::outer::list_conversations_outer(app)
}

#[tauri::command]
pub fn lc_delete_direct_conversation(app: tauri::AppHandle, conversation_id: String) -> Result<bool, String> {
    lanchat_lib::outer::delete_direct_conversation_outer(app, conversation_id)
}

#[tauri::command]
pub fn lc_list_game_stats(app: tauri::AppHandle) -> Result<Vec<GameStatsRecord>, String> {
    lanchat_lib::outer::list_game_stats_outer(app)
}

#[tauri::command]
pub fn lc_upsert_game_stats(app: tauri::AppHandle, records: Vec<GameStatsRecord>) -> Result<Vec<GameStatsRecord>, String> {
    lanchat_lib::outer::upsert_game_stats_outer(app, records)
}

#[tauri::command]
pub fn lc_list_minesweeper_leaderboard(app: tauri::AppHandle) -> Result<Vec<MinesweeperLeaderboardRecord>, String> {
    lanchat_lib::outer::list_minesweeper_leaderboard_outer(app)
}

#[tauri::command]
pub fn lc_upsert_minesweeper_leaderboard(app: tauri::AppHandle, records: Vec<MinesweeperLeaderboardRecord>) -> Result<Vec<MinesweeperLeaderboardRecord>, String> {
    lanchat_lib::outer::upsert_minesweeper_leaderboard_outer(app, records)
}

#[tauri::command]
pub fn lc_list_channel_members(app: tauri::AppHandle, conversation_id: String) -> Result<Vec<ChannelMember>, String> {
    lanchat_lib::outer::list_channel_members_outer(app, conversation_id)
}

#[tauri::command]
pub async fn lc_create_private_channel(app: tauri::AppHandle, title: String, _member_device_ids: Vec<String>) -> Result<Conversation, String> {
    lanchat_lib::outer::create_private_channel_outer(app, title, _member_device_ids).await
}

#[tauri::command]
pub async fn lc_invite_private_channel_members(app: tauri::AppHandle, conversation_id: String, member_device_ids: Vec<String>, super_admin: bool) -> Result<Vec<ChannelMember>, String> {
    lanchat_lib::outer::invite_private_channel_members_outer(app, conversation_id, member_device_ids, super_admin).await
}

#[tauri::command]
pub async fn lc_remove_private_channel_member(app: tauri::AppHandle, conversation_id: String, member_device_id: String, super_admin: bool) -> Result<Vec<ChannelMember>, String> {
    lanchat_lib::outer::remove_private_channel_member_outer(app, conversation_id, member_device_id, super_admin).await
}

#[tauri::command]
pub async fn lc_leave_private_channel(app: tauri::AppHandle, conversation_id: String) -> Result<(), String> {
    lanchat_lib::outer::leave_private_channel_outer(app, conversation_id).await
}

#[tauri::command]
pub async fn lc_set_private_channel_member_muted(app: tauri::AppHandle, conversation_id: String, member_device_id: String, muted: bool, super_admin: bool) -> Result<Vec<ChannelMember>, String> {
    lanchat_lib::outer::set_private_channel_member_muted_outer(app, conversation_id, member_device_id, muted, super_admin).await
}

#[tauri::command]
pub async fn lc_dissolve_private_channel(app: tauri::AppHandle, conversation_id: String, super_admin: bool) -> Result<(), String> {
    lanchat_lib::outer::dissolve_private_channel_outer(app, conversation_id, super_admin).await
}

#[tauri::command]
pub async fn lc_admin_mute_channel_member(app: tauri::AppHandle, conversation_id: String, target_device_id: String, muted: bool) -> Result<(), String> {
    lanchat_lib::outer::admin_mute_channel_member_outer(app, conversation_id, target_device_id, muted).await
}

#[tauri::command]
pub fn lc_build_private_channel_invite_card(app: tauri::AppHandle, conversation_id: String, super_admin: bool) -> Result<PrivateChannelInviteCardPayload, String> {
    lanchat_lib::outer::build_private_channel_invite_card_outer(app, conversation_id, super_admin)
}

#[tauri::command]
pub async fn lc_accept_private_channel_invite(app: tauri::AppHandle, invite: PrivateChannelInviteCardPayload) -> Result<Conversation, String> {
    lanchat_lib::outer::accept_private_channel_invite_outer(app, invite).await
}

#[tauri::command]
pub fn lc_is_channel_muted(app: tauri::AppHandle, conversation_id: String) -> Result<bool, String> {
    lanchat_lib::outer::is_channel_muted_outer(app, conversation_id)
}

#[tauri::command]
pub async fn lc_broadcast_channel_notice(app: tauri::AppHandle, conversation_id: String, notice: String) -> Result<(), String> {
    lanchat_lib::outer::broadcast_channel_notice_outer(app, conversation_id, notice).await
}

#[tauri::command]
pub fn lc_list_messages(app: tauri::AppHandle, conversation_id: String, before_created_at: Option<i64>, limit: Option<i64>) -> Result<Vec<Message>, String> {
    lanchat_lib::outer::list_messages_outer(app, conversation_id, before_created_at, limit)
}

#[tauri::command]
pub async fn lc_send_message(app: tauri::AppHandle, conversation_id: String, content: String) -> Result<Message, String> {
    lanchat_lib::outer::send_message_outer(app, conversation_id, content).await
}

#[tauri::command]
pub fn lc_authenticate_super_admin(app: tauri::AppHandle, password: String) -> Result<bool, String> {
    lanchat_lib::outer::authenticate_super_admin_outer(app, password)
}

#[tauri::command]
pub fn lc_clear_super_admin_session(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::clear_super_admin_session_outer(app)
}

#[tauri::command]
pub fn lc_is_super_admin_authenticated(app: tauri::AppHandle) -> Result<bool, String> {
    lanchat_lib::outer::is_super_admin_authenticated_outer(app)
}

#[tauri::command]
pub async fn lc_simulate_message(app: tauri::AppHandle, simulated_device_id: String, conversation_id: String, content: String, display_simulation_label: bool) -> Result<Message, String> {
    lanchat_lib::outer::simulate_message_outer(app, simulated_device_id, conversation_id, content, display_simulation_label).await
}

#[tauri::command]
pub fn lc_save_system_notice(app: tauri::AppHandle, conversation_id: String, content: String) -> Result<Message, String> {
    lanchat_lib::outer::save_system_notice_outer(app, conversation_id, content)
}

#[tauri::command]
pub async fn lc_recall_message(app: tauri::AppHandle, message_id: String) -> Result<Message, String> {
    lanchat_lib::outer::recall_message_outer(app, message_id).await
}

#[tauri::command]
pub async fn lc_send_file_message(app: tauri::AppHandle, conversation_id: String, path: String) -> Result<Message, String> {
    lanchat_lib::outer::send_file_message_outer(app, conversation_id, path).await
}

#[tauri::command]
pub async fn lc_send_pasted_image_message(app: tauri::AppHandle, conversation_id: String, file_name: String, bytes: Vec<u8>, mime_type: String) -> Result<Message, String> {
    lanchat_lib::outer::send_pasted_image_message_outer(app, conversation_id, file_name, bytes, mime_type).await
}

#[tauri::command]
pub async fn lc_cache_preview_media(app: tauri::AppHandle, message_id: String, url: String, file_name: String) -> Result<String, String> {
    lanchat_lib::outer::cache_preview_media_outer(app, message_id, url, file_name).await
}

#[tauri::command]
pub fn lc_get_preview_media_cache_info(app: tauri::AppHandle) -> Result<PreviewMediaCacheInfo, String> {
    lanchat_lib::outer::get_preview_media_cache_info_outer(app)
}

#[tauri::command]
pub fn lc_clear_preview_media_cache(app: tauri::AppHandle) -> Result<PreviewMediaCacheInfo, String> {
    lanchat_lib::outer::clear_preview_media_cache_outer(app)
}

#[tauri::command]
pub async fn lc_send_voice_message(app: tauri::AppHandle, conversation_id: String, file_name: String, bytes: Vec<u8>, duration_ms: u64) -> Result<Message, String> {
    lanchat_lib::outer::send_voice_message_outer(app, conversation_id, file_name, bytes, duration_ms).await
}

#[tauri::command]
pub async fn lc_send_game_frame(app: tauri::AppHandle, target_device_id: Option<String>, frame: GameFrame) -> Result<(), String> {
    lanchat_lib::outer::send_game_frame_outer(app, target_device_id, frame).await
}

#[tauri::command]
pub async fn lc_send_call_signal(app: tauri::AppHandle, target_device_id: String, frame: CallSignalFrame) -> Result<(), String> {
    lanchat_lib::outer::send_call_signal_outer(app, target_device_id, frame).await
}

#[tauri::command]
pub async fn lc_send_quick_alert(app: tauri::AppHandle, content: String, mode: Option<String>, sender_credibility: Option<u8>) -> Result<QuickAlertFrame, String> {
    lanchat_lib::outer::send_quick_alert_outer(app, content, mode, sender_credibility).await
}

#[tauri::command]
pub async fn lc_simulate_quick_alert(app: tauri::AppHandle, simulated_device_id: String, content: String, mode: Option<String>, display_simulation_label: bool) -> Result<QuickAlertFrame, String> {
    lanchat_lib::outer::simulate_quick_alert_outer(app, simulated_device_id, content, mode, display_simulation_label).await
}

#[tauri::command]
pub async fn lc_send_quick_alert_feedback(app: tauri::AppHandle, alert_id: String, alert_sender_device_id: String, result: String) -> Result<QuickAlertFeedbackFrame, String> {
    lanchat_lib::outer::send_quick_alert_feedback_outer(app, alert_id, alert_sender_device_id, result).await
}

#[tauri::command]
pub async fn lc_send_quick_alert_trust_reset(app: tauri::AppHandle, target_device_id: String) -> Result<QuickAlertTrustResetFrame, String> {
    lanchat_lib::outer::send_quick_alert_trust_reset_outer(app, target_device_id).await
}

#[tauri::command]
pub async fn lc_send_admin_disco_mode(app: tauri::AppHandle, target_device_id: String, duration_ms: Option<u64>) -> Result<AdminDiscoModeFrame, String> {
    lanchat_lib::outer::send_admin_disco_mode_outer(app, target_device_id, duration_ms).await
}

#[tauri::command]
pub async fn lc_send_admin_alert_mode(app: tauri::AppHandle, target_device_id: String, mode: String) -> Result<AdminAlertModeFrame, String> {
    lanchat_lib::outer::send_admin_alert_mode_outer(app, target_device_id, mode).await
}

#[tauri::command]
pub async fn lc_send_admin_alert_push_policy(app: tauri::AppHandle, target_device_id: String, min_credibility: u8, min_credibility_locked: bool) -> Result<AdminAlertPushPolicyFrame, String> {
    lanchat_lib::outer::send_admin_alert_push_policy_outer(app, target_device_id, min_credibility, min_credibility_locked).await
}

#[tauri::command]
pub async fn lc_send_nudge(app: tauri::AppHandle, target_device_id: String) -> Result<protocol::NudgeFrame, String> {
    lanchat_lib::outer::send_nudge_outer(app, target_device_id).await
}

#[tauri::command]
pub fn lc_reveal_and_shake_main_window(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::reveal_and_shake_main_window_outer(app)
}

#[tauri::command]
pub fn lc_list_admin_notifications(app: tauri::AppHandle) -> Result<Vec<AdminNotificationRecord>, String> {
    lanchat_lib::outer::list_admin_notifications_outer(app)
}

#[tauri::command]
pub async fn lc_send_admin_notification(app: tauri::AppHandle, target_device_id: Option<String>, target_scope: Option<String>, title: String, content: String, template: Option<String>, support_url: Option<String>, display_mode: String, deadline_at: Option<i64>, timeout_policy: String, force_open_main_window: bool) -> Result<Vec<AdminNotificationRecord>, String> {
    lanchat_lib::outer::send_admin_notification_outer(app, target_device_id, target_scope, title, content, template, support_url, display_mode, deadline_at, timeout_policy, force_open_main_window).await
}

#[tauri::command]
pub async fn lc_submit_admin_notification(app: tauri::AppHandle, notification_id: String) -> Result<AdminNotificationRecord, String> {
    lanchat_lib::outer::submit_admin_notification_outer(app, notification_id).await
}

#[tauri::command]
pub async fn lc_decide_admin_notification(app: tauri::AppHandle, notification_id: String, decision: String) -> Result<AdminNotificationRecord, String> {
    lanchat_lib::outer::decide_admin_notification_outer(app, notification_id, decision).await
}

#[tauri::command]
pub fn lc_list_desktop_pets(app: tauri::AppHandle) -> Result<DesktopPetRegistrySnapshot, String> {
    lanchat_lib::outer::list_desktop_pets_outer(app)
}

#[tauri::command]
pub fn lc_refresh_desktop_pets(app: tauri::AppHandle) -> Result<DesktopPetRegistrySnapshot, String> {
    lanchat_lib::outer::refresh_desktop_pets_outer(app)
}

#[tauri::command]
pub fn lc_import_desktop_pet(app: tauri::AppHandle, source_path: String) -> Result<DesktopPetPackage, String> {
    lanchat_lib::outer::import_desktop_pet_outer(app, source_path)
}

#[tauri::command]
pub fn lc_remove_desktop_pet(app: tauri::AppHandle, pet_id: String) -> Result<(), String> {
    lanchat_lib::outer::remove_desktop_pet_outer(app, pet_id)
}

#[tauri::command]
pub fn lc_select_desktop_pet(app: tauri::AppHandle, pet_id: String) -> Result<DesktopPetSettings, String> {
    lanchat_lib::outer::select_desktop_pet_outer(app, pet_id)
}

#[tauri::command]
pub fn lc_get_desktop_pet_settings(app: tauri::AppHandle) -> Result<DesktopPetSettings, String> {
    lanchat_lib::outer::get_desktop_pet_settings_outer(app)
}

#[tauri::command]
pub fn lc_update_desktop_pet_settings(app: tauri::AppHandle, settings: DesktopPetSettings) -> Result<DesktopPetSettings, String> {
    lanchat_lib::outer::update_desktop_pet_settings_outer(app, settings)
}

#[tauri::command]
pub fn lc_apply_admin_alert_push_policy(app: tauri::AppHandle, min_credibility: u8, min_credibility_locked: bool) -> Result<DesktopPetSettings, String> {
    lanchat_lib::outer::apply_admin_alert_push_policy_outer(app, min_credibility, min_credibility_locked)
}

#[tauri::command]
pub fn lc_update_desktop_pet_playback_config(app: tauri::AppHandle, pet_id: String, configs: HashMap<String, PetStatePlaybackConfig>) -> Result<DesktopPetPackage, String> {
    lanchat_lib::outer::update_desktop_pet_playback_config_outer(app, pet_id, configs)
}

#[tauri::command]
pub fn lc_open_desktop_pet_folder(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::open_desktop_pet_folder_outer(app)
}

#[tauri::command]
pub fn lc_set_desktop_pet_enabled(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    lanchat_lib::outer::set_desktop_pet_enabled_outer(app, enabled)
}

#[tauri::command]
pub fn lc_update_desktop_pet_state(app: tauri::AppHandle, pet_state: DesktopPetRuntimeState) -> Result<(), String> {
    lanchat_lib::outer::update_desktop_pet_state_outer(app, pet_state)
}

#[tauri::command]
pub fn lc_register_desktop_pet_send_hotkey(app: tauri::AppHandle, hotkey: String) -> Result<(), String> {
    lanchat_lib::outer::register_desktop_pet_send_hotkey_outer(app, hotkey)
}

#[tauri::command]
pub fn lc_register_desktop_pet_stop_hotkey(app: tauri::AppHandle, hotkey: String) -> Result<(), String> {
    lanchat_lib::outer::register_desktop_pet_stop_hotkey_outer(app, hotkey)
}

#[tauri::command]
pub fn lc_hide_to_tray(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::hide_to_tray_outer(app)
}

#[tauri::command]
pub fn lc_start_main_window_drag(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::start_main_window_drag_outer(app)
}

#[tauri::command]
pub fn lc_minimize_main_window(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::minimize_main_window_outer(app)
}

#[tauri::command]
pub fn lc_toggle_main_window_maximized(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::toggle_main_window_maximized_outer(app)
}

#[tauri::command]
pub fn lc_show_from_tray(app: tauri::AppHandle) -> Result<(), String> {
    lanchat_lib::outer::show_from_tray_outer(app)
}

#[tauri::command]
pub fn lc_update_tray_attention(app: tauri::AppHandle, items: Vec<TrayAttentionItem>) -> Result<(), String> {
    lanchat_lib::outer::update_tray_attention_outer(app, items)
}

#[tauri::command]
pub fn lc_quit_app(app: tauri::AppHandle) {
    lanchat_lib::outer::quit_app_outer(app)
}

#[tauri::command]
pub fn lc_repair_windows_firewall() -> Result<String, String> {
    lanchat_lib::outer::repair_windows_firewall_outer()
}