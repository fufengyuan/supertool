#!/usr/bin/env python3
"""多主题 + 全站对齐的回归防线（CSS / 跨文件一致性侧）。

为什么单独用脚本而不是 vitest：
  `src/styles.css` 经 Vite 的 CSS 管线处理，测试里用
  `import.meta.glob('?raw')` 读它拿到的是**空字符串**（实测），
  任何基于它的断言都会失效/假绿。这里直接读文件文本。

守住的事（2026-11-12）：
  1. 主题声明完整：每套主题都在 ThemeName 联合类型、设置页选项、THEME_ORDER 三处登记；
     有且仅有一套 default（supertool），旧默认 cupcake 不得再带 --default。
  2. dark: 变体覆盖**所有**深色主题（否则深色主题里 dark: 样式不生效）。
  3. 页面宽度统一：`main > :not(.fixed)` 限宽 1440；路由页不得自带 `max-w-* mx-auto`。
  4. 浅色专用色（bg-*-50/100、text-*-700+）必须带 dark: 兜底。

用法：python3 scripts/theme_guard.py  （0 = 通过，1 = 违规）
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STYLES = ROOT / "src" / "styles.css"
SETTINGS = ROOT / "src" / "utils" / "settings.ts"
THEME = ROOT / "src" / "utils" / "theme.ts"
SETTINGS_VIEW = ROOT / "src" / "views" / "settings" / "SettingsView.vue"
ROUTER = ROOT / "src" / "router" / "index.ts"

# daisyUI 内置主题（不在 @plugin "daisyui/theme" 块里声明，但可选）
BUILTIN_THEMES = {"cupcake": False, "sunset": True}  # name -> is_dark

PASTEL_RE = re.compile(
    r"\b(?:bg-(?:red|green|blue|yellow|indigo|purple|orange|amber|emerald|sky|rose|gray|slate|teal|cyan)-(?:50|100))\b"
    r"|\b(?:text-(?:red|green|blue|yellow|indigo|purple|orange|amber|emerald|sky|rose|gray|slate|teal|cyan)-(?:700|800|900))\b"
)


def declared_themes(css: str) -> dict:
    """解析 @plugin "daisyui/theme" 块：name -> {dark, default}"""
    themes = {}
    for body in re.findall(r'@plugin\s+"daisyui/theme"\s*\{(.*?)\n\}', css, re.S):
        m = re.search(r'name:\s*"([^"]+)"', body)
        if not m:
            continue
        themes[m.group(1)] = {
            "dark": bool(re.search(r"color-scheme:\s*dark", body)),
            "default": bool(re.search(r"default:\s*true", body)),
        }
    return themes


def route_pages() -> list:
    src = ROUTER.read_text(encoding="utf-8")
    pages = []
    for rel in re.findall(r"import\('(\.\./views/[^']+\.vue)'\)", src):
        p = (ROOT / "src" / "router" / rel).resolve()
        if p.exists() and p not in pages:
            pages.append(p)
    return pages


def main() -> int:
    problems = []
    css = STYLES.read_text(encoding="utf-8")
    settings = SETTINGS.read_text(encoding="utf-8")
    theme_ts = THEME.read_text(encoding="utf-8")
    view = SETTINGS_VIEW.read_text(encoding="utf-8")

    themes = declared_themes(css)
    all_names = list(themes.keys()) + [n for n in BUILTIN_THEMES if n not in themes]
    dark_names = [n for n, v in themes.items() if v["dark"]]
    dark_names += [n for n, is_dark in BUILTIN_THEMES.items() if is_dark and n not in dark_names]

    # 1) 默认主题：有且仅有 supertool，且必须是深色
    defaults = [n for n, v in themes.items() if v["default"]]
    if defaults != ["supertool"]:
        problems.append(f"默认主题必须是且仅是 supertool，当前为 {defaults or '（无）'}")
    if "supertool" in themes and not themes["supertool"]["dark"]:
        problems.append("supertool 必须 color-scheme: dark（科技风是深色底）")
    for token in ["--color-base-100", "--color-primary", "--color-base-content"]:
        if token not in css.split('name: "supertool"', 1)[1].split("\n}", 1)[0]:
            problems.append(f"supertool 主题缺少 {token}")
    if "cupcake --default" in css:
        problems.append("cupcake 仍带 --default 标记 —— 会与 supertool 冲突")

    # 2) 三处登记必须一致
    union = re.search(r"export type ThemeName\s*=([^;]+);", settings)
    if not union:
        problems.append("settings.ts 缺少 ThemeName 联合类型")
    else:
        for name in all_names:
            if f'"{name}"' not in union.group(1):
                problems.append(f"ThemeName 未包含主题 {name}")
    for name in all_names:
        if f"value: '{name}'" not in view and f'value: "{name}"' not in view:
            problems.append(f"设置页缺少主题选项 {name}")
    order = re.search(r"THEME_ORDER:\s*ThemeName\[\]\s*=\s*\[(.*?)\];", theme_ts, re.S)
    if not order:
        problems.append("theme.ts 缺少 THEME_ORDER")
    else:
        listed = re.findall(r'"([^"]+)"', order.group(1))
        for name in all_names:
            if name not in listed:
                problems.append(f"THEME_ORDER 未包含主题 {name}")

    # 3) dark: 变体覆盖所有深色主题
    if "@custom-variant dark" not in css:
        problems.append("styles.css 缺少 @custom-variant dark")
    else:
        block = css.split("@custom-variant dark", 1)[1][:1200]
        for name in dark_names:
            if f'[data-theme="{name}"]' not in block:
                problems.append(f"dark: 变体未包含深色主题 {name}")

    # 4) 统一页面左边缘：宽度 100%，禁止再引入 max-width + 居中
    if "main > :not(.fixed)" not in css:
        problems.append("styles.css 缺少统一页面宽度规则 main > :not(.fixed)")
    else:
        rule = css.split("main > :not(.fixed)", 1)[1].split("}", 1)[0]
        if "max-width" in rule or "margin-inline: auto" in rule:
            problems.append(
                "main > :not(.fixed) 不得使用 max-width + margin:auto —— 宽窗口下会让整页居中、多出左边距"
            )
    for page in route_pages():
        m = re.search(r'max-w-[^\s"]+\s+mx-auto', page.read_text(encoding="utf-8"))
        if m:
            problems.append(
                f"{page.relative_to(ROOT)} 仍有页面级窄容器 `{m.group(0)}` —— 会导致左边缘错位"
            )

    # 5) 明暗语义：data-theme-kind 必须由 theme.ts 写入；禁止再用不存在的 dark/light 主题名
    if "data-theme-kind" not in theme_ts:
        problems.append("theme.ts 未写 data-theme-kind —— scoped 样式无法判断明暗")
    for d in [ROOT / "src" / "views", ROOT / "src" / "components", ROOT / "src" / "layouts"]:
        for f in list(d.rglob("*.vue")) + list(d.rglob("*.css")):
            if re.search(r"""data-theme\s*=\s*["'](dark|light)["']""", f.read_text(encoding="utf-8")):
                problems.append(f"{f.relative_to(ROOT)} 使用了不存在的主题名 dark/light（应为 data-theme-kind）")

    # 6) 浅色 pastel 必须有 dark: 兜底
    for d in [ROOT / "src" / "views", ROOT / "src" / "components"]:
        for f in d.rglob("*.vue"):
            for lineno, line in enumerate(f.read_text(encoding="utf-8").splitlines(), 1):
                if "dark:" not in line and PASTEL_RE.search(line):
                    problems.append(f"{f.relative_to(ROOT)}:{lineno} 浅色专用色缺少 dark: 兜底")

    if problems:
        print(f"✗ 主题/对齐防线：发现 {len(problems)} 处违规\n")
        for p in problems:
            print("  • " + p)
        return 1

    print(
        f"✓ 主题/对齐防线通过：{len(all_names)} 套主题（{'/'.join(all_names)}）"
        f" · 默认 supertool · dark 变体覆盖 {len(dark_names)} 套深色主题 · 页面宽度统一 · 明暗语义一致"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
