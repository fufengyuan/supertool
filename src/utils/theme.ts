import { ref, watch } from "vue";
import { useSettingsStore, isDarkTheme, type ThemeName } from "./settings";

/**
 * 主题顺序（设置页与快捷键切换都按此顺序）。
 * 先深色风格、后浅色，科技风固定第一位（默认主题）。
 */
const THEME_ORDER: ThemeName[] = [
    "supertool",
    "cyber",
    "obsidian",
    "ocean",
    "aurora",
    "daylight",
    "sand",
    "mist",
    "cupcake",
    "sunset",
];

const currentTheme = ref<ThemeName>("supertool");

export function useTheme() {
    const settingsStore = useSettingsStore();

    // 应用主题到文档
    const applyTheme = (theme: ThemeName) => {
        // 更新 data-theme 属性
        if (typeof document !== "undefined") {
            document.documentElement.setAttribute("data-theme", theme);
            // 明暗语义单独暴露：scoped CSS / 第三方样式用它判断，避免到处枚举主题名
            document.documentElement.setAttribute(
                "data-theme-kind",
                isDarkTheme(theme) ? "dark" : "light",
            );
        }

        currentTheme.value = theme;
        return theme;
    };

    // 初始化主题
    const initializeTheme = () => {
        const theme = settingsStore.theme;
        applyTheme(theme);
    };

    // 循环切换主题（键盘快捷键用）：科技风 → 浅色 → 深色 → 科技风
    const toggleTheme = async () => {
        const idx = THEME_ORDER.indexOf(settingsStore.theme);
        const newTheme = THEME_ORDER[(idx + 1) % THEME_ORDER.length];
        await settingsStore.updateAndSaveSettings({ theme: newTheme });
        applyTheme(newTheme);
    };

    // 设置特定主题
    const setTheme = async (theme: ThemeName) => {
        await settingsStore.updateAndSaveSettings({ theme });
        applyTheme(theme);
    };

    // 监听设置变化
    watch(
        () => settingsStore.theme,
        (newTheme) => {
            applyTheme(newTheme);
        },
    );

    return {
        currentTheme: currentTheme.value,
        initializeTheme,
        toggleTheme,
        setTheme,
        applyTheme,
    };
}
