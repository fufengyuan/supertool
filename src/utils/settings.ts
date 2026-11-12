import { defineStore } from "pinia";
import { Store } from "@tauri-apps/plugin-store";
import { isTauri } from "./tauri-api";

/** 主题名（与 src/styles.css 中 daisyUI 主题声明必须一致） */
export type ThemeName =
    | "supertool"
    | "cyber"
    | "obsidian"
    | "ocean"
    | "aurora"
    | "daylight"
    | "sand"
    | "mist"
    | "cupcake"
    | "sunset";

/** 浅色主题集合；其余一律按深色处理（侧栏/图标对比度、dark: 变体都依赖它） */
export const LIGHT_THEMES: readonly ThemeName[] = ["aurora", "daylight", "sand", "mist", "cupcake"];

/** 主题是否为深色底 */
export function isDarkTheme(theme: ThemeName): boolean {
    return !LIGHT_THEMES.includes(theme);
}

export interface UserSettings {
    theme: ThemeName;
    /** 主题迁移版本：2 = 已切到科技风默认主题（老用户只迁移一次） */
    themeVersion?: number;
    language: "en-US" | "zh-CN";
    httpProxy: string;
}

const THEME_VERSION = 2;

const defaultSettings: UserSettings = {
    theme: "supertool",
    themeVersion: THEME_VERSION,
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
            // 加载完成后做一次性主题迁移（必须在 patch 之后，否则会覆盖磁盘值判断）
            await this.migrateThemeIfNeeded();
        },

        /**
         * 一次性主题迁移（2026-11-12）。
         *
         * 老用户的 settings.json 里存的是 `cupcake`（旧默认，浅色薄荷绿）。
         * 新默认主题换成科技风后，若不做迁移，**只有全新安装**的人才看到新主题 ——
         * 老用户会一直停留在旧配色。这里只迁移「仍是旧默认 cupcake」的用户；
         * 显式选过 sunset（深色）的人保留自己的选择。
         * 迁移完成后 `themeVersion` 落盘，之后用户在设置里怎么切换都不会被覆盖。
         */
        async migrateThemeIfNeeded() {
            if (this.themeVersion === THEME_VERSION) {return;}
            const nextTheme: ThemeName = this.theme === "cupcake" ? "supertool" : this.theme;
            await this.updateAndSaveSettings({
                theme: nextTheme,
                themeVersion: THEME_VERSION,
            });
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
