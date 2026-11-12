#!/usr/bin/env python3
"""科技风默认主题的回归防线（CSS 侧）。

为什么单独用脚本而不是 vitest：
  `src/styles.css` 经 Vite 的 CSS 管线处理，测试里用
  `import.meta.glob('?raw')` 读它拿到的是**空字符串**（实测），
  任何基于它的断言都会失效/假绿。这里直接读文件文本，与
  `scripts/page_transition_guard.py` 同一套路。

守住三件事（2026-11-12 用户明确否定原「浅色 + 薄荷绿」cupcake 主题）：
  1. 自定义主题 `supertool` 存在且 `default: true` + `color-scheme: dark`；
  2. 旧默认 `cupcake` 不再带 `--default` 标记（否则会回退成薄荷绿）；
  3. 科技风氛围样式（背景光晕/霓虹按钮）只在 `[data-theme="supertool"]` 下生效，
     不污染浅色主题。

用法：python3 scripts/theme_guard.py  （0 = 通过，1 = 违规）
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STYLES = ROOT / "src" / "styles.css"
SETTINGS = ROOT / "src" / "utils" / "settings.ts"
SETTINGS_VIEW = ROOT / "src" / "views" / "settings" / "SettingsView.vue"
ROUTER = ROOT / "src" / "router" / "index.ts"

# 浅色专用的 pastel 组合（bg-*-50/100 / text-*-700+）：必须带 dark: 变体
PASTEL_RE = re.compile(
    r"\b(?:bg-(?:red|green|blue|yellow|indigo|purple|orange|amber|emerald|sky|rose|gray|slate|teal|cyan)-(?:50|100))\b"
    r"|\b(?:text-(?:red|green|blue|yellow|indigo|purple|orange|amber|emerald|sky|rose|gray|slate|teal|cyan)-(?:700|800|900))\b"
)


def route_pages():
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

    # 1) 自定义主题块：name/default/color-scheme 必须在同一个 @plugin 块里
    blocks = re.findall(r'@plugin\s+"daisyui/theme"\s*\{(.*?)\n\}', css, re.S)
    tech = [b for b in blocks if re.search(r'name:\s*"supertool"', b)]
    if not tech:
        problems.append('styles.css 缺少 @plugin "daisyui/theme" { name: "supertool" } 块')
    else:
        body = tech[0]
        if not re.search(r"default:\s*true", body):
            problems.append("supertool 主题未标记 default: true —— 新装用户不会看到科技风")
        if not re.search(r"color-scheme:\s*dark", body):
            problems.append("supertool 主题必须 color-scheme: dark（科技风是深色底）")
        for token in ["--color-base-100", "--color-primary", "--color-base-content"]:
            if token not in body:
                problems.append(f"supertool 主题缺少 {token}（daisyUI 会回落默认色）")

    # 2) 旧默认 cupcake 不得再是默认
    if "cupcake --default" in css:
        problems.append("cupcake 仍带 --default 标记 —— 会与 supertool 冲突/回退成薄荷绿")

    # 3) 氛围样式必须限定在科技主题下（不能全局污染浅色主题）
    for selector in ["html[data-theme=\"supertool\"] body", "html[data-theme=\"supertool\"] .btn-primary"]:
        if selector not in css:
            problems.append(f"缺少科技风样式作用域：{selector}")
    # 反向：赤手空拳的 body 背景规则不允许出现（会覆盖两套主题）
    for m in re.finditer(r"(?m)^body\s*\{", css):
        after = css[m.end():m.end() + 400]
        if "background" in after:
            problems.append("存在全局 body{background…} 规则 —— 主题背景应限定在 [data-theme] 作用域")
            break

    # 4) dark: 变体必须跟随 data-theme（否则深色主题里 dark: 不生效）
    if "@custom-variant dark" not in css:
        problems.append("styles.css 缺少 @custom-variant dark —— Tailwind 默认按系统偏好，主题会错乱")
    else:
        block = css.split("@custom-variant dark", 1)[1][:500]
        for name in ['[data-theme="supertool"]', '[data-theme="sunset"]']:
            if name not in block:
                problems.append(f"dark: 变体未包含 {name}")

    # 5) 页面宽度统一收口（各页不得再自带窄容器居中）
    if "main > :not(.fixed)" not in css or "max-width: 1440px" not in css:
        problems.append("styles.css 缺少统一页面宽度规则 `main > :not(.fixed) { max-width: 1440px }`")
    for page in route_pages():
        src = page.read_text(encoding="utf-8")
        m = re.search(r'max-w-[^\s"]+\s+mx-auto', src)
        if m:
            problems.append(
                f"{page.relative_to(ROOT)} 仍有页面级窄容器 `{m.group(0)}` —— 会导致该页与其它页左边缘错位"
            )

    # 6) 浅色专用 pastel 必须带 dark: 兜底（否则深色主题下是白底浅字）
    scan_dirs = [ROOT / "src" / "views", ROOT / "src" / "components"]
    for d in scan_dirs:
        for f in d.rglob("*.vue"):
            for lineno, line in enumerate(f.read_text(encoding="utf-8").splitlines(), 1):
                if "dark:" in line:
                    continue
                if PASTEL_RE.search(line):
                    problems.append(
                        f"{f.relative_to(ROOT)}:{lineno} 使用了浅色专用色但缺少 dark: 兜底"
                    )

    # 7) 默认主题与设置项（与 vitest 侧互相印证，防止只改一处）
    settings = SETTINGS.read_text(encoding="utf-8")
    if not re.search(r'theme:\s*"supertool"', settings):
        problems.append('settings.ts 的默认主题不是 "supertool"')
    view = SETTINGS_VIEW.read_text(encoding="utf-8")
    for name in ["supertool", "cupcake", "sunset"]:
        if f"value: '{name}'" not in view:
            problems.append(f"设置页缺少主题选项 {name}")

    if problems:
        print("✗ 科技风主题防线：发现 %d 处违规\n" % len(problems))
        for p in problems:
            print("  • " + p)
        return 1

    print("✓ 科技风主题防线通过：supertool 默认深色 + 三套主题可选 + 氛围样式已限定作用域")
    return 0


if __name__ == "__main__":
    sys.exit(main())
