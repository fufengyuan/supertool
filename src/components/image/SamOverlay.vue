<template>
  <!--
    SAM 点选叠层：点击打正/负样本点，实时显示已打的点。

    # 交互设计：为什么是"打点"而不是"涂框"

    SAM 的提示可以是点、框、掩码。点最省事且**可迭代** —— 第一点分错了，
    再点一个负样本就能纠正，不用重来。框选对"选中某个人/某件物品"
    反而不如点选直观（框很难正好套住目标）。

    正/负样本必须能**同时存在**：只打正样本时，模型容易把"相似的东西"
    一起选进来（比如选一个人，把旁边的人也选了）。加个负样本立刻纠正。
  -->
  <div
    ref="rootRef"
    class="sam-layer absolute inset-0 cursor-crosshair"
    @click="onClick"
    @contextmenu.prevent="onRightClick"
  >
    <!-- 已打的点 -->
    <div
      v-for="(p, i) in points"
      :key="i"
      class="sam-point"
      :class="p.label === 1 ? 'sam-point-pos' : 'sam-point-neg'"
      :style="{ left: `${p.x * displayW}px`, top: `${p.y * displayH}px` }"
      :title="p.label === 1 ? '保留（正样本）' : '排除（负样本）'"
    >
      {{ p.label === 1 ? '+' : '−' }}
    </div>

    <!-- 空状态提示 -->
    <div v-if="points.length === 0" class="sam-hint pointer-events-none">
      点击要抠出的主体（右键点击可排除多余部分）
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'SamOverlay' })

import { ref } from 'vue'

export interface SamPoint {
  /** 比例坐标（0..1）。 */
  x: number
  y: number
  /** 1=正样本（保留），0=负样本（排除）。 */
  label: number
}

const props = defineProps<{
  points: SamPoint[]
  displayW: number
  displayH: number
}>()

const emit = defineEmits<{
  (e: 'add', point: SamPoint): void
}>()

const rootRef = ref<HTMLDivElement>()

function toRelative(e: MouseEvent): SamPoint | null {
  const rect = rootRef.value?.getBoundingClientRect()
  if (!rect || rect.width <= 0 || rect.height <= 0) {
    return null
  }
  return {
    x: (e.clientX - rect.left) / rect.width,
    y: (e.clientY - rect.top) / rect.height,
    label: 1,
  }
}

function onClick(e: MouseEvent) {
  const p = toRelative(e)
  if (p) {
    emit('add', { ...p, label: 1 })
  }
}

/** 右键 = 负样本（排除）。比"先切模式再点"快得多。 */
function onRightClick(e: MouseEvent) {
  const p = toRelative(e)
  if (p) {
    emit('add', { ...p, label: 0 })
  }
}

void props
</script>

<style scoped>
.sam-layer {
  touch-action: none;
}
.sam-point {
  position: absolute;
  width: 18px;
  height: 18px;
  margin-left: -9px;
  margin-top: -9px;
  border-radius: 50%;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 13px;
  font-weight: 700;
  color: #fff;
  pointer-events: none;
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.35);
}
.sam-point-pos {
  background: #16a34a;
  border: 2px solid #fff;
}
.sam-point-neg {
  background: #dc2626;
  border: 2px solid #fff;
}
.sam-hint {
  position: absolute;
  left: 50%;
  bottom: 12px;
  transform: translateX(-50%);
  font-size: 11px;
  padding: 4px 10px;
  border-radius: 6px;
  background: rgba(0, 0, 0, 0.55);
  color: #fff;
  white-space: nowrap;
}
</style>