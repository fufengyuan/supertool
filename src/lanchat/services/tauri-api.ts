import { invoke } from "@tauri-apps/api/core";
import type { AdminAlertMode, AdminAlertPushPolicy, AdminDiscoMode, AdminNotification, AdminRemoteUpdate, AdminRemoteUpdateDispatch, AppVersionInfo, CallSignal, ChannelMember, Conversation, DesktopPetRuntimeState, GameFrame, Message, Nudge, Peer, PetAlertMode, PlatformInfo, PreviewMediaCacheInfo, PrivateChannelInvitePayload, Profile, QuickAlert, QuickAlertFeedback, QuickAlertTrustReset, TrayAttentionItem, UpdateCheckResult, UpdateGithubTokenInfo } from "../types/lanchat";
import type { DesktopPetPackage, DesktopPetRegistrySnapshot, DesktopPetSettings, PetStatePlaybackConfig } from "../types/desktop-pet";
import type { CameraFaceAlert, CameraMonitorSettings, FaceMonitorPolicy, FaceMonitorRuntimeStatus, FacePersonPolicy, ReferencePhotoCandidateAnalysis } from "../types/face-monitor";
import type { VisionFrameSample, VisionProfileSummary, VisionRuntimeDiagnostics, VisionRuntimeSnapshot } from "../types/vision";
import { encodeVisionFrameEnvelope } from "./visionFrameTransport";
import type { GameStatsRecord } from "../games/gameLeaderboard";
import type { MinesweeperLeaderboardRecord } from "../games/minesweeperLeaderboard";

export const api = {
  getPlatformInfo: () => invoke<PlatformInfo>("lc_get_platform_info"),
  /**
   * 检查路径是否都是真实存在的文件。
   *
   * 用途：聊天框粘贴时判断「剪贴板文本是不是文件路径」。
   * 从访达复制文件给的是**文本路径**（clipboardData.files 为空），
   * 但普通消息也可能以 / 开头（/api/users），必须用文件系统核实，
   * 不能只看「像路径」就发。
   */
  checkLocalPaths: (paths: string[]) =>
    invoke<boolean[]>("localsend_check_paths", { paths }),
  getFaceMonitorStatus: () => invoke<FaceMonitorRuntimeStatus>("lc_get_face_monitor_status"),
  updateFaceMonitorLocalSettings: (settings: CameraMonitorSettings) => invoke<CameraMonitorSettings>("lc_update_face_monitor_local_settings", { settings }),
  submitVisionFrameRaw: (sample: VisionFrameSample) =>
    invoke<void>("lc_submit_vision_frame_raw", { frame: encodeVisionFrameEnvelope(sample) }),
  getVisionRuntimeDiagnostics: () => invoke<VisionRuntimeDiagnostics>("lc_get_vision_runtime_diagnostics"),
  getVisionRuntimeSnapshot: () => invoke<VisionRuntimeSnapshot>("lc_get_vision_runtime_snapshot"),
  listVisionModelProfiles: () => invoke<VisionProfileSummary[]>("lc_list_vision_model_profiles"),
  refreshVisionModelCatalog: () => invoke<VisionProfileSummary[]>("lc_refresh_vision_model_catalog"),
  installVisionModelProfile: (profileId: string, profileVersion: string) =>
    invoke<VisionProfileSummary[]>("lc_install_vision_model_profile", { profileId, profileVersion }),
  uninstallVisionModelProfile: (profileId: string, profileVersion: string) =>
    invoke<VisionProfileSummary[]>("lc_uninstall_vision_model_profile", { profileId, profileVersion }),
  activateVisionModelProfile: (profileId: string, profileVersion: string) =>
    invoke<VisionProfileSummary[]>("lc_activate_vision_model_profile", { profileId, profileVersion }),
  setVisionRuntimePaused: (paused: boolean) => invoke<VisionRuntimeSnapshot>("lc_set_vision_runtime_paused", { paused }),
  // 过渡兼容：旧调用方继续使用原方法名，但实际只会进入新的 Raw RGBA 通道。
  submitFaceMonitorFrame: (sample: VisionFrameSample) =>
    invoke<void>("lc_submit_vision_frame_raw", { frame: encodeVisionFrameEnvelope(sample) }),
  listFacePeople: () => invoke<FacePersonPolicy[]>("lc_list_face_people"),
  deleteFacePersonLocal: (personId: string) => invoke<void>("lc_delete_face_person_local", { personId }),
  deleteLocalFacePersonReferencePhoto: (personId: string, photoPath: string) =>
    invoke<FacePersonPolicy>("lc_delete_local_face_person_reference_photo", { personId, photoPath }),
  analyzeFaceReferencePhotoCandidates: (bytes: Uint8Array) =>
    invoke<ReferencePhotoCandidateAnalysis>("lc_analyze_face_reference_photo_candidates", { bytes: Array.from(bytes) }),
  saveFaceReferencePhoto: (bytes: Uint8Array, candidateId?: string) =>
    invoke<string>("lc_save_face_reference_photo", { bytes: Array.from(bytes), candidateId }),
  createLocalFacePerson: (personId: string, displayName: string, photoPaths: string[]) =>
    invoke<FacePersonPolicy>("lc_create_local_face_person", { personId, displayName, photoPaths }),
  getEffectiveFaceMonitorPolicy: () => invoke<FaceMonitorPolicy | null>("lc_get_effective_face_monitor_policy"),
  sendFaceMonitorPolicy: (targetDeviceId: string, minConfidence: number, bodyMinConfidence: number, sampleFps: number, consecutiveHits: number, faceCooldownSeconds: number, bodyCooldownSeconds: number, settingsLocked: boolean, version: number) =>
    invoke<FaceMonitorPolicy>("lc_send_face_monitor_policy", { targetDeviceId, minConfidence, bodyMinConfidence, sampleFps, consecutiveHits, faceCooldownSeconds, bodyCooldownSeconds, settingsLocked, version }),
  sendFacePersonPolicy: (targetDeviceId: string, personId: string, displayName: string, photoPaths: string[], expiresAt: number | null, enabled: boolean, action: "upsert" | "disable" | "delete", version: number) =>
    invoke<FacePersonPolicy>("lc_send_face_person_policy", { targetDeviceId, personId, displayName, photoPaths, expiresAt, enabled, action, version }),
  listCameraFaceAlerts: () => invoke<CameraFaceAlert[]>("lc_list_camera_face_alerts"),
  clearCameraFaceAlerts: () => invoke<void>("lc_clear_camera_face_alerts"),
  sendCameraFaceAlertFeedback: (alertId: string, sourceDeviceId: string, result: "real" | "false") =>
    invoke<CameraFaceAlert>("lc_send_camera_face_alert_feedback", { alertId, sourceDeviceId, result }),
  getAppVersionInfo: () => invoke<AppVersionInfo>("lc_get_app_version_info"),
  refreshUpdateProxy: () => invoke<void>("lc_refresh_update_proxy"),
  checkForUpdate: () => invoke<UpdateCheckResult>("lc_check_for_update"),
  getUpdateGithubTokenInfo: () => invoke<UpdateGithubTokenInfo>("lc_get_update_github_token_info"),
  saveUpdateGithubToken: (token: string) => invoke<UpdateGithubTokenInfo>("lc_save_update_github_token", { token }),
  clearUpdateGithubToken: () => invoke<UpdateGithubTokenInfo>("lc_clear_update_github_token"),
  isPortableRuntime: () => invoke<boolean>("lc_is_portable_runtime"),
  installPortableUpdate: (downloadUrl: string, sha256: string) => invoke<void>("lc_install_portable_update", { downloadUrl, sha256 }),
  sendAdminRemoteUpdate: (targetDeviceIds: string[], allOnlineWindows: boolean, targetVersion: string, packagePath?: string | null, signaturePath?: string | null, force = false) =>
    invoke<AdminRemoteUpdateDispatch>("lc_send_admin_remote_update", { targetDeviceIds, allOnlineWindows, targetVersion, packagePath: packagePath || null, signaturePath: signaturePath || null, force }),
  executeAdminRemoteUpdate: (command: AdminRemoteUpdate) => invoke<void>("lc_execute_admin_remote_update", { command }),
  authenticateSuperAdmin: (password: string) => invoke<boolean>("lc_authenticate_super_admin", { password }),
  clearSuperAdminSession: () => invoke<void>("lc_clear_super_admin_session"),
  isSuperAdminAuthenticated: () => invoke<boolean>("lc_is_super_admin_authenticated"),
  openUpdateUrl: (url: string) => invoke<void>("lc_open_update_url", { url }),
  getProfile: () => invoke<Profile>("lc_get_profile"),
  updateProfile: (nickname: string, listenPort: number, avatar?: string | null) =>
    invoke<Profile>("lc_update_profile", { nickname, listenPort, avatar }),
  listPeers: () => invoke<Peer[]>("lc_list_peers"),
  updatePeerNote: (deviceId: string, note: string) => invoke<Peer>("lc_update_peer_note", { deviceId, note }),
  deletePeer: (deviceId: string) => invoke<void>("lc_delete_peer", { deviceId }),
  adminRenamePeer: (targetDeviceId: string, nickname: string, nicknameLocked?: boolean | null, useSystemUsername = false) =>
    invoke<Peer>("lc_admin_rename_peer", { targetDeviceId, nickname, nicknameLocked, useSystemUsername }),
  connectPeer: (address: string, port: number) =>
    invoke<Peer>("lc_connect_peer", { address, port }),
  listConversations: () => invoke<Conversation[]>("lc_list_conversations"),
  deleteDirectConversation: (conversationId: string) =>
    invoke<boolean>("lc_delete_direct_conversation", { conversationId }),
  listGameStats: () => invoke<GameStatsRecord[]>("lc_list_game_stats"),
  upsertGameStats: (records: GameStatsRecord[]) =>
    invoke<GameStatsRecord[]>("lc_upsert_game_stats", { records }),
  listMinesweeperLeaderboard: () =>
    invoke<MinesweeperLeaderboardRecord[]>("lc_list_minesweeper_leaderboard"),
  upsertMinesweeperLeaderboard: (records: MinesweeperLeaderboardRecord[]) =>
    invoke<MinesweeperLeaderboardRecord[]>("lc_upsert_minesweeper_leaderboard", { records }),
  listChannelMembers: (conversationId: string) =>
    invoke<ChannelMember[]>("lc_list_channel_members", { conversationId }),
  isChannelMuted: (conversationId: string) =>
    invoke<boolean>("lc_is_channel_muted", { conversationId }),
  createPrivateChannel: (title: string, memberDeviceIds: string[]) =>
    invoke<Conversation>("lc_create_private_channel", { title, memberDeviceIds }),
  invitePrivateChannelMembers: (conversationId: string, memberDeviceIds: string[], superAdmin = false) =>
    invoke<ChannelMember[]>("lc_invite_private_channel_members", { conversationId, memberDeviceIds, superAdmin }),
  removePrivateChannelMember: (conversationId: string, memberDeviceId: string, superAdmin = false) =>
    invoke<ChannelMember[]>("lc_remove_private_channel_member", { conversationId, memberDeviceId, superAdmin }),
  leavePrivateChannel: (conversationId: string) =>
    invoke<void>("lc_leave_private_channel", { conversationId }),
  setPrivateChannelMemberMuted: (conversationId: string, memberDeviceId: string, muted: boolean, superAdmin = false) =>
    invoke<ChannelMember[]>("lc_set_private_channel_member_muted", { conversationId, memberDeviceId, muted, superAdmin }),
  dissolvePrivateChannel: (conversationId: string, superAdmin = false) =>
    invoke<void>("lc_dissolve_private_channel", { conversationId, superAdmin }),
  adminMuteChannelMember: (conversationId: string, targetDeviceId: string, muted: boolean) =>
    invoke<void>("lc_admin_mute_channel_member", { conversationId, targetDeviceId, muted }),
  buildPrivateChannelInviteCard: (conversationId: string, superAdmin = false) =>
    invoke<PrivateChannelInvitePayload>("lc_build_private_channel_invite_card", { conversationId, superAdmin }),
  acceptPrivateChannelInvite: (invite: PrivateChannelInvitePayload) =>
    invoke<Conversation>("lc_accept_private_channel_invite", { invite }),
  broadcastChannelNotice: (conversationId: string, notice: string) =>
    invoke<void>("lc_broadcast_channel_notice", { conversationId, notice }),
  listMessages: (conversationId: string, beforeCreatedAt?: number, limit = 60) =>
    invoke<Message[]>("lc_list_messages", { conversationId, beforeCreatedAt, limit }),
  sendMessage: (conversationId: string, content: string) =>
    invoke<Message>("lc_send_message", { conversationId, content }),
  simulateMessage: (simulatedDeviceId: string, conversationId: string, content: string, displaySimulationLabel: boolean) =>
    invoke<Message>("lc_simulate_message", { simulatedDeviceId, conversationId, content, displaySimulationLabel }),
  saveSystemNotice: (conversationId: string, content: string) =>
    invoke<Message>("lc_save_system_notice", { conversationId, content }),
  recallMessage: (messageId: string) =>
    invoke<Message>("lc_recall_message", { messageId }),
  sendFileMessage: (conversationId: string, path: string) =>
    invoke<Message>("lc_send_file_message", { conversationId, path }),
  sendPastedImageMessage: (conversationId: string, fileName: string, bytes: number[], mimeType: string) =>
    invoke<Message>("lc_send_pasted_image_message", { conversationId, fileName, bytes, mimeType }),
  cachePreviewMedia: (messageId: string, url: string, fileName: string) =>
    invoke<string>("lc_cache_preview_media", { messageId, url, fileName }),
  getPreviewMediaCacheInfo: () => invoke<PreviewMediaCacheInfo>("lc_get_preview_media_cache_info"),
  clearPreviewMediaCache: () => invoke<PreviewMediaCacheInfo>("lc_clear_preview_media_cache"),
  sendVoiceMessage: (conversationId: string, fileName: string, bytes: number[], durationMs: number) =>
    invoke<Message>("lc_send_voice_message", { conversationId, fileName, bytes, durationMs }),
  sendGameFrame: (targetDeviceId: string | null, frame: GameFrame) =>
    invoke<void>("lc_send_game_frame", { targetDeviceId, frame }),
  sendCallSignal: (targetDeviceId: string, frame: CallSignal) =>
    invoke<void>("lc_send_call_signal", { targetDeviceId, frame }),
  sendNudge: (targetDeviceId: string) => invoke<Nudge>("lc_send_nudge", { targetDeviceId }),
  revealAndShakeMainWindow: () => invoke<void>("lc_reveal_and_shake_main_window"),
  sendQuickAlert: (content: string, mode: PetAlertMode = "normal", senderCredibility?: number) =>
    invoke<QuickAlert>("lc_send_quick_alert", { content, mode, senderCredibility }),
  simulateQuickAlert: (simulatedDeviceId: string, content: string, mode: PetAlertMode, displaySimulationLabel: boolean) =>
    invoke<QuickAlert>("lc_simulate_quick_alert", { simulatedDeviceId, content, mode, displaySimulationLabel }),
  sendQuickAlertFeedback: (alertId: string, alertSenderDeviceId: string, result: "real" | "false") =>
    invoke<QuickAlertFeedback>("lc_send_quick_alert_feedback", { alertId, alertSenderDeviceId, result }),
  resetQuickAlertCredibility: (targetDeviceId: string) =>
    invoke<QuickAlertTrustReset>("lc_send_quick_alert_trust_reset", { targetDeviceId }),
  sendAdminDiscoMode: (targetDeviceId: string, durationMs = 60_000) =>
    invoke<AdminDiscoMode>("lc_send_admin_disco_mode", { targetDeviceId, durationMs }),
  sendAdminAlertMode: (targetDeviceId: string, mode: PetAlertMode) =>
    invoke<AdminAlertMode>("lc_send_admin_alert_mode", { targetDeviceId, mode }),
  sendAdminAlertPushPolicy: (targetDeviceId: string, minCredibility: number, minCredibilityLocked: boolean) =>
    invoke<AdminAlertPushPolicy>("lc_send_admin_alert_push_policy", { targetDeviceId, minCredibility, minCredibilityLocked }),
  listAdminNotifications: () => invoke<AdminNotification[]>("lc_list_admin_notifications"),
  sendAdminNotification: (targetDeviceId: string | null, targetScope: "device" | "all_online", title: string, content: string, template: string, supportUrl: string | null, displayMode: string, deadlineAt: number | null, timeoutPolicy: string, forceOpenMainWindow: boolean) =>
    invoke<AdminNotification[]>("lc_send_admin_notification", { targetDeviceId, targetScope, title, content, template, supportUrl, displayMode, deadlineAt, timeoutPolicy, forceOpenMainWindow }),
  submitAdminNotification: (notificationId: string) =>
    invoke<AdminNotification>("lc_submit_admin_notification", { notificationId }),
  decideAdminNotification: (notificationId: string, decision: "approved" | "rejected" | "revoked") =>
    invoke<AdminNotification>("lc_decide_admin_notification", { notificationId, decision }),
  listDesktopPets: () => invoke<DesktopPetRegistrySnapshot>("lc_list_desktop_pets"),
  refreshDesktopPets: () => invoke<DesktopPetRegistrySnapshot>("lc_refresh_desktop_pets"),
  importDesktopPet: (sourcePath: string) =>
    invoke<DesktopPetPackage>("lc_import_desktop_pet", { sourcePath }),
  removeDesktopPet: (petId: string) => invoke<void>("lc_remove_desktop_pet", { petId }),
  selectDesktopPet: (petId: string) =>
    invoke<DesktopPetSettings>("lc_select_desktop_pet", { petId }),
  getDesktopPetSettings: () => invoke<DesktopPetSettings>("lc_get_desktop_pet_settings"),
  updateDesktopPetSettings: (settings: DesktopPetSettings) =>
    invoke<DesktopPetSettings>("lc_update_desktop_pet_settings", { settings }),
  updateDesktopPetPlaybackConfig: (petId: string, configs: Record<string, PetStatePlaybackConfig>) =>
    invoke<DesktopPetPackage>("lc_update_desktop_pet_playback_config", { petId, configs }),
  openDesktopPetFolder: () => invoke<void>("lc_open_desktop_pet_folder"),
  setDesktopPetEnabled: (enabled: boolean) => invoke<void>("lc_set_desktop_pet_enabled", { enabled }),
  updateDesktopPetState: (petState: DesktopPetRuntimeState) =>
    invoke<void>("lc_update_desktop_pet_state", { petState }),
  registerDesktopPetSendHotkey: (hotkey: string) => invoke<void>("lc_register_desktop_pet_send_hotkey", { hotkey }),
  registerDesktopPetStopHotkey: (hotkey: string) => invoke<void>("lc_register_desktop_pet_stop_hotkey", { hotkey }),
  startMainWindowDrag: () => invoke<void>("lc_start_main_window_drag"),
  minimizeMainWindow: () => invoke<void>("lc_minimize_main_window"),
  toggleMainWindowMaximized: () => invoke<void>("lc_toggle_main_window_maximized"),
  repairWindowsFirewall: () => invoke<string>("lc_repair_windows_firewall"),
  hideToTray: () => invoke<void>("lc_hide_to_tray"),
  showFromTray: () => invoke<void>("lc_show_from_tray"),
  updateTrayAttention: (items: TrayAttentionItem[]) => invoke<void>("lc_update_tray_attention", { items }),
  quitApp: () => invoke<void>("lc_quit_app"),
  // 局域网新消息的系统通知 + 提示音。与 CICD 部署成功通知同一实现路径
  // （tray_notification.rs 的 play_notification_sound + notify_rust）。
  notifyLanMessage: (fromName: string, content: string) =>
    invoke<{ success: boolean }>("notify_lan_message", { fromName, content }),
};



