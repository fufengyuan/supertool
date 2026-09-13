import { defineStore } from "pinia";
import { Store } from "@tauri-apps/plugin-store";
import { isTauri } from "./tauri-api";

export interface UserSettings {
    theme: "cupcake" | "sunset";
    language: "en-US" | "zh-CN";
    httpProxy: string;
}

const defaultSettings: UserSettings = {
    theme: "cupcake",
    language: "zh-CN",
    httpProxy: "",
};

const LS_KEY = "supertool_settings";

let diskStore: Store | null = null;

export const useSettingsStore = defineStore("settings", {
    state: (): UserSettings => ({
        ...defaultSettings,
    }),

    actions: {
        async initializeSettings() {
            try {
                if (isTauri()) {
                    // 桌面端：tauri-plugin-store 持久化到 settings.json
                    if (!diskStore) {
                        diskStore = await Store.load("settings.json");
                    }
                    const loadedSettings = await diskStore.get<UserSettings>("userSettings");
                    if (loadedSettings) {
                        this.$patch(loadedSettings);
                    }
                } else {
                    // Web 端：localStorage 兜底（@tauri-apps/plugin-store 在浏览器环境
                    // 内部走 __TAURI_INTERNALS__.invoke 必然抛错，2026-09-13 修复）
                    const raw = localStorage.getItem(LS_KEY);
                    if (raw) {
                        this.$patch(JSON.parse(raw));
                    }
                }
            } catch (error) {
                console.error("Failed to load settings:", error);
            }
        },

        async updateAndSaveSettings(newSettings: Partial<UserSettings>) {
            try {
                this.$patch(newSettings);
                if (isTauri()) {
                    if (!diskStore) {
                        diskStore = await Store.load("settings.json");
                    }
                    await diskStore.set("userSettings", this.$state);
                    await diskStore.save();
                } else {
                    localStorage.setItem(LS_KEY, JSON.stringify(this.$state));
                }
            } catch (error) {
                console.error("Failed to save settings:", error);
            }
        },
    },
});
