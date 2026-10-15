#!/usr/bin/env python3
"""找「被 v-if 隐藏、但其值仍参与逻辑」的控件 —— 同类缺陷的扫描器。

## 为什么需要它

`EncryptTool.vue` 曾把「密文格式」下拉写成：

    v-if="mode === 'encrypt' || !isAsymmetric"

于是 SM2/RSA 解密时下拉**消失**，而解密分支照样读 `cipherFormat.value`
决定按 hex 还是 base64 解析 —— 用户对一个**决定成败的开关失明**：
工具自己输出的 hex 密文切到解密后粘回去直接失败，占位符还写着 base64。

## 我第一版判据是错的结构

第一版只检查 v-if 是否在**控件自己的标签**上：

    re.finditer(r'<(select|input)[^>]*v-if="[^"]*"[^>]*>', tpl)

而 v-if 通常写在**父元素**（label/div）上 —— 上面那个真实案例
v-if 就在父 `<label>` 上，判据返回 0，即"没找到"，
差点让人以为"这类问题不存在"。用探针（把已知案例喂进去）才发现失效。

## 正确做法：栈式解析祖先链

逐个扫描标签、维护开/闭栈；控件位置处**栈里所有元素**的 v-if
都算它的隐藏条件。

## 使用前提（重要）

报出的候选**绝大多数是正常模式** —— 例如

    <div v-if="isOpen"> ... <input v-model="query" />

`query` 只在面板打开时有意义，这是对的。
**只有「隐藏条件与值的用途无关」才是缺陷**
（如按"是否加密模式"隐藏一个决定"解析格式"的控件）。

因此本脚本只是**候选筛选器，每条都要人工判断**，不能当缺陷清单用。
收尾时人工确认过一次（2026-10-16）：45 个候选中除 EncryptTool
（已修）外无同类缺陷。
"""
import os
import re
import sys

VOID_TAGS = {"input", "img", "br", "hr", "option", "source", "meta", "link"}
TAG_RE = re.compile(r"<(/?)([a-zA-Z][a-zA-Z0-9-]*)([^>]*?)(/?)>")
VIF_RE = re.compile(r'v-if="([^"]*)"')
BIND_RE = re.compile(r'<(select|input|textarea)[^>]*v-model="(\w+)"')


def ancestors_with_vif(tpl: str, pos: int):
    """返回 pos 位置处**栈中所有**带 v-if 的祖先（tag, 条件）。"""
    stack = []
    out = []
    for m in TAG_RE.finditer(tpl[:pos]):
        closing, tag, attrs, selfclose = m.groups()
        if closing:
            if stack and stack[-1][0] == tag:
                stack.pop()
            continue
        if selfclose or tag in VOID_TAGS:
            if "v-if" in attrs:
                mv = VIF_RE.search(attrs)
                out.append((tag, mv.group(1) if mv else ""))
            continue
        stack.append((tag, attrs))
    for tag, attrs in stack:
        if "v-if" in attrs:
            mv = VIF_RE.search(attrs)
            out.append((tag, mv.group(1) if mv else ""))
    return out


def self_test() -> bool:
    """探针自检：喂已知案例，判据必须能命中。

    这条**必须有** —— 我第一版的判据就是静默失效（返回 0 个候选），
    看起来像"没问题"，实际是"看不见"。自检能立刻暴露这种失效。
    """
    probe = (
        '<div><label v-if="mode === \'encrypt\' || !isAsymmetric">'
        '<select v-model="cipherFormat"><option>h</option></select>'
        "</label></div>"
    )
    pos = probe.index('v-model="cipherFormat"')
    got = ancestors_with_vif(probe, pos)
    if not got:
        print("❌ 自检失败：判据无法识别父元素上的 v-if —— 结果不可信！")
        return False
    print("✅ 自检通过：能识别父元素 v-if（%s = %s）" % (got[-1][0], got[-1][1]))
    return True


def main(root: str = "src") -> int:
    if not self_test():
        return 2
    hits = []
    for dirpath, _, files in os.walk(root):
        if "__tests__" in dirpath:
            continue
        for f in files:
            if not f.endswith(".vue"):
                continue
            path = os.path.join(dirpath, f)
            try:
                t = open(path, encoding="utf-8", errors="ignore").read()
            except OSError:
                continue
            if "<script" not in t or "</template>" not in t:
                continue
            tpl = t[: t.find("</template>")]
            script = t[t.find("<script") :]
            for m in BIND_RE.finditer(tpl):
                var = m.group(2)
                ann = ancestors_with_vif(tpl, m.start())
                if not ann:
                    continue
                # 除 v-model 外还有读取，才可能"隐藏了却仍被用"
                if len(re.findall(r"\b" + var + r"\.value\b", script)) < 2:
                    continue
                line = tpl[: m.start()].count("\n") + 1
                hits.append((path.replace("src/", ""), line, m.group(1), var, ann[-1][1]))
    print("候选 %d 个（每条都要人工确认，多数是正常的显示条件）" % len(hits))
    for h in hits:
        print("  %s:%d  <%s v-model=%s>  隐藏条件: %s" % (h[0], h[1], h[2], h[3], h[4]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
