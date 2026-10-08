<template>
  <div class="space-y-2.5">
    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">旋转</div>
      <div class="grid grid-cols-4 gap-1">
        <button
          v-for="r in ROTATES"
          :key="r.angle"
          class="flex flex-col items-center gap-1 py-1.5 rounded-md text-[10px] transition-colors"
          :class="t.rotate === r.angle
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          :title="r.hint"
          @click="setRotate(r.angle)"
        >
          <SvgIcon :name="r.icon" :size="12" />
          <span>{{ r.label }}</span>
        </button>
      </div>
    </div>

    <div>
      <div class="text-[10px] font-medium text-base-content/70 mb-1.5">翻转</div>
      <div class="grid grid-cols-2 gap-1">
        <button
          class="flex items-center justify-center gap-1.5 py-1.5 rounded-md text-[10px] transition-colors"
          :class="t.flipH
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          @click="toggleFlipH"
        >
          <SvgIcon name="flipHorizontal" :size="12" />
          水平镜像
        </button>
        <button
          class="flex items-center justify-center gap-1.5 py-1.5 rounded-md text-[10px] transition-colors"
          :class="t.flipV
            ? 'bg-primary text-primary-content shadow-sm'
            : 'bg-base-200 text-base-content/60 hover:bg-base-300'"
          @click="toggleFlipV"
        >
          <SvgIcon name="flipVertical" :size="12" />
          垂直镜像
        </button>
      </div>
    </div>

    <!-- 重置：旋转/翻转容易点到，给一个一键回正 -->
    <button
      class="btn btn-ghost btn-xs w-full text-[10px] gap-1"
      :disabled="isIdentity"
      @click="resetGeometry"
    >
      <SvgIcon name="refresh" :size="10" />
      恢复原方向
    </button>

    <p class="text-[10px] text-base-content/40 leading-relaxed">
      旋转按 90° 步进（不损失画质）。任意角度旋转会重新采样并产生空白角，
      不属于此功能范畴。
    </p>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'GeometryPanel' })

import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed } from 'vue'
import type { ImageTransform, RotateAngle } from '@/utils/imageOps'
import { IDENTITY_TRANSFORM } from '@/utils/imageOps'

const props = defineProps<{ t: ImageTransform }>()

const emit = defineEmits<{
  (e: 'commit', mutate: (s: { transform: ImageTransform }) => void): void
}>()

const ROTATES: { angle: RotateAngle; label: string; icon: string; hint: string }[] = [
  { angle: 0, label: '0°', icon: 'image', hint: '不旋转' },
  { angle: 90, label: '90°', icon: 'rotateRight', hint: '顺时针 90°' },
  { angle: 180, label: '180°', icon: 'refresh', hint: '旋转 180°' },
  { angle: 270, label: '270°', icon: 'rotateLeft', hint: '逆时针 90°' },
]

const isIdentity = computed(
  () =>
    props.t.rotate === IDENTITY_TRANSFORM.rotate &&
    props.t.flipH === IDENTITY_TRANSFORM.flipH &&
    props.t.flipV === IDENTITY_TRANSFORM.flipV,
)

function setRotate(angle: RotateAngle) {
  emit('commit', (s) => {
    s.transform.rotate = angle
  })
}

function toggleFlipH() {
  emit('commit', (s) => {
    s.transform.flipH = !s.transform.flipH
  })
}

function toggleFlipV() {
  emit('commit', (s) => {
    s.transform.flipV = !s.transform.flipV
  })
}

function resetGeometry() {
  emit('commit', (s) => {
    s.transform = { ...IDENTITY_TRANSFORM }
  })
}
</script>