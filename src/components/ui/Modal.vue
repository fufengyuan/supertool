<template>
  <Teleport to="body">
    <dialog ref="dialogRef" class="modal" :class="{ 'modal-open': modelValue }" @close="handleClose">
      <div class="modal-box w-full" :style="{ maxWidth: width, maxHeight: maxHeight }">
        <form method="dialog">
          <button v-if="showClose" class="btn btn-sm btn-circle btn-ghost absolute right-2 top-2 text-base-content/60 hover:text-base-content" @click="close"><SvgIcon name="x" size="14" /></button>
        </form>
        <h3 v-if="title" class="text-lg font-bold mb-2">{{ title }}</h3>
        <slot name="header" />
        <div class="py-2">
          <slot />
        </div>
        <div v-if="$slots.footer" class="modal-action">
          <slot name="footer" />
        </div>
      </div>
      <form method="dialog" class="modal-backdrop">
        <button @click="close">{{ t('common.close') }}</button>
      </form>
    </dialog>
  </Teleport>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import SvgIcon from '@/components/ui/SvgIcon.vue'

// Modal 是**全局外壳**（每个弹窗都经它），文案必须走 i18n：
// `common.close` 键早已存在，但这里写死了中文 —— 切 English 后
// 每个弹窗的关闭按钮都还是中文（2026-10-15 排查 i18n 覆盖率时发现）。
const { t } = useI18n()

const props = defineProps({
  modelValue: {
    type: Boolean,
    default: false,
  },
  title: {
    type: String,
    default: '',
  },
  showClose: {
    type: Boolean,
    default: true,
  },
  width: {
    type: String,
    default: '560px',
  },
  maxHeight: {
    type: String,
    default: '85vh',
  },
})

const emit = defineEmits(['update:modelValue', 'close'])
const dialogRef = ref<HTMLDialogElement | null>(null)

watch(() => props.modelValue, (val) => {
  const el = dialogRef.value
  if (!el) {return}
  if (val) {
    el.showModal()
  } else {
    el.close()
  }
})

function handleClose() {
  emit('update:modelValue', false)
  emit('close')
}

function close() {
  const el = dialogRef.value
  if (el) {el.close()}
}
</script>
